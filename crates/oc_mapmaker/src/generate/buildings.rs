//! Buildings: roofs, shadows, interiors, natures and interior zones. Also flags placement.

use image::RgbaImage;
use osm_extractor::feature::Feature;
use tiny_skia::{LineCap, LineJoin, PathBuilder, Stroke};

use super::Ctx;
use crate::{
    data::{id_hash, point_in_ring, ring_area, rings_path, unit},
    params::TILE_SIZE,
    raster::{
        Canvas, Mask, TexTransform, blend, empty_layer, for_mask_pixels, paint_color,
        paint_texture,
    },
    terrain::Nature,
};

/// A generated building (pixels coordinates).
#[derive(Debug, Clone)]
pub struct Building {
    pub id: String,
    /// Footprint, clamped to map, without closing point.
    pub ring: Vec<(f32, f32)>,
    pub center: (f32, f32),
    pub height_m: f32,
}

pub struct Buildings {
    pub roofs: RgbaImage,
    pub shadows: RgbaImage,
    pub interiors: RgbaImage,
    pub buildings: Vec<Building>,
}

/// Oriented minimum bounding rectangle: (angle of main axis, center, half length, half width).
fn oriented_box(ring: &[(f32, f32)]) -> (f32, (f32, f32), f32, f32) {
    let mut best = (f32::MAX, 0.0, (0.0, 0.0), 0.0, 0.0);
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        if dx.hypot(dy) < 0.5 {
            continue;
        }
        let angle = dy.atan2(dx);
        let (c, s) = (angle.cos(), angle.sin());
        let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for (x, y) in ring {
            let u = x * c + y * s;
            let v = -x * s + y * c;
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(v);
            v1 = v1.max(v);
        }
        let area = (u1 - u0) * (v1 - v0);
        if area < best.0 {
            let (cu, cv) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
            let center = (cu * c - cv * s, cu * s + cv * c);
            let (hl, hw, angle) = if u1 - u0 >= v1 - v0 {
                ((u1 - u0) / 2.0, (v1 - v0) / 2.0, angle)
            } else {
                (
                    (v1 - v0) / 2.0,
                    (u1 - u0) / 2.0,
                    angle + std::f32::consts::FRAC_PI_2,
                )
            };
            best = (area, angle, center, hl, hw);
        }
    }
    (best.1, best.2, best.3, best.4)
}

fn height_m(feature: &Feature, ctx: &Ctx) -> f32 {
    if let Some(h) = feature
        .tag("height")
        .and_then(|h| h.trim_end_matches(" m").parse::<f32>().ok())
    {
        return h.clamp(2.0, 60.0);
    }
    let levels = feature
        .tag("building:levels")
        .and_then(|l| l.parse::<f32>().ok())
        .unwrap_or(match feature.tag("building") {
            Some("garage" | "garages" | "shed" | "hut" | "cabin" | "carport" | "roof") => 1.0,
            Some("church" | "cathedral" | "chapel") => 4.0,
            _ => ctx.params.buildings.default_levels,
        });
    levels.clamp(1.0, 20.0) * ctx.params.buildings.level_height_m + 1.5
}

fn is_flat(feature: &Feature, area_m2: f32) -> bool {
    match feature.tag("roof:shape") {
        Some("flat") => return true,
        Some(_) => return false,
        None => {}
    }
    matches!(
        feature.tag("building"),
        Some("industrial" | "commercial" | "retail" | "warehouse" | "supermarket" | "office")
    ) && area_m2 > 300.0
        || area_m2 > 1500.0
}

/// Middle of the longest edge of a ring, and its outward normal.
fn door_point(ring: &[(f32, f32)]) -> (f32, f32) {
    let mut best = (0.0, (0.0, 0.0));
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        if len > best.0 {
            best = (len, ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0));
        }
    }
    best.1
}

