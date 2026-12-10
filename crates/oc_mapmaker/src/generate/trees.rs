//! Trees placement (forests, orchards, rows, isolated, hedges, scattered), shadows and preview.

use std::collections::HashSet;

use image::RgbaImage;
use osm_extractor::feature::{Feature, Geometry};

use super::Ctx;
use crate::{
    data::{id_hash, point_in_ring, rings_path, splitmix, unit},
    pack::TreeKind,
    params::TILE_SIZE,
    raster::{Mask, draw_sprite, empty_layer, paint_color, sample_clamped},
    terrain::Nature,
};

/// Number of crown size classes (one decor tile per sprite and class).
pub const SIZE_CLASSES: usize = 3;

#[derive(Debug, Clone)]
pub struct Tree {
    pub tx: u32,
    pub ty: u32,
    /// Sprite index in pack trees.
    pub sprite: usize,
    pub class: usize,
    pub kind: TreeKind,
}

impl Tree {
    /// Pixel center of the decor sprite (see decor tileset offset in export).
    pub fn center(&self) -> (f32, f32) {
        let t = TILE_SIZE as f32;
        (self.tx as f32 * t + 2.0, self.ty as f32 * t + 2.0)
    }
}

/// Crown diameter (meters) of a size class.
pub fn class_crown_m(ctx_min: f32, ctx_max: f32, class: usize) -> f32 {
    ctx_min + (ctx_max - ctx_min) * class as f32 / (SIZE_CLASSES - 1) as f32
}

/// Same rotation as OpenCombat GUI gives to decor sprites (`oc_battle_gui::ingame::tile`),
/// converted to image coordinates (y down).
pub fn game_rotation(tile_index: u64) -> f32 {
    let mut z = tile_index.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let angle = (z as f64 / u64::MAX as f64) as f32 * std::f32::consts::TAU;
    -angle
}

pub struct Trees {
    pub shadows: RgbaImage,
    pub preview: RgbaImage,
    pub trees: Vec<Tree>,
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = splitmix(self.0);
        unit(self.0)
    }
    fn index(&mut self, n: usize) -> usize {
        ((self.next() * n as f32) as usize).min(n.saturating_sub(1))
    }
}

/// Bridson poisson disk sampling on the map, keeping points accepted by `accept`.
fn poisson(
    w: f32,
    h: f32,
    radius: f32,
    rng: &mut Rng,
    accept: impl Fn(f32, f32) -> bool,
) -> Vec<(f32, f32)> {
    let cell = radius / std::f32::consts::SQRT_2;
    let gw = (w / cell).ceil() as usize + 1;
    let gh = (h / cell).ceil() as usize + 1;
    let mut grid: Vec<Option<(f32, f32)>> = vec![None; gw * gh];
    let mut points = vec![];
    let mut active = vec![];
    let fits = |grid: &Vec<Option<(f32, f32)>>, p: (f32, f32)| {
        let (gx, gy) = ((p.0 / cell) as i64, (p.1 / cell) as i64);
        for y in (gy - 2).max(0)..=(gy + 2).min(gh as i64 - 1) {
            for x in (gx - 2).max(0)..=(gx + 2).min(gw as i64 - 1) {
                if let Some(q) = grid[y as usize * gw + x as usize]
                    && (q.0 - p.0).hypot(q.1 - p.1) < radius
                {
                    return false;
                }
            }
        }
        true
    };
    // Seed: a coarse jittered grid of candidates so that disconnected areas are all reached
    let seed_step = radius * 6.0;
    let mut y = seed_step / 2.0;
    while y < h {
        let mut x = seed_step / 2.0;
        while x < w {
            let p = (
                (x + (rng.next() - 0.5) * seed_step).clamp(0.0, w - 1.0),
                (y + (rng.next() - 0.5) * seed_step).clamp(0.0, h - 1.0),
            );
            if accept(p.0, p.1) && fits(&grid, p) {
                grid[(p.1 / cell) as usize * gw + (p.0 / cell) as usize] = Some(p);
                points.push(p);
                active.push(p);
            }
            x += seed_step;
        }
        y += seed_step;
    }
    while !active.is_empty() {
        let i = rng.index(active.len());
        let base = active[i];
        let mut found = false;
        for _ in 0..20 {
            let angle = rng.next() * std::f32::consts::TAU;
            let distance = radius * (1.0 + rng.next());
            let p = (
                base.0 + angle.cos() * distance,
                base.1 + angle.sin() * distance,
            );
            if p.0 < 0.0 || p.1 < 0.0 || p.0 >= w || p.1 >= h {
                continue;
            }
            if accept(p.0, p.1) && fits(&grid, p) {
                grid[(p.1 / cell) as usize * gw + (p.0 / cell) as usize] = Some(p);
                points.push(p);
                active.push(p);
                found = true;
                break;
            }
        }
        if !found {
            active.swap_remove(i);
        }
    }
    points
}

