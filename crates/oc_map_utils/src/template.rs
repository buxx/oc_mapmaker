use std::path::Path;

use anyhow::{Context, Result, bail};
use image::RgbaImage;

/// Reference sprite (ex: trunk.png) searched in, or drawn on, a map image.
pub struct Template {
    pub image: RgbaImage,
    /// Pixels used for matching (mostly opaque ones)
    core: Vec<(u32, u32, [u8; 3])>,
    /// Core RGB values minus their mean (for normalized cross-correlation)
    centered: Vec<f32>,
    centered_norm: f32,
    /// Core pixels darker than core mean
    dark: Vec<(u32, u32, [u8; 3])>,
    /// Brightest core color
    peak: [u8; 3],
}

impl Template {
    pub fn load(path: &Path) -> Result<Self> {
        let image = image::open(path)
            .with_context(|| format!("Open template {}", path.display()))?
            .to_rgba8();
        let core = image
            .enumerate_pixels()
            .filter(|(_, _, p)| p[3] >= 128)
            .map(|(x, y, p)| (x, y, [p[0], p[1], p[2]]))
            .collect::<Vec<_>>();

        if core.is_empty() {
            bail!("Template {} has no opaque pixel", path.display());
        }

        let values = core
            .iter()
            .flat_map(|(_, _, c)| c.map(|v| v as f32))
            .collect::<Vec<_>>();
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        let centered = values.iter().map(|v| v - mean).collect::<Vec<_>>();
        let centered_norm = centered.iter().map(|v| v * v).sum::<f32>().sqrt();

        let peak = core
            .iter()
            .map(|(_, _, c)| *c)
            .max_by_key(|c| c.iter().map(|v| *v as u32).sum::<u32>())
            .unwrap_or_default();

        let dark = core
            .iter()
            .enumerate()
            .filter(|(i, _)| centered[i * 3..i * 3 + 3].iter().sum::<f32>() < 0.)
            .map(|(_, p)| *p)
            .collect();

        Ok(Self {
            image,
            core,
            dark,
            peak,
            centered,
            centered_norm,
        })
    }

    pub fn width(&self) -> u32 {
        self.image.width()
    }

    pub fn height(&self) -> u32 {
        self.image.height()
    }

    /// Smallest color difference (sum of RGB abs diff) between the template brightest pixel and
    /// image pixels at (x, y) (top-left). Template core color is very specific, so this rejects
    /// image blobs having the template shape but not its color.
    pub fn peak_diff(&self, img: &RgbaImage, x: u32, y: u32) -> u32 {
        self.core
            .iter()
            .map(|(cx, cy, _)| {
                let p = img.get_pixel(x + cx, y + cy);
                (0..3)
                    .map(|c| (p[c] as i32 - self.peak[c] as i32).unsigned_abs())
                    .sum::<u32>()
            })
            .min()
            .unwrap_or(u32::MAX)
    }

    /// How much the template dark pixels (darker than template mean) are brighter in the image
    /// at (x, y) (top-left): mean of positive RGB differences sum. A drawn sprite can be
    /// darkened (shadow) but its dark parts are not expected to be brighter.
    pub fn brighter(&self, img: &RgbaImage, x: u32, y: u32) -> f32 {
        let mut sum = 0;
        for (cx, cy, c) in &self.dark {
            let p = img.get_pixel(x + cx, y + cy);
            sum += (0..3)
                .map(|i| (p[i] as i32 - c[i] as i32).max(0) as u32)
                .sum::<u32>();
        }
        sum as f32 / self.dark.len().max(1) as f32
    }

    /// Normalized cross-correlation (-1..=1) between template core and the image at (x, y)
    /// (top-left), on the three RGB channels. Insensitive to brightness and contrast changes
    /// (ex: trunk drawn under a shadow). Also returns the gain: contrast of the image relative to
    /// template contrast (linear regression slope, 1.0 = same contrast).
    pub fn ncc(&self, img: &RgbaImage, x: u32, y: u32) -> (f32, f32) {
        let n = (self.core.len() * 3) as f32;
        let mut sum_v = 0.;
        let mut sum_vv = 0.;
        let mut sum_vt = 0.;
        for (i, (cx, cy, _)) in self.core.iter().enumerate() {
            let p = img.get_pixel(x + cx, y + cy);
            for c in 0..3 {
                let v = p[c] as f32;
                sum_v += v;
                sum_vv += v * v;
                sum_vt += v * self.centered[i * 3 + c];
            }
        }
        let var = sum_vv - sum_v * sum_v / n;
        let gain = sum_vt / (self.centered_norm * self.centered_norm);
        if var <= f32::EPSILON {
            return (0., gain);
        }
        (sum_vt / (var.sqrt() * self.centered_norm), gain)
    }

    /// Alpha blend the template on the image with its top-left at (x, y).
    pub fn draw(&self, img: &mut RgbaImage, x: i64, y: i64) {
        for (tx, ty, p) in self.image.enumerate_pixels() {
            let (ix, iy) = (x + tx as i64, y + ty as i64);
            if ix < 0 || iy < 0 || ix >= img.width() as i64 || iy >= img.height() as i64 {
                continue;
            }
            let a = p[3] as u32;
            let d = img.get_pixel_mut(ix as u32, iy as u32);
            for c in 0..3 {
                d[c] = ((p[c] as u32 * a + d[c] as u32 * (255 - a)) / 255) as u8;
            }
            d[3] = d[3].max(p[3]);
        }
    }
}