/// Remove duplicated and almost collinear points.
fn simplify(ring: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut points: Vec<(f32, f32)> = vec![];
    for p in ring {
        if points
            .last()
            .is_none_or(|l| (l.0 - p.0).hypot(l.1 - p.1) > 0.5)
        {
            points.push(*p);
        }
    }
    if points.len() > 1 && {
        let (f, l) = (points[0], points[points.len() - 1]);
        (f.0 - l.0).hypot(f.1 - l.1) <= 0.5
    } {
        points.pop();
    }
    let mut changed = true;
    while changed && points.len() > 3 {
        changed = false;
        for i in 0..points.len() {
            let n = points.len();
            let (a, b, c) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
            let cross = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
            let base = (c.0 - a.0).hypot(c.1 - a.1).max(1e-3);
            if (cross / base).abs() < 0.3 {
                points.remove(i);
                changed = true;
                break;
            }
        }
    }
    points
}

pub fn buildings(ctx: &mut Ctx) -> Buildings {
    let mut roofs = empty_layer(ctx.w, ctx.h);
    let mut interiors = empty_layer(ctx.w, ctx.h);
    let mut shadow_mask = Mask::new(ctx.w, ctx.h);
    let mut footprint = Mask::new(ctx.w, ctx.h);
    let mut result = vec![];
    let ppm2 = ctx.m(1.0) * ctx.m(1.0);
    let wall_px = ctx.m(ctx.params.buildings.wall_m);
    let light = (-std::f32::consts::FRAC_1_SQRT_2, -std::f32::consts::FRAC_1_SQRT_2);

    for feature in ctx.data.buildings.iter() {
        if matches!(feature.tag("building"), Some("roof" | "construction"))
            || feature.tag("location") == Some("underground")
        {
            continue;
        }
        for ring in ctx.data.outer_rings(&feature.geometry) {
            let ring = simplify(&ring);
            if ring.len() < 3 {
                continue;
            }
            let area_m2 = ring_area(&ring) / ppm2;
            if area_m2 < ctx.params.buildings.min_area_m2 {
                continue;
            }
            let rings = vec![ring.clone()];
            let height = height_m(feature, ctx);
            let shadow_len =
                ctx.m(height * ctx.params.shadows.length_factor) / std::f32::consts::SQRT_2;
            let Some((mask, origin)) = ctx.area_mask(&rings, shadow_len + 4.0) else {
                continue;
            };
            let hash = id_hash(&feature.id, ctx.params.seed);
            let (angle, center, half_len, half_width) = oriented_box(&ring);
            let (ac, as_) = (angle.cos(), angle.sin());
            let flat = is_flat(feature, area_m2);

            // Shadow (prism swept toward bottom right)
            let shadow = mask.swept_shadow(shadow_len, shadow_len, 0.0);
            for y in 0..shadow.h {
                for x in 0..shadow.w {
                    let (gx, gy) = (x as i64 + origin.0, y as i64 + origin.1);
                    if gx < ctx.w as i64 && gy < ctx.h as i64 {
                        let i = (gy as u32 * ctx.w + gx as u32) as usize;
                        shadow_mask.data[i] = shadow_mask.data[i].max(shadow.at(x, y));
                        footprint.data[i] = footprint.data[i].max(mask.at(x, y));
                    }
                }
            }

            // Roof
            let roof = ctx.pack.single("roof", hash);
            let transform = TexTransform::new(angle, unit(hash >> 8) * 300.0, 0.0);
            let roof_tint = 0.85 + unit(hash >> 32) * 0.25;
            for_mask_pixels(&mut roofs, &mask, origin, |x, y, m, px| {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let (u, v) = transform.apply(fx, fy);
                let mut color = roof.sample(u, v, 0.5);
                let (dx, dy) = (fx - center.0, fy - center.1);
                let s = dx * ac + dy * as_; // along ridge
                let t = -dx * as_ + dy * ac; // across ridge
                let brightness = if flat {
                    0.82
                } else {
                    // Hipped roof faces: sides along the ridge, and ends
                    let hip = (half_len - half_width).max(0.0);
                    let normal = if s.abs() - hip > t.abs() {
                        let sign = s.signum();
                        (ac * sign, as_ * sign)
                    } else {
                        let sign = t.signum();
                        (-as_ * sign, ac * sign)
                    };
                    let facing = normal.0 * light.0 + normal.1 * light.1;
                    // Ridge line slightly lighter
                    let ridge = if t.abs() < 0.8 && s.abs() < hip + 0.5 {
                        0.08
                    } else {
                        0.0
                    };
                    1.0 + 0.2 * facing + ridge
                };
                for c in color.iter_mut().take(3) {
                    *c = (*c * brightness * roof_tint).min(255.0);
                }
                blend(px, color, m);
            });
            // Eaves outline
            let mut outline = Canvas::new(mask.w, mask.h);
            let local = (origin.0 as f32, origin.1 as f32);
            if let Some(path) = rings_path(&rings, local) {
                outline.stroke(
                    &path,
                    &Stroke {
                        width: 1.2,
                        line_join: LineJoin::Round,
                        ..Default::default()
                    },
                );
            }
            let mut outline = outline.mask();
            outline.intersect(&mask);
            paint_color(&mut roofs, &outline, origin, [20, 15, 10, 150]);

            // Interior: floor + walls with a door
            let floor = ctx.pack.single("floor", hash >> 4);
            paint_texture(
                &mut interiors,
                &mask,
                origin,
                floor,
                TexTransform::new(angle, 0.0, 0.0),
                &ctx.noise,
                0,
                0.0,
            );
            let door = door_point(&ring);
            let mut walls = Canvas::new(mask.w, mask.h);
            if let Some(path) = rings_path(&rings, local) {
                walls.stroke(
                    &path,
                    &Stroke {
                        width: wall_px * 2.0,
                        line_cap: LineCap::Square,
                        line_join: LineJoin::Miter,
                        ..Default::default()
                    },
                );
            }
            let mut walls = walls.mask();
            walls.intersect(&mask);
            let mut door_canvas = Canvas::new(mask.w, mask.h);
            if let Some(path) =
                PathBuilder::from_circle(door.0 - local.0, door.1 - local.1, ctx.m(0.7))
            {
                door_canvas.fill(&path);
            }
            walls.subtract(&door_canvas.mask());
            paint_color(&mut interiors, &walls, origin, [62, 50, 40, 255]);

            // Natures: floor, 1 tile thick walls, door
            let t = TILE_SIZE as f32;
            let (x0, y0, x1, y1) = crate::data::bounds(&rings);
            let tx0 = (x0 / t).floor().max(0.0) as i64 - 1;
            let ty0 = (y0 / t).floor().max(0.0) as i64 - 1;
            let tx1 = ((x1 / t).ceil() as i64 + 1).min(ctx.terrain.w as i64);
            let ty1 = ((y1 / t).ceil() as i64 + 1).min(ctx.terrain.h as i64);
            let inside = |tx: i64, ty: i64| {
                point_in_ring(((tx as f32 + 0.5) * t, (ty as f32 + 0.5) * t), &ring)
            };
            for ty in ty0.max(0)..ty1 {
                for tx in tx0.max(0)..tx1 {
                    if !inside(tx, ty) {
                        continue;
                    }
                    let border = !inside(tx - 1, ty)
                        || !inside(tx + 1, ty)
                        || !inside(tx, ty - 1)
                        || !inside(tx, ty + 1);
                    let near_door = ((tx as f32 + 0.5) * t - door.0)
                        .hypot((ty as f32 + 0.5) * t - door.1)
                        < ctx.m(1.2);
                    let nature = if border && !near_door {
                        Nature::BrickWall
                    } else {
                        Nature::Concrete
                    };
                    ctx.terrain.set(tx, ty, nature);
                }
            }
            ctx.occupy(&mask, origin);

            let clamped: Vec<(f32, f32)> = ring
                .iter()
                .map(|(x, y)| (x.clamp(0.0, ctx.w as f32), y.clamp(0.0, ctx.h as f32)))
                .collect();
            if ring_area(&clamped) > ppm2 * 4.0 {
                result.push(Building {
                    id: feature.id.clone(),
                    ring: clamped,
                    center,
                    height_m: height,
                });
            }
        }
    }

    let mut shadows = empty_layer(ctx.w, ctx.h);
    let softness = ctx.m(ctx.params.shadows.softness_m);
    let mut shadow_mask = if softness >= 1.0 {
        shadow_mask.blur(softness)
    } else {
        shadow_mask
    };
    shadow_mask.subtract(&footprint);
    paint_color(
        &mut shadows,
        &shadow_mask,
        (0, 0),
        [0, 0, 0, (ctx.params.shadows.building_opacity * 255.0) as u8],
    );

    Buildings {
        roofs,
        shadows,
        interiors,
        buildings: result,
    }
}

