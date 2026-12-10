//! Ground, land use, forests, water and barriers (hedges, walls, fences).

use image::RgbaImage;
use osm_extractor::feature::Feature;
use tiny_skia::{LineCap, LineJoin, Stroke};

use super::Ctx;
use crate::{
    data::{MapData, id_hash, line_path, ring_area, unit},
    raster::{
        Mask, TexTransform, empty_layer, for_mask_pixels, paint_color, paint_relief, paint_texture,
        smoothstep,
    },
    terrain::Nature,
};

pub fn ground(ctx: &Ctx) -> RgbaImage {
    let mut layer = empty_layer(ctx.w, ctx.h);
    let mask = Mask::filled(ctx.w, ctx.h, 1.0);
    paint_texture(
        &mut layer,
        &mask,
        (0, 0),
        ctx.pack.material("grass"),
        TexTransform::identity(),
        &ctx.noise,
        0,
        ctx.params.ground.variation_strength,
    );
    layer
}

struct LanduseStyle {
    material: &'static str,
    nature: Option<Nature>,
    /// One texture per feature, randomly rotated (fields).
    single_rotated: bool,
    /// Edge width factor.
    edge: f32,
}

fn landuse_style(feature: &Feature) -> Option<LanduseStyle> {
    let style = |material, nature, single_rotated, edge| {
        Some(LanduseStyle {
            material,
            nature,
            single_rotated,
            edge,
        })
    };
    let tag = |k: &str| feature.tag(k);
    if let Some(landuse) = tag("landuse") {
        return match landuse {
            "farmland" => match tag("crop") {
                Some(
                    "wheat" | "barley" | "oats" | "rye" | "cereal" | "grain" | "triticale"
                    | "spelt",
                ) => style("wheat", Some(Nature::HighGrass), true, 1.0),
                Some("maize" | "corn" | "sunflower") => {
                    style("crops", Some(Nature::HighGrass), true, 1.0)
                }
                Some(
                    "vegetables" | "potato" | "potatoes" | "sugar_beet" | "beet" | "cabbage"
                    | "rape" | "soy" | "beans" | "peas" | "strawberry",
                ) => style("crops", Some(Nature::MiddleGrass), true, 1.0),
                Some("grass" | "hay" | "clover" | "alfalfa") => {
                    style("meadow", Some(Nature::MiddleGrass), false, 1.0)
                }
                Some("fallow" | "plowed" | "none") => {
                    style("plowed", Some(Nature::Dirt), true, 1.0)
                }
                _ => style("field", Some(Nature::HighGrass), true, 1.0),
            },
            "allotments" => style("field", Some(Nature::MiddleGrass), true, 0.5),
            "meadow" | "grass" | "village_green" | "recreation_ground" | "greenfield"
            | "flowerbed" | "cemetery" => style("meadow", Some(Nature::ShortGrass), false, 1.0),
            "orchard" | "vineyard" | "plant_nursery" => {
                style("meadow", Some(Nature::MiddleGrass), false, 1.0)
            }
            "residential" | "retail" | "commercial" | "garages" | "religious" | "education" => {
                style("residential", None, false, 1.0)
            }
            "industrial" => style("farmyard", Some(Nature::Gravel), false, 0.6),
            "farmyard" => style("farmyard", Some(Nature::Dirt), false, 1.0),
            "quarry" | "brownfield" | "construction" | "landfill" => {
                style("dirt", Some(Nature::Dirt), false, 1.0)
            }
            "railway" => style("ballast", Some(Nature::Gravel), false, 0.6),
            _ => None,
        };
    }
    if let Some(natural) = tag("natural") {
        return match natural {
            "scrub" => style("scrub", Some(Nature::LightUnderbrush), false, 1.5),
            "heath" => style("high_grass", Some(Nature::HighGrass), false, 1.5),
            "grassland" => style("meadow", Some(Nature::ShortGrass), false, 1.5),
            "sand" | "beach" => style("sand", Some(Nature::Sand), false, 1.5),
            "bare_rock" | "scree" => style("rock", Some(Nature::Gravel), false, 1.5),
            "wetland" => style("mud", Some(Nature::Mud), false, 1.5),
            _ => None,
        };
    }
    if let Some(leisure) = tag("leisure") {
        return match leisure {
            "park" | "garden" | "common" => style("meadow", Some(Nature::ShortGrass), false, 0.8),
            "pitch" | "playground" => style("grass", Some(Nature::ShortGrass), false, 0.3),
            _ => None,
        };
    }
    if matches!(tag("amenity"), Some("parking")) || matches!(tag("place"), Some("square")) {
        return style("paved_area", Some(Nature::Concrete), false, 0.2);
    }
    if matches!(tag("amenity"), Some("grave_yard")) {
        return style("meadow", Some(Nature::ShortGrass), false, 0.5);
    }
    if matches!(tag("amenity"), Some("school" | "place_of_worship")) {
        return style("residential", None, false, 0.5);
    }
    None
}

