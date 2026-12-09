use std::collections::HashMap;

use image::RgbaImage;

use crate::template::Template;

#[derive(Debug, Clone, Copy)]
pub struct Params {
    /// Min score, see [`Found::score`]
    pub min_score: f32,
    /// Score penalty per unit of [`Found::peak_diff`]
    pub peak_penalty: f32,
    /// Min [`Found::gain`]
    pub min_gain: f32,
    /// Max [`Found::brighter`]
    pub max_brighter: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Found {
    /// Top-left pixel of the template in the image
    pub x: u32,
    pub y: u32,
    /// Normalized cross-correlation with template (shape similarity, -1..=1, insensitive to
    /// brightness and contrast)
    pub ncc: f32,
    /// Contrast relative to template contrast (1.0 = same contrast)
    pub gain: f32,
    /// See [`Template::peak_diff`]
    pub peak_diff: u32,
    /// See [`Template::brighter`]
    pub brighter: f32,
    /// `ncc - peak_diff * peak_penalty`
    pub score: f32,
}

impl Found {
    /// Center of the template, in pixels
    pub fn center(&self, template: &Template) -> (f32, f32) {
        (
            self.x as f32 + template.width() as f32 / 2.,
            self.y as f32 + template.height() as f32 / 2.,
        )
    }
}

/// Find template occurrences. Memory: only matching positions are stored (no score map).
pub fn find(img: &RgbaImage, template: &Template, params: &Params) -> Vec<Found> {
    let (w, h) = img.dimensions();
    let (tw, th) = (template.width(), template.height());
    if w < tw || h < th {
        return vec![];
    }

    let mut candidates = vec![];
    for y in 0..=(h - th) {
        for x in 0..=(w - tw) {
            // Cheap test first: ncc is at most 1
            let peak_diff = template.peak_diff(img, x, y);
            if 1. - peak_diff as f32 * params.peak_penalty < params.min_score {
                continue;
            }
            let (ncc, gain) = template.ncc(img, x, y);
            let score = ncc - peak_diff as f32 * params.peak_penalty;
            if score < params.min_score || gain < params.min_gain {
                continue;
            }
            let brighter = template.brighter(img, x, y);
            if brighter <= params.max_brighter {
                candidates.push(Found {
                    x,
                    y,
                    ncc,
                    gain,
                    peak_diff,
                    brighter,
                    score,
                });
            }
        }
    }

    // Non-maximum suppression: keep best score, drop ones closer than half template size (a
    // shifted window on the same occurrence), but keep touching occurrences
    let (dw, dh) = (tw.div_ceil(2), th.div_ceil(2));
    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    // Grid of kept occurrences (cell = template size) to only check neighbour cells
    let mut grid: HashMap<(u32, u32), Vec<Found>> = HashMap::new();
    let mut kept: Vec<Found> = vec![];
    for c in candidates {
        let (gx, gy) = (c.x / tw, c.y / th);
        let overlaps = (gy.saturating_sub(1)..=gy + 1).any(|ny| {
            (gx.saturating_sub(1)..=gx + 1).any(|nx| {
                grid.get(&(nx, ny)).is_some_and(|cell| {
                    cell.iter()
                        .any(|k| k.x.abs_diff(c.x) < dw && k.y.abs_diff(c.y) < dh)
                })
            })
        });
        if !overlaps {
            grid.entry((gx, gy)).or_default().push(c);
            kept.push(c);
        }
    }
    kept.sort_by_key(|f| (f.y, f.x));
    kept
}

/// Contact sheet of occurrences (zoomed crops sorted by score, worst first) to review detection.
/// Each crop has a colored bar under it: score from red (min_score) to green (1.0).
pub fn sheet(img: &RgbaImage, template: &Template, found: &[Found], min_score: f32) -> RgbaImage {
    const CONTEXT: u32 = 6;
    const ZOOM: u32 = 3;
    const COLUMNS: u32 = 25;
    let (tw, th) = (template.width(), template.height());
    let (cw, ch) = ((tw + 2 * CONTEXT) * ZOOM, (th + 2 * CONTEXT) * ZOOM);
    let (cell_w, cell_h) = (cw + 2, ch + 6);

    let mut sorted = found.to_vec();
    sorted.sort_by(|a, b| a.score.total_cmp(&b.score));
    let rows = (sorted.len() as u32).div_ceil(COLUMNS).max(1);
    let mut out = RgbaImage::from_pixel(COLUMNS * cell_w, rows * cell_h, image::Rgba([255; 4]));

    for (i, f) in sorted.iter().enumerate() {
        let (ox, oy) = ((i as u32 % COLUMNS) * cell_w, (i as u32 / COLUMNS) * cell_h);
        for y in 0..ch {
            for x in 0..cw {
                let sx = f.x as i64 - CONTEXT as i64 + (x / ZOOM) as i64;
                let sy = f.y as i64 - CONTEXT as i64 + (y / ZOOM) as i64;
                let p = if sx >= 0 && sy >= 0 && sx < img.width() as i64 && sy < img.height() as i64
                {
                    *img.get_pixel(sx as u32, sy as u32)
                } else {
                    image::Rgba([0, 0, 0, 255])
                };
                out.put_pixel(ox + x, oy + y, p);
            }
        }
        let t = ((f.score - min_score) / (1. - min_score)).clamp(0., 1.);
        let color = image::Rgba([((1. - t) * 255.) as u8, (t * 255.) as u8, 0, 255]);
        for y in ch + 1..ch + 4 {
            for x in 0..cw {
                out.put_pixel(ox + x, oy + y, color);
            }
        }
    }
    out
}