/// Place capture flags on building clusters (or at the map center).
pub fn flags(ctx: &Ctx, buildings: &[Building]) -> Vec<(String, f32, f32, f32, f32)> {
    let (w, h) = (ctx.w as f32, ctx.h as f32);
    type Cell<'a> = (usize, Vec<&'a Building>, (f32, f32, f32, f32));
    let mut cells: Vec<Cell> = vec![];
    // 3x3 grid on the central 70% of the map
    let (mx, my) = (w * 0.15, h * 0.15);
    let (cw, ch) = (w * 0.7 / 3.0, h * 0.7 / 3.0);
    for cy in 0..3 {
        for cx in 0..3 {
            let rect = (
                mx + cx as f32 * cw,
                my + cy as f32 * ch,
                mx + (cx + 1) as f32 * cw,
                my + (cy + 1) as f32 * ch,
            );
            let inside: Vec<&Building> = buildings
                .iter()
                .filter(|b| {
                    b.center.0 >= rect.0
                        && b.center.0 < rect.2
                        && b.center.1 >= rect.1
                        && b.center.1 < rect.3
                })
                .collect();
            if !inside.is_empty() {
                cells.push((cy * 3 + cx, inside, rect));
            }
        }
    }
    cells.sort_by_key(|c| std::cmp::Reverse(c.1.len()));
    cells.truncate(5);

    let margin = ctx.m(12.0);
    let mut flags: Vec<(String, f32, f32, f32, f32)> = vec![];
    for (index, inside, rect) in cells {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for building in inside {
            for (x, y) in &building.ring {
                b = (b.0.min(*x), b.1.min(*y), b.2.max(*x), b.3.max(*y));
            }
        }
        let x0 = (b.0 - margin).max(rect.0);
        let y0 = (b.1 - margin).max(rect.1);
        let x1 = (b.2 + margin).min(rect.2);
        let y1 = (b.3 + margin).min(rect.3);
        let center = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let name = nearest_name(ctx, center).unwrap_or_else(|| format!("Sector{}", index + 1));
        flags.push((name, x0, y0, (x1 - x0).max(ctx.m(10.0)), (y1 - y0).max(ctx.m(10.0))));
    }
    if flags.is_empty() {
        let size = ctx.m(60.0).min(w / 3.0).min(h / 3.0);
        flags.push((
            nearest_name(ctx, (w / 2.0, h / 2.0)).unwrap_or_else(|| "Center".into()),
            w / 2.0 - size / 2.0,
            h / 2.0 - size / 2.0,
            size,
            size,
        ));
    }
    // Unique names
    let mut seen = std::collections::HashMap::new();
    for flag in &mut flags {
        let count = seen.entry(flag.0.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            flag.0 = format!("{}{}", flag.0, count);
        }
    }
    flags
}

/// Name of the nearest named road (or place), as a compact identifier.
fn nearest_name(ctx: &Ctx, p: (f32, f32)) -> Option<String> {
    let mut best: Option<(f32, &str)> = None;
    for feature in ctx.data.roads.iter().chain(&ctx.data.landuse) {
        let Some(name) = feature.tag("name") else {
            continue;
        };
        let points: Vec<(f32, f32)> = match ctx.data.line(&feature.geometry) {
            Some(line) => line,
            None => ctx.data.outer_rings(&feature.geometry).concat(),
        };
        for q in points {
            let d = (q.0 - p.0).hypot(q.1 - p.1);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, name));
            }
        }
    }
    let (distance, name) = best?;
    if distance > ctx.m(120.0) {
        return None;
    }
    let compact: String = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect();
    (!compact.is_empty()).then_some(compact)
}