/// Land use layers, one per element type.
pub struct Landuse {
    /// Farmland (crops, wheat, plowed) and their margins.
    pub fields: RgbaImage,
    /// Meadows, grass, gardens, orchards, residential grounds.
    pub meadows: RgbaImage,
    /// Scrub, heath, tall grass.
    pub scrub: RgbaImage,
    /// Bare ground and paved areas (farmyards, brownfields, parkings, quarries...).
    pub bare: RgbaImage,
}

/// Index of the land use layer of a material.
fn landuse_layer(material: &str) -> usize {
    match material {
        "field" | "wheat" | "crops" | "plowed" => 0,
        "scrub" | "high_grass" => 2,
        "dirt" | "farmyard" | "ballast" | "rock" | "sand" | "mud" | "paved_area" => 3,
        _ => 1,
    }
}

/// Make `layer` transparent where `mask` is set (a smaller area of another layer overrides it).
fn erase(layer: &mut RgbaImage, mask: &Mask, origin: (i64, i64)) {
    for_mask_pixels(layer, mask, origin, |_, _, m, px| {
        px[3] = (px[3] as f32 * (1.0 - m)).round() as u8;
    });
}

pub fn landuse(ctx: &mut Ctx) -> Landuse {
    let mut layers: Vec<RgbaImage> = (0..4).map(|_| empty_layer(ctx.w, ctx.h)).collect();
    let edge = ctx.m(ctx.params.ground.edge_width_m);
    type Item<'a> = (f32, &'a Feature, LanduseStyle, Vec<Vec<(f32, f32)>>);
    let mut items: Vec<Item> = ctx
        .data
        .landuse
        .iter()
        .filter(|f| MapData::is_area(&f.geometry))
        .filter_map(|f| {
            let style = landuse_style(f)?;
            let rings = ctx.data.rings(&f.geometry);
            let area: f32 = ctx
                .data
                .outer_rings(&f.geometry)
                .iter()
                .map(|r| ring_area(r))
                .sum();
            Some((area, f, style, rings))
        })
        .collect();
    // Big areas first: small ones (inside) override them
    items.sort_by(|a, b| b.0.total_cmp(&a.0));

    for (area_px, feature, style, rings) in items {
        let pad = edge * style.edge + 2.0;
        let Some((mask, origin)) = ctx.area_mask(&rings, pad) else {
            continue;
        };
        let mask = mask.roughen(edge * style.edge, &ctx.noise, origin.0 as f32);
        let hash = id_hash(&feature.id, ctx.params.seed);
        let index = landuse_layer(style.material);
        for (i, other) in layers.iter_mut().enumerate() {
            if i != index {
                erase(other, &mask, origin);
            }
        }
        let layer = &mut layers[index];
        let (texture, transform) = if style.single_rotated {
            // Rows along the field main axis (plowing direction), slightly irregular
            let angle = rings
                .first()
                .map(|ring| main_axis(ring))
                .unwrap_or_else(|| unit(hash) * std::f32::consts::PI)
                + (unit(hash.rotate_left(24)) - 0.5) * 0.15;
            (
                ctx.pack.single(style.material, hash >> 8),
                TexTransform::new(
                    angle,
                    unit(hash >> 16) * 512.0,
                    unit(hash.rotate_left(24)) * 512.0,
                ),
            )
        } else {
            (ctx.pack.material(style.material), TexTransform::identity())
        };
        paint_texture(
            layer,
            &mask,
            origin,
            texture,
            transform,
            &ctx.noise,
            (hash % 97) as u32 + 1,
            ctx.params.ground.variation_strength,
        );
        if let Some(nature) = style.nature {
            ctx.terrain.apply_mask(&mask, origin, 0.5, nature);
        }
        // Fields: trampled margin (dirt and sparse grass) along borders
        let margin = ctx.m(ctx.params.ground.field_margin_m);
        // Small patches inside fields are not fields of their own: no margin
        let big_enough = area_px > ctx.m(1.0) * ctx.m(1.0) * 800.0;
        if style.single_rotated && margin >= 1.0 && big_enough {
            // Margins follow the field outline, not small holes inside (trees, wet spots...)
            let outer: Vec<Vec<(f32, f32)>> = ctx
                .data
                .outer_rings(&feature.geometry)
                .into_iter()
                .chain(
                    rings
                        .iter()
                        .filter(|r| ring_area(r) > ctx.m(25.0) * ctx.m(25.0))
                        .cloned(),
                )
                .collect();
            let outline = crate::data::rings_path(&outer, (origin.0 as f32, origin.1 as f32))
                .map(|path| {
                    let mut canvas = crate::raster::Canvas::new(mask.w, mask.h);
                    canvas.fill(&path);
                    canvas.mask()
                })
                .unwrap_or_else(|| mask.clone());
            let mut band = field_margin(&outline, margin, &ctx.noise, origin, hash);
            band.intersect(&mask);
            paint_texture(
                layer,
                &band,
                origin,
                ctx.pack.material("field_margin"),
                TexTransform::identity(),
                &ctx.noise,
                41,
                ctx.params.ground.variation_strength,
            );
            ctx.terrain.apply_mask(&band, origin, 0.9, Nature::Dirt);
        }
    }
    let mut layers = layers.into_iter();
    let mut next = || layers.next().expect("4 layers");
    Landuse {
        fields: next(),
        meadows: next(),
        scrub: next(),
        bare: next(),
    }
}

