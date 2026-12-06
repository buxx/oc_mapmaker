//! Roads, tracks, paths and railways.

use image::RgbaImage;
use osm_extractor::feature::Feature;
use tiny_skia::{LineCap, LineJoin, Stroke, StrokeDash};

use super::Ctx;
use crate::{
    data::{MapData, line_path, rings_path},
    raster::{Canvas, Mask, TexTransform, empty_layer, paint_color, paint_relief, paint_texture},
    terrain::Nature,
};

pub struct Roads {
    pub verges: RgbaImage,
    pub roads: RgbaImage,
    pub shading: RgbaImage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Surface {
    Track,
    Dirt,
    Gravel,
    Cobblestone,
    Asphalt,
}

impl Surface {
    const ALL: [Surface; 5] = [
        Surface::Track,
        Surface::Dirt,
        Surface::Gravel,
        Surface::Cobblestone,
        Surface::Asphalt,
    ];

    fn material(&self) -> &'static str {
        match self {
            Surface::Track => "track",
            Surface::Dirt => "dirt",
            Surface::Gravel => "gravel",
            Surface::Cobblestone => "cobblestone",
            Surface::Asphalt => "asphalt",
        }
    }

    fn nature(&self) -> Nature {
        match self {
            Surface::Track | Surface::Dirt => Nature::Dirt,
            Surface::Gravel => Nature::Gravel,
            Surface::Cobblestone | Surface::Asphalt => Nature::Concrete,
        }
    }

    /// Edge roughness, in meters.
    fn edge_m(&self) -> f32 {
        match self {
            Surface::Track => 0.8,
            Surface::Dirt => 0.6,
            Surface::Gravel => 0.4,
            Surface::Cobblestone => 0.2,
            Surface::Asphalt => 0.15,
        }
    }

    fn has_verge(&self) -> bool {
        matches!(self, Surface::Asphalt | Surface::Cobblestone | Surface::Gravel)
    }
}

/// (width in meters, surface)
fn road_style(feature: &Feature) -> Option<(f32, Surface)> {
    let highway = feature.tag("highway")?;
    let (width, mut surface) = match highway {
        "motorway" | "trunk" => (12.0, Surface::Asphalt),
        "motorway_link" | "trunk_link" => (7.0, Surface::Asphalt),
        "primary" | "primary_link" => (8.0, Surface::Asphalt),
        "secondary" | "secondary_link" => (7.0, Surface::Asphalt),
        "tertiary" | "tertiary_link" => (6.0, Surface::Asphalt),
        "residential" | "unclassified" | "road" => (5.0, Surface::Asphalt),
        "living_street" => (4.5, Surface::Asphalt),
        "service" => (3.5, Surface::Asphalt),
        "pedestrian" => (4.0, Surface::Cobblestone),
        "track" => (3.0, Surface::Track),
        "footway" | "path" | "cycleway" | "bridleway" | "steps" => (1.4, Surface::Dirt),
        _ => return None,
    };
    if let Some(s) = feature.tag("surface") {
        surface = match s {
            "asphalt" | "paved" | "concrete" | "concrete:plates" | "chipseal" => Surface::Asphalt,
            "paving_stones" | "sett" | "cobblestone" | "unhewn_cobblestone" | "bricks" => {
                Surface::Cobblestone
            }
            "gravel" | "fine_gravel" | "compacted" | "pebblestone" => Surface::Gravel,
            "unpaved" | "dirt" | "ground" | "earth" | "mud" | "sand" | "grass" => {
                if highway == "track" || width >= 2.5 {
                    Surface::Track
                } else {
                    Surface::Dirt
                }
            }
            _ => surface,
        };
    }
    // Footways along streets in towns are usually paved
    if surface == Surface::Dirt && feature.tag("footway") == Some("sidewalk") {
        surface = Surface::Cobblestone;
    }
    let width = feature
        .tag("width")
        .and_then(|w| w.trim_end_matches(" m").parse::<f32>().ok())
        .filter(|w| (1.0..30.0).contains(w))
        .unwrap_or(width);
    Some((width, surface))
}

