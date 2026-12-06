//! Ground, land use, forests, water and barriers (hedges, walls, fences).

use image::RgbaImage;
use osm_extractor::feature::Feature;
use tiny_skia::{LineCap, LineJoin, Stroke};

use super::Ctx;
use crate::{
    data::{MapData, id_hash, line_path, ring_area, unit},
    raster::{
        Mask, TexTransform, empty_layer, paint_color, paint_relief, paint_texture,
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
            "farmland" => style("field", Some(Nature::HighGrass), true, 1.0),
            "allotments" => style("field", Some(Nature::MiddleGrass), true, 0.5),
            "meadow" | "grass" | "village_green" | "recreation_ground" | "greenfield"
            | "flowerbed" | "cemetery" => style("meadow", Some(Nature::MiddleGrass), false, 1.0),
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
            "scrub" | "heath" => style("high_grass", Some(Nature::HighGrass), false, 1.5),
            "grassland" => style("meadow", Some(Nature::MiddleGrass), false, 1.5),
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

pub fn landuse(ctx: &mut Ctx) -> RgbaImage {
    let mut layer = empty_layer(ctx.w, ctx.h);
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

    for (_, feature, style, rings) in items {
        let pad = edge * style.edge + 2.0;
        let Some((mask, origin)) = ctx.area_mask(&rings, pad) else {
            continue;
        };
        let mask = mask.roughen(edge * style.edge, &ctx.noise, origin.0 as f32);
        let hash = id_hash(&feature.id, ctx.params.seed);
        let (texture, transform) = if style.single_rotated {
            let angle = unit(hash) * std::f32::consts::PI;
            (
                ctx.pack.single(style.material, hash >> 8),
                TexTransform::new(angle, unit(hash >> 16) * 512.0, unit(hash >> 24) * 512.0),
            )
        } else {
            (ctx.pack.material(style.material), TexTransform::identity())
        };
        paint_texture(
            &mut layer,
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
    }
    layer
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
    let deep = mask.blur(ctx.m(8.0));
    let mut dense = deep.clone();
    let noise = &ctx.noise;
    let w = ctx.w;
    dense
        .data
        .iter_mut()
        .enumerate()
        .for_each(|(i, v)| {
            let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
            *v = if *v > 0.97 && noise.large_salted(x, y, 77) > 0.55 {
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

    ctx.terrain.apply_mask(&banks_only, (0, 0), 0.5, Nature::Mud);
    ctx.terrain.apply_mask(&mask, (0, 0), 0.5, Nature::Water);
    let deep = mask.blur(ctx.m(3.0));
    ctx.terrain.apply_mask(&deep, (0, 0), 0.97, Nature::DeepWater);
    ctx.occupy(&mask, (0, 0));
    layer
}

pub struct Barriers {
    pub image: RgbaImage,
    pub shadows: RgbaImage,
    /// Hedge lines (pixels), to plant some trees along.
    pub hedge_lines: Vec<Vec<(f32, f32)>>,
}

pub fn barriers(ctx: &mut Ctx) -> Barriers {
    let mut image = empty_layer(ctx.w, ctx.h);
    let mut shadows = empty_layer(ctx.w, ctx.h);
    let mut hedges = ctx.full_canvas();
    let mut walls = ctx.full_canvas();
    let mut fences = ctx.full_canvas();
    let mut hedge_lines = vec![];
    let stroke = |width: f32| Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };
    for feature in &ctx.data.barriers {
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
                        .clamp(0.8, 4.0);
                    hedges.stroke(&path, &stroke(ctx.m(width)));
                    hedge_lines.push(line);
                }
                Some("wall" | "city_wall" | "retaining_wall") => {
                    walls.stroke(&path, &stroke(ctx.m(0.6)))
                }
                Some("fence" | "guard_rail") => fences.stroke(&path, &stroke(ctx.m(0.15))),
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
        let shadow = shadow_of(&mask, 2.5);
        paint_color(
            &mut shadows,
            &shadow,
            (0, 0),
            [0, 0, 0, (opacity * 255.0) as u8],
        );
        paint_texture(
            &mut image,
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
        paint_relief(&mut image, &relief, 0.45);
        ctx.terrain.apply_mask(&mask, (0, 0), 0.35, Nature::Hedge);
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
            &mut image,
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
        paint_relief(&mut image, &relief, 0.6);
        ctx.terrain
            .apply_mask(&mask, (0, 0), 0.25, Nature::MiddleStoneWall);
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
        paint_color(&mut image, &fence_mask, (0, 0), [92, 72, 50, 220]);
    }

    Barriers {
        image,
        shadows,
        hedge_lines,
    }
}