/// Angle (radians) of the long side of the minimum area rectangle of a ring.
fn main_axis(ring: &[(f32, f32)]) -> f32 {
    let mut best = (f32::MAX, 0.0);
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        if dx.hypot(dy) < 1.0 {
            continue;
        }
        let angle = dy.atan2(dx);
        let (c, s) = (angle.cos(), angle.sin());
        let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for (x, y) in ring {
            let (u, v) = (x * c + y * s, -x * s + y * c);
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(v);
            v1 = v1.max(v);
        }
        let area = (u1 - u0) * (v1 - v0);
        if area < best.0 {
            let long = if u1 - u0 >= v1 - v0 {
                angle
            } else {
                angle + std::f32::consts::FRAC_PI_2
            };
            best = (area, long);
        }
    }
    best.1
}

/// Irregular band inside the border of a (local) field mask.
fn field_margin(
    mask: &Mask,
    width: f32,
    noise: &crate::raster::NoiseField,
    origin: (i64, i64),
    hash: u64,
) -> Mask {
    let inner = mask.blur(width);
    let salt = (hash % 1000) as f32;
    let mut band = mask.clone();
    let w = mask.w;
    band.data.iter_mut().enumerate().for_each(|(i, v)| {
        if *v <= 0.0 {
            return;
        }
        let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
        let (gx, gy) = (x + origin.0 as f32, y + origin.1 as f32);
        // Depth inside the field (0 on border, 1 deep inside), perturbed by noise so that the
        // margin width varies and makes patches into the field
        let depth = inner.at(i as u32 % w, i as u32 / w);
        let n = noise.detail(gx * 0.5 + salt, gy * 0.5 - salt);
        let large = noise.large_salted(gx * 3.0, gy * 3.0, 91);
        let t = depth + (n - 0.5) * 0.3 + (large - 0.5) * 0.2;
        *v *= 1.0 - smoothstep(0.6, 0.75, t);
    });
    band
}

