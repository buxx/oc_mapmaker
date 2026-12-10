//! Forest canopy painted in the background (Close Combat style): dense forests are not only
//! made of decor sprites but of a continuous, shaded crown cover, with self shadows and a drop
//! shadow on surrounding ground.

use image::RgbaImage;
use rayon::prelude::*;

use super::Ctx;
use crate::{
    data::{splitmix, unit},
    raster::{Mask, blend, empty_layer, smoothstep},
};

pub struct Canopy {
    /// Crowns (shaded texture), in background.
    pub image: RgbaImage,
    /// Drop shadow of the canopy on the ground around forests.
    pub shadow: RgbaImage,
}

/// Crown "height field": dome per crown (max), plus a per pixel crown tint value.
struct Crowns {
    height: Mask,
    tint: Mask,
}

/// Crown style: diameters range (meters), density, random salt.
#[derive(Clone, Copy)]
pub(crate) struct CrownStyle {
    pub min_m: f32,
    pub max_m: f32,
    /// Distance between crown centers relative to mean radius.
    pub spacing: f32,
    /// Minimum mask value for a crown center.
    pub threshold: f32,
    /// Crown centers must not be on occupied pixels (roads, buildings...).
    pub avoid_occupied: bool,
    pub salt: u64,
}

fn crowns(ctx: &Ctx, forest: &Mask, style: CrownStyle) -> Crowns {
    let (w, h) = (ctx.w, ctx.h);
    let r_min = ctx.m(style.min_m / 2.0);
    let r_max = ctx.m(style.max_m / 2.0);
    let step = ((r_min + r_max) * 0.5).max(1.0) * style.spacing;
    let mut height = Mask::new(w, h);
    let mut tint = Mask::new(w, h);
    // Jittered grid of crown centers, inside forest (slightly beyond border: crowns overhang)
    let mut seed = ctx.params.seed ^ 0x00C4_A09F ^ style.salt;
    let mut rnd = move || {
        seed = splitmix(seed);
        unit(seed)
    };
    let mut centers = vec![];
    let mut y = 0.0;
    while y < h as f32 {
        let mut x = 0.0;
        while x < w as f32 {
            let p = (x + rnd() * step, y + rnd() * step);
            let r = r_min + (r_max - r_min) * rnd().powf(1.5);
            let tint_value = rnd();
            let wobble = rnd();
            if p.0 < w as f32
                && p.1 < h as f32
                && forest.sample(p.0, p.1) > style.threshold
                && (!style.avoid_occupied || ctx.occupied.sample(p.0, p.1) < 0.3)
            {
                centers.push((p, r, tint_value, wobble));
            }
            x += step;
        }
        y += step;
    }
    // Rasterize by rows of a coarse bucket grid to keep it parallel
    let bucket = (r_max * 2.6).ceil().max(8.0) as u32;
    let bw = w.div_ceil(bucket) as usize;
    let bh = h.div_ceil(bucket) as usize;
    let mut buckets: Vec<Vec<usize>> = vec![vec![]; bw * bh];
    for (i, ((x, y), r, _, _)) in centers.iter().enumerate() {
        let bx0 = ((x - r) / bucket as f32).floor().max(0.0) as usize;
        let by0 = ((y - r) / bucket as f32).floor().max(0.0) as usize;
        let bx1 = (((x + r) / bucket as f32).floor() as usize).min(bw - 1);
        let by1 = (((y + r) / bucket as f32).floor() as usize).min(bh - 1);
        for by in by0..=by1 {
            for bx in bx0..=bx1 {
                buckets[by * bw + bx].push(i);
            }
        }
    }
    let noise = &ctx.noise;
    height
        .data
        .par_chunks_mut(w as usize)
        .zip(tint.data.par_chunks_mut(w as usize))
        .enumerate()
        .for_each(|(y, (hrow, trow))| {
            let by = y / bucket as usize;
            for x in 0..w as usize {
                let bx = x / bucket as usize;
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let lobes = noise.detail(fx * 1.6, fy * 1.6) - 0.5;
                let mut best = 0.0f32;
                let mut best_tint = 0.5;
                for &i in &buckets[by * bw + bx] {
                    let ((cx, cy), r, t, wobble) = centers[i];
                    let d = (fx - cx).hypot(fy - cy);
                    // Irregular (lobed) crown outline
                    let angle = (fy - cy).atan2(fx - cx);
                    let rr = r
                        * (1.0
                            + 0.18 * (angle * 5.0 + wobble * std::f32::consts::TAU).sin()
                            + 0.35 * lobes);
                    if d >= rr {
                        continue;
                    }
                    let q = d / rr;
                    let z = r * (1.0 - q * q).sqrt();
                    if z > best {
                        best = z;
                        best_tint = t;
                    }
                }
                hrow[x] = best;
                trow[x] = best_tint;
            }
        });
    Crowns { height, tint }
}