fn round_stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }
}

/// Offset a polyline by `d` pixels on its left (normal).
fn offset_line(points: &[(f32, f32)], d: f32) -> Vec<(f32, f32)> {
    let n = points.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = points[i.saturating_sub(1)];
        let next = points[(i + 1).min(n - 1)];
        let (dx, dy) = (next.0 - prev.0, next.1 - prev.1);
        let len = dx.hypot(dy).max(1e-3);
        let (nx, ny) = (-dy / len, dx / len);
        out.push((points[i].0 + nx * d, points[i].1 + ny * d));
    }
    out
}

pub fn roads(ctx: &mut Ctx) -> Roads {
    let mut verges = empty_layer(ctx.w, ctx.h);
    let mut roads = empty_layer(ctx.w, ctx.h);
    let mut shading = empty_layer(ctx.w, ctx.h);

    let mut canvases: Vec<Canvas> = Surface::ALL.iter().map(|_| ctx.full_canvas()).collect();
    let mut verge_canvas = ctx.full_canvas();
    let mut ruts_canvas = ctx.full_canvas();
    let mut track_center = ctx.full_canvas();
    let mut paved_areas = ctx.full_canvas();
    let mut ballast = ctx.full_canvas();
    let mut sleepers = ctx.full_canvas();
    let mut rails = ctx.full_canvas();
    let factor = ctx.params.roads.width_factor;
    let verge = ctx.params.roads.verge_m;

    for feature in &ctx.data.roads {
        if feature.tag("tunnel").is_some_and(|t| t != "no")
            || feature.tag("indoor") == Some("yes")
        {
            continue;
        }
        if let Some(railway) = feature.tag("railway") {
            let Some(line) = ctx.data.line(&feature.geometry) else {
                continue;
            };
            let Some(path) = line_path(&line, (0.0, 0.0)) else {
                continue;
            };
            let gauge = if railway == "narrow_gauge" { 1.0 } else { 1.435 };
            ballast.stroke(&path, &round_stroke(ctx.m(gauge + 2.2)));
            let mut stroke = Stroke {
                width: ctx.m(gauge + 1.0),
                line_cap: LineCap::Butt,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            stroke.dash = StrokeDash::new(vec![ctx.m(0.25), ctx.m(0.4)], 0.0);
            sleepers.stroke(&path, &stroke);
            if railway != "disused" {
                for side in [-1.0, 1.0] {
                    let rail = offset_line(&line, side * ctx.m(gauge / 2.0));
                    if let Some(path) = line_path(&rail, (0.0, 0.0)) {
                        rails.stroke(&path, &round_stroke(ctx.m(0.12).max(0.8)));
                    }
                }
            }
            continue;
        }
        if MapData::is_area(&feature.geometry) {
            if feature.tag("highway").is_some() {
                let rings = ctx.data.rings(&feature.geometry);
                if let Some(path) = rings_path(&rings, (0.0, 0.0)) {
                    paved_areas.fill(&path);
                }
            }
            continue;
        }
        let Some((width, surface)) = road_style(feature) else {
            continue;
        };
        let Some(line) = ctx.data.line(&feature.geometry) else {
            continue;
        };
        let Some(path) = line_path(&line, (0.0, 0.0)) else {
            continue;
        };
        let width = width * factor;
        let index = Surface::ALL.iter().position(|s| *s == surface).unwrap_or(0);
        canvases[index].stroke(&path, &round_stroke(ctx.m(width)));
        if surface.has_verge() && verge > 0.0 {
            verge_canvas.stroke(&path, &round_stroke(ctx.m(width + 2.0 * verge)));
        }
        if surface == Surface::Track && ctx.params.roads.ruts {
            for side in [-1.0, 1.0] {
                let rut = offset_line(&line, side * ctx.m(width * 0.27));
                if let Some(path) = line_path(&rut, (0.0, 0.0)) {
                    ruts_canvas.stroke(&path, &round_stroke(ctx.m(0.45)));
                }
            }
            track_center.stroke(&path, &round_stroke(ctx.m(width * 0.22)));
        }
    }

    // Verges
    let verge_mask = verge_canvas.mask();
    if !verge_mask.is_empty() {
        let mut mask = verge_mask.roughen(ctx.m(verge.max(0.4) * 1.5), &ctx.noise, 41.0);
        mask.map(|v| v * 0.85);
        paint_texture(
            &mut verges,
            &mask,
            (0, 0),
            ctx.pack.material("verge"),
            TexTransform::identity(),
            &ctx.noise,
            43,
            0.5,
        );
        ctx.terrain.apply_mask_with(&mask, (0, 0), 0.6, |n| {
            matches!(n, Nature::ShortGrass | Nature::MiddleGrass | Nature::HighGrass)
                .then_some(Nature::Gravel)
        });
    }

    // Railways
    let ballast_mask = ballast.mask();
    let mut all_roads = Mask::new(ctx.w, ctx.h);
    if !ballast_mask.is_empty() {
        let mask = ballast_mask.roughen(ctx.m(0.4), &ctx.noise, 47.0);
        paint_texture(
            &mut roads,
            &mask,
            (0, 0),
            ctx.pack.material("ballast"),
            TexTransform::identity(),
            &ctx.noise,
            49,
            0.4,
        );
        paint_color(&mut roads, &sleepers.mask(), (0, 0), [84, 62, 44, 235]);
        let rails_mask = rails.mask();
        let rails_shadow = rails_mask.shifted(1, 1);
        paint_color(&mut roads, &rails_shadow, (0, 0), [0, 0, 0, 120]);
        paint_color(&mut roads, &rails_mask, (0, 0), [150, 145, 140, 255]);
        ctx.terrain.apply_mask(&mask, (0, 0), 0.5, Nature::Gravel);
        all_roads.union(&mask);
    }

    // Paved areas (squares, pedestrian areas)
    let paved = paved_areas.mask();
    if !paved.is_empty() {
        paint_texture(
            &mut roads,
            &paved,
            (0, 0),
            ctx.pack.material("paved_area"),
            TexTransform::identity(),
            &ctx.noise,
            51,
            0.4,
        );
        ctx.terrain.apply_mask(&paved, (0, 0), 0.5, Nature::Concrete);
        all_roads.union(&paved);
    }

    // Road surfaces, from tracks to main roads (main roads drawn over)
    for (surface, canvas) in Surface::ALL.iter().zip(&canvases) {
        let mask = canvas.mask();
        if mask.is_empty() {
            continue;
        }
        let mask = mask.roughen(ctx.m(surface.edge_m()), &ctx.noise, *surface as u8 as f32 * 7.0);
        paint_texture(
            &mut roads,
            &mask,
            (0, 0),
            ctx.pack.material(surface.material()),
            TexTransform::identity(),
            &ctx.noise,
            53 + *surface as u32,
            ctx.params.ground.variation_strength,
        );
        if *surface == Surface::Track {
            // Grass between ruts, then darker ruts
            let mut center = track_center.mask().roughen(ctx.m(0.5), &ctx.noise, 3.0);
            center.intersect(&mask);
            center.map(|v| v * 0.6);
            paint_texture(
                &mut roads,
                &center,
                (0, 0),
                ctx.pack.material("grass"),
                TexTransform::identity(),
                &ctx.noise,
                0,
                0.5,
            );
            let mut ruts = ruts_canvas.mask().roughen(ctx.m(0.3), &ctx.noise, 5.0);
            ruts.intersect(&mask);
            ruts.map(|v| v * 0.35);
            paint_color(&mut roads, &ruts, (0, 0), [45, 32, 20, 255]);
        }
        ctx.terrain.apply_mask(&mask, (0, 0), 0.4, surface.nature());
        all_roads.union(&mask);
    }

    if !all_roads.is_empty() {
        let relief = all_roads.relief(ctx.m(0.4));
        paint_relief(&mut shading, &relief, ctx.params.roads.shading);
        ctx.occupy(&all_roads, (0, 0));
    }

    Roads {
        verges,
        roads,
        shading,
    }
}