/// Returns forest layer and forest mask (full map).
pub fn forests(ctx: &mut Ctx) -> (RgbaImage, Mask) {
    let mut layer = empty_layer(ctx.w, ctx.h);
    let mut canvas = ctx.full_canvas();
    for feature in &ctx.data.forests {
        let rings = ctx.data.rings(&feature.geometry);
        if let Some(path) = crate::data::rings_path(&rings, (0.0, 0.0)) {
            canvas.fill(&path);
        }
    }
    let mask = canvas.mask();
    if mask.is_empty() {
        return (layer, mask);
    }
    let edge = ctx.m(ctx.params.ground.edge_width_m * 1.5);
    let mask = mask.roughen(edge, &ctx.noise, 31.0);
    paint_texture(
        &mut layer,
        &mask,
        (0, 0),
        ctx.pack.material("forest_floor"),
        TexTransform::identity(),
        &ctx.noise,
        3,
        ctx.params.ground.variation_strength,
    );
    ctx.terrain
        .apply_mask(&mask, (0, 0), 0.5, Nature::LightUnderbrush);
    // Denser underbrush in forest depths
    let tp = &ctx.params.trees;
    let deep = if tp.forest_edge_m > 0.1 {
        mask.blur(ctx.m(tp.forest_edge_m))
    } else {
        // No light border: dense underbrush up to the forest edge
        let mut m = mask.clone();
        m.map(|v| if v > 0.5 { 1.0 } else { 0.0 });
        m
    };
    let mut dense = deep.clone();
    let noise = &ctx.noise;
    let w = ctx.w;
    let noise_threshold = 1.0 - tp.dense_underbrush.clamp(0.0, 1.0);
    dense.data.iter_mut().enumerate().for_each(|(i, v)| {
        let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
        *v = if *v > 0.97 && noise.large_salted(x, y, 77) >= noise_threshold {
            1.0
        } else {
            0.0
        };
    });
    ctx.terrain
        .apply_mask(&dense, (0, 0), 0.5, Nature::Underbrush);
    (layer, mask)
}

fn waterway_width_m(feature: &Feature) -> f32 {
    if let Some(width) = feature.tag("width").and_then(|w| w.parse::<f32>().ok()) {
        return width.clamp(0.5, 60.0);
    }
    match feature.tag("waterway") {
        Some("river") => 12.0,
        Some("canal") => 10.0,
        Some("stream" | "tidal_channel") => 2.5,
        Some("ditch" | "drain") => 1.2,
        _ => 2.0,
    }
}

pub fn water(ctx: &mut Ctx) -> RgbaImage {
    let mut layer = empty_layer(ctx.w, ctx.h);
    let mut canvas = ctx.full_canvas();
    for feature in &ctx.data.water {
        if MapData::is_area(&feature.geometry) {
            let rings = ctx.data.rings(&feature.geometry);
            if let Some(path) = crate::data::rings_path(&rings, (0.0, 0.0)) {
                canvas.fill(&path);
            }
        } else if let Some(line) = ctx.data.line(&feature.geometry) {
            if feature.tag("tunnel").is_some_and(|t| t != "no")
                || feature.tag("waterway") == Some("riverbank")
            {
                continue;
            }
            if let Some(path) = line_path(&line, (0.0, 0.0)) {
                canvas.stroke(
                    &path,
                    &Stroke {
                        width: ctx.m(waterway_width_m(feature)),
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..Default::default()
                    },
                );
            }
        }
    }
    let mask = canvas.mask();
    if mask.is_empty() {
        return layer;
    }
    let mask = mask.roughen(ctx.m(0.8), &ctx.noise, 57.0);
    // Muddy banks
    let banks = mask.blur(ctx.m(1.0)).roughen(ctx.m(1.0), &ctx.noise, 11.0);
    let mut banks_only = banks.clone();
    banks_only.subtract(&mask);
    banks_only.map(|v| v * 0.8);
    paint_texture(
        &mut layer,
        &banks_only,
        (0, 0),
        ctx.pack.material("mud"),
        TexTransform::identity(),
        &ctx.noise,
        5,
        0.5,
    );
    paint_texture(
        &mut layer,
        &mask,
        (0, 0),
        ctx.pack.material("water"),
        TexTransform::identity(),
        &ctx.noise,
        9,
        ctx.params.ground.variation_strength,
    );
    // Water surface is below ground: shadow on top-left inner edge, light on bottom-right
    let mut relief = mask.relief(ctx.m(0.6));
    relief.map(|v| -v);
    relief.intersect(&mask);
    paint_relief(&mut layer, &relief, 0.6);

    ctx.terrain
        .apply_mask(&banks_only, (0, 0), 0.5, Nature::Mud);
    ctx.terrain.apply_mask(&mask, (0, 0), 0.5, Nature::Water);
    let deep = mask.blur(ctx.m(3.0));
    ctx.terrain
        .apply_mask(&deep, (0, 0), 0.97, Nature::DeepWater);
    ctx.occupy(&mask, (0, 0));
    layer
}