/// Points along a polyline every `step` pixels (with jitter).
fn along(line: &[(f32, f32)], step: f32, jitter: f32, rng: &mut Rng) -> Vec<(f32, f32)> {
    let mut out = vec![];
    let mut carry = step / 2.0;
    for pair in line.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let mut d = carry;
        while d < len {
            let t = d / len;
            out.push((
                a.0 + (b.0 - a.0) * t + (rng.next() - 0.5) * jitter,
                a.1 + (b.1 - a.1) * t + (rng.next() - 0.5) * jitter,
            ));
            d += step;
        }
        carry = d - len;
    }
    out
}

fn tree_kind_of(feature: &Feature) -> Option<TreeKind> {
    match (feature.tag("leaf_type"), feature.tag("wood")) {
        (Some("needleleaved"), _) | (_, Some("coniferous")) => Some(TreeKind::Conifer),
        (Some("broadleaved"), _) | (_, Some("deciduous")) => Some(TreeKind::Deciduous),
        _ => None,
    }
}

pub(crate) fn trees(ctx: &mut Ctx, forest_mask: &Mask, hedge_lines: &[Vec<(f32, f32)>]) -> Trees {
    let mut shadows = empty_layer(ctx.w, ctx.h);
    let mut preview = empty_layer(ctx.w, ctx.h);
    if ctx.pack.trees.is_empty() {
        ctx.progress
            .log("No tree sprites in climate pack: no trees");
        return Trees {
            shadows,
            preview,
            trees: vec![],
        };
    }
    let tp = &ctx.params.trees;
    let (w, h) = (ctx.w as f32, ctx.h as f32);
    let mut rng = Rng(ctx.params.seed ^ 0x7123);
    // (x, y, kind, size class, is bush)
    let mut candidates: Vec<((f32, f32), TreeKind, Option<usize>)> = vec![];
    let free = |ctx: &Ctx, x: f32, y: f32| -> bool {
        x >= 0.0 && y >= 0.0 && x < w && y < h && ctx.occupied.at(x as u32, y as u32) < 0.3
    };

    // Forests: kind per forest polygon
    let mut conifer = ctx.full_canvas();
    let mut mixed = ctx.full_canvas();
    let mut broadleaved = ctx.full_canvas();
    for feature in &ctx.data.forests {
        let rings = ctx.data.rings(&feature.geometry);
        let Some(path) = rings_path(&rings, (0.0, 0.0)) else {
            continue;
        };
        match tree_kind_of(feature) {
            Some(TreeKind::Conifer) => conifer.fill(&path),
            Some(_) => broadleaved.fill(&path),
            None if feature.tag("leaf_type") == Some("mixed") => mixed.fill(&path),
            None => {}
        }
    }
    let conifer = conifer.mask();
    let mixed = mixed.mask();
    let broadleaved = broadleaved.mask();
    let conifer_ratio = ctx.pack.def.trees.default_conifer_ratio;
    let climate_conifer = ctx.pack.trees_of(TreeKind::Deciduous).is_empty();
    let forest_spacing = if tp.canopy {
        tp.canopy_tree_spacing_m
    } else {
        tp.forest_spacing_m
    };
    let generated = !tp.only_data_trees;
    let forest_points = if generated {
        poisson(w, h, ctx.m(forest_spacing), &mut rng, |x, y| {
            forest_mask.at(x as u32, y as u32) > 0.6 && free(ctx, x, y)
        })
    } else {
        vec![]
    };
    for p in forest_points {
        let (x, y) = (p.0 as u32, p.1 as u32);
        let kind = if conifer.at(x, y) > 0.5 || climate_conifer {
            TreeKind::Conifer
        } else if mixed.at(x, y) > 0.5 {
            if rng.next() < 0.5 {
                TreeKind::Conifer
            } else {
                TreeKind::Deciduous
            }
        } else if broadleaved.at(x, y) > 0.5 {
            TreeKind::Deciduous
        } else if ctx.noise.large_salted(p.0, p.1, 101) < conifer_ratio {
            // Untagged forests: conifer stands (large scale noise gives groups)
            TreeKind::Conifer
        } else {
            TreeKind::Deciduous
        };
        candidates.push((p, kind, None));
    }

    // Orchards: aligned rows
    for feature in ctx.data.landuse.iter().filter(|_| generated) {
        if feature.tag("landuse") != Some("orchard") {
            continue;
        }
        for ring in ctx.data.outer_rings(&feature.geometry) {
            if ring.len() < 3 {
                continue;
            }
            let hash = id_hash(&feature.id, ctx.params.seed);
            let (x0, y0, x1, y1) = crate::data::bounds(std::slice::from_ref(&ring));
            let step = ctx.m(tp.orchard_spacing_m);
            let angle = {
                let (a, b) = (ring[0], ring[1]);
                (b.1 - a.1).atan2(b.0 - a.0)
            };
            let (c, s) = (angle.cos(), angle.sin());
            let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let radius = (x1 - x0).hypot(y1 - y0) / 2.0;
            let n = (radius / step).ceil() as i64;
            for i in -n..=n {
                for j in -n..=n {
                    let (u, v) = (i as f32 * step, j as f32 * step);
                    let p = (
                        cx + u * c - v * s + (rng.next() - 0.5) * ctx.m(0.8),
                        cy + u * s + v * c + (rng.next() - 0.5) * ctx.m(0.8),
                    );
                    if point_in_ring(p, &ring) && free(ctx, p.0, p.1) && rng.next() > 0.08 {
                        candidates.push((p, TreeKind::Deciduous, Some((hash % 2) as usize)));
                    }
                }
            }
        }
    }

    // OSM trees and tree rows
    for feature in &ctx.data.trees {
        let kind = tree_kind_of(feature).unwrap_or(TreeKind::Deciduous);
        match &feature.geometry {
            Geometry::Point(p) => {
                let p = ctx.data.px(*p);
                let kind = if feature.tag("natural") == Some("shrub") {
                    TreeKind::Bush
                } else {
                    kind
                };
                // Size class from the crown diameter when known
                let class = feature
                    .tag("diameter_crown")
                    .and_then(|d| d.trim_end_matches(" m").parse::<f32>().ok())
                    .map(|d| {
                        (0..SIZE_CLASSES)
                            .min_by(|a, b| {
                                let da =
                                    (class_crown_m(tp.crown_min_m, tp.crown_max_m, *a) - d).abs();
                                let db =
                                    (class_crown_m(tp.crown_min_m, tp.crown_max_m, *b) - d).abs();
                                da.total_cmp(&db)
                            })
                            .unwrap_or(SIZE_CLASSES - 1)
                    })
                    .unwrap_or(SIZE_CLASSES - 1);
                if p.0 >= 0.0 && p.1 >= 0.0 && p.0 < w && p.1 < h {
                    candidates.push((p, kind, Some(class)));
                }
            }
            Geometry::LineString(_) => {
                if let Some(line) = ctx.data.line(&feature.geometry) {
                    for p in along(&line, ctx.m(tp.row_spacing_m), ctx.m(1.0), &mut rng) {
                        if free(ctx, p.0, p.1) {
                            candidates.push((p, kind, None));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // Trees in hedges
    if generated && tp.hedge_tree_spacing_m > 0.0 {
        for line in hedge_lines {
            for p in along(line, ctx.m(tp.hedge_tree_spacing_m), ctx.m(6.0), &mut rng) {
                if p.0 >= 0.0 && p.1 >= 0.0 && p.0 < w && p.1 < h && rng.next() > 0.3 {
                    candidates.push((p, TreeKind::Deciduous, None));
                }
            }
        }
    }

    // Scattered trees in open grass
    let hectares = (w / ctx.m(100.0)) * (h / ctx.m(100.0));
    let count = if generated {
        (hectares * tp.scattered_per_ha).round() as usize
    } else {
        0
    };
    let mut placed = 0;
    for _ in 0..count * 20 {
        if placed >= count {
            break;
        }
        let p = (rng.next() * w, rng.next() * h);
        let t = TILE_SIZE as f32;
        let nature = ctx.terrain.get(
            ((p.0 / t) as u32).min(ctx.terrain.w - 1),
            ((p.1 / t) as u32).min(ctx.terrain.h - 1),
        );
        if matches!(nature, Nature::ShortGrass | Nature::MiddleGrass)
            && free(ctx, p.0, p.1)
            && forest_mask.at(p.0 as u32, p.1 as u32) < 0.1
        {
            candidates.push((p, TreeKind::Deciduous, None));
            placed += 1;
        }
    }

    // Snap to tiles, one tree per tile
    let t = TILE_SIZE as f32;
    let mut taken = HashSet::new();
    let mut trees = vec![];
    for (p, kind, class) in candidates {
        let (tx, ty) = ((p.0 / t) as u32, (p.1 / t) as u32);
        if tx >= ctx.terrain.w || ty >= ctx.terrain.h || !taken.insert((tx, ty)) {
            continue;
        }
        let sprites = ctx.pack.trees_of(kind);
        let sprite = sprites[rng.index(sprites.len())];
        let class = class.unwrap_or_else(|| rng.index(SIZE_CLASSES));
        let kind = ctx.pack.trees[sprite].kind;
        trees.push(Tree {
            tx,
            ty,
            sprite,
            class,
            kind,
        });
    }
    ctx.progress.log(format!("{} tree(s)", trees.len()));

    // Shadows (no stacking: max of silhouettes) and preview
    let mut shadow_mask = Mask::new(ctx.w, ctx.h);
    for tree in &trees {
        let sprite = &ctx.pack.trees[tree.sprite].image;
        let crown = ctx.m(class_crown_m(tp.crown_min_m, tp.crown_max_m, tree.class));
        let scale = crown / sprite.width().max(sprite.height()) as f32;
        let (cx, cy) = tree.center();
        let angle = game_rotation((tree.ty * ctx.terrain.w + tree.tx) as u64);
        let height_m = crown / ctx.m(1.0) * 1.5;
        let d = ctx.m(height_m * ctx.params.shadows.length_factor) / std::f32::consts::SQRT_2;
        stamp(&mut shadow_mask, sprite, cx + d, cy + d, angle, scale);
        draw_sprite(&mut preview, sprite, cx, cy, angle, scale, None, 1.0);
        if tree.kind != TreeKind::Bush {
            ctx.terrain
                .set(tree.tx as i64, tree.ty as i64, Nature::Trunk);
        } else {
            // Bushes block like hedges, on their crown
            let r = (class_crown_m(tp.crown_min_m, tp.crown_max_m, tree.class) / 2.0 * 0.7).round()
                as i64;
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx * dx + dy * dy <= r * r {
                        ctx.terrain
                            .set(tree.tx as i64 + dx, tree.ty as i64 + dy, Nature::Hedge);
                    }
                }
            }
        }
    }
    let softness = ctx.m(ctx.params.shadows.softness_m) * 1.5;
    let shadow_mask = if softness >= 1.0 {
        shadow_mask.blur(softness)
    } else {
        shadow_mask
    };
    paint_color(
        &mut shadows,
        &shadow_mask,
        (0, 0),
        [0, 0, 0, (ctx.params.shadows.tree_opacity * 255.0) as u8],
    );

    Trees {
        shadows,
        preview,
        trees,
    }
}

/// Stamp sprite silhouette (alpha) into mask, keeping max.
fn stamp(mask: &mut Mask, sprite: &RgbaImage, cx: f32, cy: f32, angle: f32, scale: f32) {
    let (sw, sh) = (sprite.width() as f32, sprite.height() as f32);
    let radius = (sw.hypot(sh) / 2.0 * scale).ceil();
    let (cos, sin) = (angle.cos(), angle.sin());
    let x0 = (cx - radius).floor().max(0.0) as u32;
    let y0 = (cy - radius).floor().max(0.0) as u32;
    let x1 = ((cx + radius).ceil().max(0.0) as u32).min(mask.w);
    let y1 = ((cy + radius).ceil().max(0.0) as u32).min(mask.h);
    for y in y0..y1 {
        for x in x0..x1 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let u = (dx * cos + dy * sin) / scale + sw / 2.0;
            let v = (-dx * sin + dy * cos) / scale + sh / 2.0;
            if u < 0.0 || v < 0.0 || u >= sw || v >= sh {
                continue;
            }
            let a = sample_clamped(sprite, u, v)[3] / 255.0;
            let i = (y * mask.w + x) as usize;
            if a > mask.data[i] {
                mask.data[i] = a;
            }
        }
    }
}
