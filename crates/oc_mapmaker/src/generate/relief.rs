//! Elevation: per tile heights (`height` tmx layer) and hillshade art layer.

use image::RgbaImage;
use rayon::prelude::*;

use super::Ctx;
use crate::{
    params::TILE_SIZE,
    raster::{Mask, empty_layer, paint_relief},
};

/// Max z value (height tileset has 100 tiles).
const MAX_Z: f32 = 99.0;

/// Returns (hillshade layer, z per tile, meters per z).
pub fn relief(ctx: &Ctx) -> (RgbaImage, Vec<u8>, f32) {
    let (tw, th) = (ctx.terrain.w, ctx.terrain.h);
    let mut layer = empty_layer(ctx.w, ctx.h);
    let Some(elevation) = &ctx.data.elevation else {
        return (layer, vec![0; (tw * th) as usize], 0.1);
    };

    // Elevation (meters) at each tile center
    let t = TILE_SIZE as f32;
    let tiles: Vec<f32> = (0..tw * th)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % tw) as f32 * t + t / 2.0, (i / tw) as f32 * t + t / 2.0);
            let (lon, lat) = ctx.data.lonlat(x, y);
            elevation.at(lon, lat)
        })
        .collect();
    let min = tiles.iter().copied().fold(f32::INFINITY, f32::min);
    let max = tiles.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let meters_per_z = (((max - min) / MAX_Z).max(0.1) * 100.0).ceil() / 100.0;
    let heights = tiles
        .iter()
        .map(|e| ((e - min) / meters_per_z).round().clamp(0.0, MAX_Z) as u8)
        .collect();
    ctx.progress.log(format!(
        "Elevation {min:.1}m..{max:.1}m, {meters_per_z} m per z"
    ));

    if ctx.params.relief.hillshade > 0.0 {
        // Hillshade on tile grid (1 tile = 1 meter), light from top-left (azimuth 315°, 45° high)
        let grid = Mask {
            w: tw,
            h: th,
            data: tiles,
        };
        let exaggeration = ctx.params.relief.exaggeration;
        let (lx, ly, lz) = (-0.5f32, -0.5f32, std::f32::consts::FRAC_1_SQRT_2);
        let flat = lz;
        let mut shade = Mask::new(tw, th);
        shade
            .data
            .par_chunks_mut(tw as usize)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, v) in row.iter_mut().enumerate() {
                    let (x, y) = (x as i64, y as i64);
                    let e = |dx: i64, dy: i64| {
                        grid.get(
                            (x + dx).clamp(0, tw as i64 - 1),
                            (y + dy).clamp(0, th as i64 - 1),
                        )
                    };
                    // Slope over 2 tiles (2 meters each side for smoothing)
                    let dzdx = (e(2, 0) - e(-2, 0)) / 4.0 * exaggeration;
                    let dzdy = (e(0, 2) - e(0, -2)) / 4.0 * exaggeration;
                    let (nx, ny, nz) = (-dzdx, -dzdy, 1.0);
                    let len = (nx * nx + ny * ny + nz * nz).sqrt();
                    let light = (nx * lx + ny * ly + nz * lz) / len;
                    *v = ((light - flat) * 2.5).clamp(-1.0, 1.0);
                }
            });
        // Upsample to pixels
        let mut relief = Mask::new(ctx.w, ctx.h);
        let w = ctx.w;
        relief
            .data
            .par_chunks_mut(w as usize)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, v) in row.iter_mut().enumerate() {
                    *v = shade.sample((x as f32 + 0.5) / t, (y as f32 + 0.5) / t);
                }
            });
        paint_relief(&mut layer, &relief, ctx.params.relief.hillshade);
    }

    (layer, heights, meters_per_z)
}