pub struct Barriers {
    pub hedges: RgbaImage,
    pub hedge_shadows: RgbaImage,
    /// Walls and fences.
    pub walls: RgbaImage,
    /// Walls, fences and barbed wire shadows.
    pub shadows: RgbaImage,
    pub barbed_wire: RgbaImage,
    pub trenches: RgbaImage,
    /// Hedge lines (pixels), to plant some trees along.
    pub hedge_lines: Vec<Vec<(f32, f32)>>,
}

pub fn barriers(ctx: &mut Ctx) -> Barriers {
    let mut hedge_img = empty_layer(ctx.w, ctx.h);
    let mut hedge_shadows = empty_layer(ctx.w, ctx.h);
    let mut wall_img = empty_layer(ctx.w, ctx.h);
    let mut wire_img = empty_layer(ctx.w, ctx.h);
    let mut trench_img = empty_layer(ctx.w, ctx.h);
    let mut shadows = empty_layer(ctx.w, ctx.h);
    let mut hedges = ctx.full_canvas();
    let mut walls = ctx.full_canvas();
    let mut wall_nature = ctx.full_canvas();
    let mut hedge_nature = ctx.full_canvas();
    let mut fences = ctx.full_canvas();
    let mut barbed = ctx.full_canvas();
    let mut barbed_lines: Vec<Vec<(f32, f32)>> = vec![];
    let mut trenches = ctx.full_canvas();
    let mut trench_spoil = ctx.full_canvas();
    let mut hedge_lines = vec![];
    let stroke = |width: f32| Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };
    for feature in &ctx.data.barriers {
        // Dug areas (gun pits, dugouts): filled floor, spoil all around
        if feature.tag("military") == Some("trench") && MapData::is_area(&feature.geometry) {
            let rings = ctx.data.rings(&feature.geometry);
            if let Some(path) = crate::data::rings_path(&rings, (0.0, 0.0)) {
                trenches.fill(&path);
                trench_spoil.fill(&path);
                trench_spoil.stroke(&path, &stroke(ctx.m(4.0)));
            }
            continue;
        }
        let lines = match ctx.data.line(&feature.geometry) {
            Some(line) => vec![line],
            None => ctx.data.outer_rings(&feature.geometry),
        };
        for line in lines {
            let Some(path) = line_path(&line, (0.0, 0.0)) else {
                continue;
            };
            match feature.tag("barrier") {
                Some("hedge") => {
                    let width = feature
                        .tag("width")
                        .and_then(|w| w.parse::<f32>().ok())
                        .unwrap_or(1.8)
                        .clamp(0.8, 6.0);
                    hedges.stroke(&path, &stroke(ctx.m(width)));
                    // Hedge natures: foliage overhangs, a bit wider than the trunk line
                    hedge_nature.stroke(&path, &stroke(ctx.m(width + 1.0)));
                    hedge_lines.push(line);
                }
                Some("wall" | "city_wall" | "retaining_wall") => {
                    walls.stroke(&path, &stroke(ctx.m(0.9)));
                    wall_nature.stroke(&path, &stroke(ctx.m(1.6)));
                }
                Some("fence") if feature.tag("fence_type") == Some("barbed_wire") => {
                    barbed.stroke(&path, &stroke(ctx.m(1.6)));
                    barbed_lines.push(line.clone());
                }
                Some("fence" | "guard_rail") => fences.stroke(&path, &stroke(ctx.m(0.15))),
                _ if feature.tag("military") == Some("trench") => {
                    let width = feature
                        .tag("width")
                        .and_then(|w| w.parse::<f32>().ok())
                        .unwrap_or(1.2)
                        .clamp(0.6, 4.0);
                    trenches.stroke(&path, &stroke(ctx.m(width)));
                    trench_spoil.stroke(&path, &stroke(ctx.m(width + 4.0)));
                }
                _ if feature.tag("man_made") == Some("embankment") => {}
                _ => {}
            }
        }
    }
    let opacity = ctx.params.shadows.hedge_opacity;
    let length = ctx.params.shadows.length_factor;
    let softness = ctx.m(ctx.params.shadows.softness_m);
    let ppm = ctx.m(1.0);
    let shadow_of = move |mask: &Mask, height_m: f32| -> Mask {
        let d = height_m * length * ppm / std::f32::consts::SQRT_2;
        let mut shadow = mask.swept_shadow(d, d, softness);
        shadow.subtract(mask);
        shadow
    };

    // Hedges
    let hedge_mask = hedges.mask();
    if !hedge_mask.is_empty() {
        let mask = hedge_mask.roughen(ctx.m(1.2), &ctx.noise, 13.0);
        // Bushy crowns along the hedge line (they overhang the line)
        let style = super::canopy::CrownStyle {
            min_m: 2.6,
            max_m: 4.6,
            spacing: 0.55,
            threshold: 0.3,
            avoid_occupied: false,
            salt: 17,
        };
        let (bushes, coverage) = super::canopy::paint_crowns(ctx, &mask, style, "hedge");
        let mut foliage = mask.clone();
        foliage.union(&coverage);
        // Hedges are 2..3 m high: long soft shadow from the whole foliage
        let shadow = shadow_of(&foliage, 3.2);
        paint_color(
            &mut hedge_shadows,
            &shadow,
            (0, 0),
            [0, 0, 0, (opacity * 255.0) as u8],
        );
        // Base foliage, then the crowns over it
        paint_texture(
            &mut hedge_img,
            &mask,
            (0, 0),
            ctx.pack.material("hedge"),
            TexTransform::identity(),
            &ctx.noise,
            17,
            0.5,
        );
        let mut relief = mask.relief(ctx.m(0.5));
        relief.intersect(&mask);
        paint_relief(&mut hedge_img, &relief, 0.45);
        crate::raster::composite(&mut hedge_img, &bushes, 1.0);
        ctx.terrain
            .apply_mask(&hedge_nature.mask(), (0, 0), 0.35, Nature::Hedge);
        ctx.occupy(&mask, (0, 0));
    }

    // Walls
    let wall_mask = walls.mask();
    if !wall_mask.is_empty() {
        let mask = wall_mask.roughen(ctx.m(0.2), &ctx.noise, 19.0);
        let shadow = shadow_of(&mask, 1.5);
        paint_color(
            &mut shadows,
            &shadow,
            (0, 0),
            [0, 0, 0, (opacity * 255.0) as u8],
        );
        paint_texture(
            &mut wall_img,
            &mask,
            (0, 0),
            ctx.pack.material("wall"),
            TexTransform::identity(),
            &ctx.noise,
            23,
            0.3,
        );
        let mut relief = mask.relief(ctx.m(0.2));
        relief.intersect(&mask);
        paint_relief(&mut wall_img, &relief, 0.6);
        // Walls are thin, natures are 1 tile wide: use a wider stroke for natures
        let natures = wall_nature.mask();
        ctx.terrain
            .apply_mask(&natures, (0, 0), 0.3, Nature::MiddleStoneWall);
        ctx.occupy(&mask, (0, 0));
    }

    // Fences: thin lines, no terrain nature
    let fence_mask = fences.mask();
    if !fence_mask.is_empty() {
        let shadow = shadow_of(&fence_mask, 1.0);
        paint_color(
            &mut shadows,
            &shadow,
            (0, 0),
            [0, 0, 0, (opacity * 0.6 * 255.0) as u8],
        );
        paint_color(&mut wall_img, &fence_mask, (0, 0), [92, 72, 50, 220]);
    }

    // Barbed wire: concertina coils (overlapping loops along the line)
    let barbed_mask = barbed.mask();
    if !barbed_mask.is_empty() {
        let mut coil_canvas = ctx.full_canvas();
        let radius = ctx.m(0.8);
        let coil_stroke = Stroke {
            width: 1.0,
            ..Default::default()
        };
        let mut seed = ctx.params.seed ^ 0xBA4B;
        for line in &barbed_lines {
            for pair in line.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let len = (b.0 - a.0).hypot(b.1 - a.1);
                let steps = (len / ctx.m(0.5)).ceil().max(1.0) as usize;
                for k in 0..steps {
                    seed = crate::data::splitmix(seed);
                    let t = k as f32 / steps as f32;
                    let jitter = (unit(seed) - 0.5) * ctx.m(0.25);
                    let (cx, cy) = (
                        a.0 + (b.0 - a.0) * t + jitter,
                        a.1 + (b.1 - a.1) * t - jitter,
                    );
                    // Loops seen from above: ellipses across the line, slightly slanted
                    let r = radius * (0.85 + 0.3 * unit(seed.rotate_left(20)));
                    let angle = (b.1 - a.1).atan2(b.0 - a.0).to_degrees() + 70.0;
                    let oval = tiny_skia::Rect::from_xywh(cx - r, cy - r * 0.35, 2.0 * r, 0.7 * r)
                        .and_then(tiny_skia::PathBuilder::from_oval)
                        .and_then(|p| {
                            p.transform(tiny_skia::Transform::from_rotate_at(angle, cx, cy))
                        });
                    if let Some(oval) = oval {
                        coil_canvas.stroke(&oval, &coil_stroke);
                    }
                }
            }
        }
        let mut coils = coil_canvas.mask();
        coils.map(|v| v.min(1.0) * 0.85);
        let shadow = coils.shifted(ctx.m(0.4) as i64, ctx.m(0.4) as i64);
        paint_color(
            &mut shadows,
            &shadow,
            (0, 0),
            [0, 0, 0, (opacity * 0.6 * 255.0) as u8],
        );
        paint_color(&mut wire_img, &coils, (0, 0), [45, 40, 34, 235]);
        ctx.terrain
            .apply_mask(&barbed_mask, (0, 0), 0.3, Nature::Barbed);
    }

    // Trenches: spoil (raised dirt, sandbags) around a dug, darker floor
    let trench_mask = trenches.mask();
    if !trench_mask.is_empty() {
        let mut spoil = trench_spoil.mask().roughen(ctx.m(1.5), &ctx.noise, 29.0);
        let floor = trench_mask.roughen(ctx.m(0.15), &ctx.noise, 37.0);
        paint_texture(
            &mut trench_img,
            &spoil,
            (0, 0),
            ctx.pack.material("field_margin"),
            TexTransform::identity(),
            &ctx.noise,
            43,
            0.5,
        );
        // Raised spoil: lit on top-left
        let mut relief = spoil.relief(ctx.m(0.6));
        relief.intersect(&spoil);
        paint_relief(&mut trench_img, &relief, 0.5);
        paint_texture(
            &mut trench_img,
            &floor,
            (0, 0),
            ctx.pack.material("trench"),
            TexTransform::identity(),
            &ctx.noise,
            47,
            0.5,
        );
        // Dug floor: shadow on the top-left inner wall, lit bottom-right wall
        let mut inner = floor.relief(ctx.m(0.5));
        inner.map(|v| -v);
        inner.intersect(&floor);
        paint_relief(&mut trench_img, &inner, 0.55);
        // Light rim (sandbags, revetment) along the floor
        let mut rim = floor
            .blur(ctx.m(0.35))
            .roughen(ctx.m(0.3), &ctx.noise, 53.0);
        rim.map(|v| smoothstep(0.05, 0.3, v));
        rim.subtract(&floor);
        paint_color(&mut trench_img, &rim, (0, 0), [205, 188, 150, 150]);
        spoil.subtract(&floor);
        ctx.terrain.apply_mask(&spoil, (0, 0), 0.5, Nature::Dirt);
        ctx.terrain.apply_mask(&floor, (0, 0), 0.3, Nature::Trench);
        ctx.occupy(&trench_spoil.mask(), (0, 0));
    }

    Barriers {
        hedges: hedge_img,
        hedge_shadows,
        walls: wall_img,
        shadows,
        barbed_wire: wire_img,
        trenches: trench_img,
        hedge_lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::NoiseField;

    /// Field margins stay along borders: the inside of a big field is untouched.
    #[test]
    fn field_margin_is_a_border_band() {
        let noise = NoiseField::new(1, 400, 400, 300.0);
        let mut mask = Mask::new(400, 400);
        for y in 20..380 {
            for x in 20..380 {
                mask.data[y * 400 + x] = 1.0;
            }
        }
        let band = field_margin(&mask, 10.0, &noise, (0, 0), 7);
        let inside: f32 = (100..300)
            .flat_map(|y| (100..300).map(move |x| (x, y)))
            .map(|(x, y)| band.at(x, y))
            .sum::<f32>()
            / 40000.0;
        let border = band.at(21, 200).max(band.at(22, 100));
        eprintln!("inside {inside} border {border}");
        assert!(inside < 0.05, "inside {inside}");
        assert!(border > 0.5, "border {border}");
    }
}