/// Paint shaded crowns (texture `material`) where `mask` is set. Returns the image and the
/// coverage mask.
pub(crate) fn paint_crowns(
    ctx: &Ctx,
    mask: &Mask,
    style: CrownStyle,
    material: &str,
) -> (RgbaImage, Mask) {
    let (w, h) = (ctx.w, ctx.h);
    let mut image = empty_layer(w, h);
    let crowns = crowns(ctx, mask, style);
    let texture = ctx.pack.material(material);
    let noise = &ctx.noise;
    let light = (
        -std::f32::consts::FRAC_1_SQRT_2,
        -std::f32::consts::FRAC_1_SQRT_2,
    );
    // Sun elevation: height drop per pixel along the light ray for self shadows
    let slope = 0.45;
    let max_ray = ctx.m(style.max_m * 0.7) as i64;
    let hgt = &crowns.height;
    let r_core = ctx.m(style.min_m / 2.0) * 0.9;
    let mut coverage = Mask::new(w, h);
    coverage
        .data
        .par_chunks_mut(w as usize)
        .enumerate()
        .for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                *v = smoothstep(0.0, 1.5, hgt.at(x as u32, y as u32));
            }
        });
    image
        .par_chunks_mut(w as usize * 4)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..w as usize {
                let z = hgt.at(x as u32, y as u32);
                if z <= 0.0 {
                    continue;
                }
                let (xi, yi) = (x as i64, y as i64);
                let gx = (hgt.get(xi + 1, yi) - hgt.get(xi - 1, yi)) / 2.0;
                let gy = (hgt.get(xi, yi + 1) - hgt.get(xi, yi - 1)) / 2.0;
                // Normal (-gx, -gy, 1): lit when facing top-left
                let n_len = (gx * gx + gy * gy + 1.0).sqrt();
                let facing = (-gx * light.0 - gy * light.1) / n_len;
                let mut brightness = 0.8 + 0.7 * facing;
                // Self shadow: a higher crown toward the light
                let mut shadowed = 0.0f32;
                let mut k = 2;
                while k <= max_ray {
                    let d = k as f32 * std::f32::consts::FRAC_1_SQRT_2;
                    let hz = hgt.get(xi - d as i64, yi - d as i64);
                    let excess = hz - (z + k as f32 * slope);
                    if excess > 0.0 {
                        shadowed = shadowed.max((excess / 3.0).min(1.0));
                    }
                    k += 2;
                }
                brightness *= 1.0 - 0.65 * shadowed;
                // Crown edge darker (depth), crown core lighter
                let edge = smoothstep(0.0, r_core, z);
                brightness *= 0.35 + 0.65 * edge;
                let (fx, fy) = (x as f32, y as f32);
                // Large scale variation: groups of taller / lit trees and darker masses
                let macro_light = noise.large_salted(fx * 3.0, fy * 3.0, 71 + style.salt as u32);
                brightness *= 1.0 + (macro_light - 0.5) * 0.7;
                let variant = noise.large_salted(fx, fy, 61 + style.salt as u32);
                let mut color = texture.sample(fx + 0.5, fy + 0.5, variant);
                // Per crown hue/brightness variation
                let t = crowns.tint.at(x as u32, y as u32);
                let tone = 0.85 + 0.3 * t;
                color[0] *= brightness * tone * (0.95 + 0.1 * (1.0 - t));
                color[1] *= brightness * tone;
                color[2] *= brightness * tone * 0.95;
                let alpha = smoothstep(0.0, 1.5, z);
                blend(&mut row[x * 4..x * 4 + 4], color, alpha);
            }
        });
    (image, coverage)
}

/// Paint forest canopy. `forest` is the (roughened) forest mask.
pub(crate) fn canopy(ctx: &Ctx, forest: &Mask) -> Canopy {
    let (w, h) = (ctx.w, ctx.h);
    let mut shadow = empty_layer(w, h);
    if forest.is_empty() || !ctx.params.trees.canopy {
        return Canopy {
            image: empty_layer(w, h),
            shadow,
        };
    }
    let tp = &ctx.params.trees;
    let style = CrownStyle {
        min_m: tp.canopy_crown_min_m,
        max_m: tp.canopy_crown_max_m,
        spacing: 0.95,
        threshold: 0.35,
        avoid_occupied: true,
        salt: 0,
    };
    let (image, coverage) = paint_crowns(ctx, forest, style, "canopy");
    // Drop shadow of the canopy (on ground and clearings), light from top-left
    let d = ctx.m(ctx.params.trees.canopy_crown_max_m * 1.2 * ctx.params.shadows.length_factor)
        / std::f32::consts::SQRT_2;
    let mut drop = coverage.swept_shadow(d, d, ctx.m(ctx.params.shadows.softness_m) * 2.0);
    drop.subtract(&coverage);
    let opacity = ctx.params.shadows.tree_opacity;
    shadow
        .par_chunks_mut(w as usize * 4)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..w as usize {
                let v = drop.at(x as u32, y as u32);
                if v > 0.0 {
                    blend(
                        &mut row[x * 4..x * 4 + 4],
                        [0.0, 0.0, 0.0, 255.0],
                        v * opacity,
                    );
                }
            }
        });
    Canopy { image, shadow }
}
