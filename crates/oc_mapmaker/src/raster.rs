//! Raster helpers: float masks, noise, blur, textured painting and compositing.

use image::{Rgba, RgbaImage};
use noise::{Fbm, MultiFractal, NoiseFn, Perlin};
use rayon::prelude::*;
use tiny_skia::{FillRule, Paint, Path, Pixmap, Stroke, Transform};

/// Grayscale float mask (0.0 ..= 1.0), row major.
#[derive(Clone)]
pub struct Mask {
    pub w: u32,
    pub h: u32,
    pub data: Vec<f32>,
}

impl Mask {
    pub fn new(w: u32, h: u32) -> Self {
        Self {
            w,
            h,
            data: vec![0.0; (w * h) as usize],
        }
    }

    pub fn filled(w: u32, h: u32, value: f32) -> Self {
        Self {
            w,
            h,
            data: vec![value; (w * h) as usize],
        }
    }

    #[inline]
    pub fn get(&self, x: i64, y: i64) -> f32 {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
            return 0.0;
        }
        self.data[(y as u32 * self.w + x as u32) as usize]
    }

    #[inline]
    pub fn at(&self, x: u32, y: u32) -> f32 {
        self.data[(y * self.w + x) as usize]
    }

    /// Bilinear sample at fractional pixel position.
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let x = x - 0.5;
        let y = y - 0.5;
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let (x0, y0) = (x0 as i64, y0 as i64);
        let a = self.get(x0, y0);
        let b = self.get(x0 + 1, y0);
        let c = self.get(x0, y0 + 1);
        let d = self.get(x0 + 1, y0 + 1);
        let top = a + (b - a) * fx;
        let bottom = c + (d - c) * fx;
        top + (bottom - top) * fy
    }

    pub fn is_empty(&self) -> bool {
        self.data.iter().all(|v| *v <= 0.0)
    }

    /// Fraction of a rectangle covered by the mask.
    pub fn coverage(&self, x0: u32, y0: u32, w: u32, h: u32) -> f32 {
        let mut sum = 0.0;
        for y in y0..(y0 + h).min(self.h) {
            for x in x0..(x0 + w).min(self.w) {
                sum += self.at(x, y);
            }
        }
        sum / (w * h) as f32
    }

    pub fn map(&mut self, f: impl Fn(f32) -> f32 + Sync) {
        self.data.par_iter_mut().for_each(|v| *v = f(*v));
    }

    /// `self = max(self, other)`
    pub fn union(&mut self, other: &Mask) {
        self.data
            .par_iter_mut()
            .zip(&other.data)
            .for_each(|(a, b)| *a = a.max(*b));
    }

    /// `self = self * (1 - other)`
    pub fn subtract(&mut self, other: &Mask) {
        self.data
            .par_iter_mut()
            .zip(&other.data)
            .for_each(|(a, b)| *a *= 1.0 - b);
    }

    /// `self = self * other`
    pub fn intersect(&mut self, other: &Mask) {
        self.data
            .par_iter_mut()
            .zip(&other.data)
            .for_each(|(a, b)| *a *= b);
    }

    /// Translate content by (dx, dy) pixels (integer).
    pub fn shifted(&self, dx: i64, dy: i64) -> Mask {
        let mut out = Mask::new(self.w, self.h);
        let w = self.w;
        out.data
            .par_chunks_mut(w as usize)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, v) in row.iter_mut().enumerate() {
                    *v = self.get(x as i64 - dx, y as i64 - dy);
                }
            });
        out
    }

    /// Box blur, 3 passes (close to a gaussian of sigma ~ radius).
    pub fn blur(&self, radius: f32) -> Mask {
        let r = radius.round() as i64;
        if r < 1 {
            return self.clone();
        }
        let mut out = self.clone();
        for _ in 0..3 {
            out = out.box_blur_h(r).transpose().box_blur_h(r).transpose();
        }
        out
    }

    fn box_blur_h(&self, r: i64) -> Mask {
        let w = self.w as i64;
        let mut out = Mask::new(self.w, self.h);
        let norm = 1.0 / (2 * r + 1) as f32;
        out.data
            .par_chunks_mut(self.w as usize)
            .zip(self.data.par_chunks(self.w as usize))
            .for_each(|(dst, src)| {
                let get = |i: i64| src[i.clamp(0, w - 1) as usize];
                let mut acc: f32 = (-r..=r).map(get).sum();
                for x in 0..w {
                    dst[x as usize] = acc * norm;
                    acc += get(x + r + 1) - get(x - r);
                }
            });
        out
    }

    fn transpose(&self) -> Mask {
        let mut out = Mask::new(self.h, self.w);
        let (w, h) = (self.w as usize, self.h as usize);
        out.data.par_chunks_mut(h).enumerate().for_each(|(x, col)| {
            for (y, v) in col.iter_mut().enumerate() {
                *v = self.data[y * w + x];
            }
        });
        out
    }

    /// Perturb mask borders with noise: produces irregular, "dissolved" edges.
    /// `width` is the transition width in pixels.
    pub fn roughen(&self, width: f32, noise: &NoiseField, salt: f32) -> Mask {
        if width < 0.5 {
            return self.clone();
        }
        let blurred = self.blur(width / 2.0);
        let mut out = Mask::new(self.w, self.h);
        let w = self.w;
        out.data
            .par_chunks_mut(w as usize)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, v) in row.iter_mut().enumerate() {
                    let b = blurred.at(x as u32, y as u32);
                    if b <= 0.0 {
                        continue;
                    }
                    if b >= 1.0 {
                        *v = 1.0;
                        continue;
                    }
                    let n = noise.detail(x as f32 + salt, y as f32 - salt);
                    let t = b + (n - 0.5) * 0.9;
                    *v = smoothstep(0.42, 0.58, t);
                }
            });
        out
    }

    /// Emboss-like relief: positive where light comes (top-left facing borders), negative on
    /// the opposite borders. Returns values in -1..1.
    pub fn relief(&self, radius: f32) -> Mask {
        let blurred = self.blur(radius);
        let d = radius.max(1.0) as i64;
        let mut out = Mask::new(self.w, self.h);
        let w = self.w;
        out.data
            .par_chunks_mut(w as usize)
            .enumerate()
            .for_each(|(y, row)| {
                for (x, v) in row.iter_mut().enumerate() {
                    let (x, y) = (x as i64, y as i64);
                    // Gradient toward bottom right: object surface facing top-left is lit
                    *v = (blurred.get(x + d, y + d) - blurred.get(x - d, y - d)).clamp(-1.0, 1.0);
                }
            });
        out
    }

    /// Drop shadow of an object of the mask, offset by (dx, dy) and swept from the object
    /// (like a prism shadow).
    pub fn swept_shadow(&self, dx: f32, dy: f32, softness: f32) -> Mask {
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i64;
        let mut out = self.clone();
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            out.union(&self.shifted((dx * t).round() as i64, (dy * t).round() as i64));
        }
        if softness >= 1.0 {
            out.blur(softness)
        } else {
            out
        }
    }

    pub fn from_pixmap(pixmap: &Pixmap) -> Mask {
        Mask {
            w: pixmap.width(),
            h: pixmap.height(),
            data: pixmap
                .pixels()
                .iter()
                .map(|p| p.alpha() as f32 / 255.0)
                .collect(),
        }
    }
}

pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Helper to rasterize tiny-skia paths into a mask.
pub struct Canvas {
    pub pixmap: Pixmap,
    paint: Paint<'static>,
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Self {
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        paint.anti_alias = true;
        Self {
            pixmap: Pixmap::new(w, h).expect("non zero size"),
            paint,
        }
    }

    pub fn fill(&mut self, path: &Path) {
        self.pixmap.fill_path(
            path,
            &self.paint,
            FillRule::EvenOdd,
            Transform::identity(),
            None,
        );
    }

    pub fn stroke(&mut self, path: &Path, stroke: &Stroke) {
        self.pixmap
            .stroke_path(path, &self.paint, stroke, Transform::identity(), None);
    }

    pub fn mask(&self) -> Mask {
        Mask::from_pixmap(&self.pixmap)
    }
}

/// Precomputed fractal noise fields.
pub struct NoiseField {
    /// Large scale variation (0..1), sampled on a coarse grid.
    large: Mask,
    large_step: f32,
    detail: Fbm<Perlin>,
    detail_scale: f64,
}

impl NoiseField {
    /// `scale` is the size in pixels of large variations.
    pub fn new(seed: u32, w: u32, h: u32, scale: f32) -> Self {
        let large_fbm = Fbm::<Perlin>::new(seed).set_octaves(4);
        let step = 8.0;
        let gw = (w as f32 / step).ceil() as u32 + 2;
        let gh = (h as f32 / step).ceil() as u32 + 2;
        let mut large = Mask::new(gw, gh);
        large
            .data
            .par_chunks_mut(gw as usize)
            .enumerate()
            .for_each(|(gy, row)| {
                for (gx, v) in row.iter_mut().enumerate() {
                    let x = gx as f64 * step as f64 / scale as f64;
                    let y = gy as f64 * step as f64 / scale as f64;
                    *v = (large_fbm.get([x, y]) as f32 * 0.5 + 0.5).clamp(0.0, 1.0);
                }
            });
        Self {
            large,
            large_step: step,
            detail: Fbm::<Perlin>::new(seed.wrapping_add(7)).set_octaves(3),
            detail_scale: 1.0 / 9.0,
        }
    }

    /// Large scale noise (0..1).
    pub fn large(&self, x: f32, y: f32) -> f32 {
        self.large
            .sample(x / self.large_step + 0.5, y / self.large_step + 0.5)
    }

    /// Large scale noise with an offset (another "independent" field).
    pub fn large_salted(&self, x: f32, y: f32, salt: u32) -> f32 {
        let o = salt as f32 * 7919.0 % (self.large.w as f32 * self.large_step * 0.5);
        self.large((x + o) % (self.large.w as f32 * self.large_step - 16.0), y)
    }

    /// Fine noise (0..1) for edges.
    pub fn detail(&self, x: f32, y: f32) -> f32 {
        (self
            .detail
            .get([x as f64 * self.detail_scale, y as f64 * self.detail_scale]) as f32
            * 0.5
            + 0.5)
            .clamp(0.0, 1.0)
    }
}

/// Set of texture variants for one material.
#[derive(Clone)]
pub struct TextureSet {
    pub textures: Vec<RgbaImage>,
    /// Multiplicative tint (RGB, 1.0 = unchanged).
    pub tint: [f32; 3],
    /// Texture scale (2.0 = texture twice bigger).
    pub scale: f32,
}

impl TextureSet {
    /// Mean RGB color (with tint) of all textures.
    pub fn mean_rgb(&self) -> [f32; 3] {
        let mut sum = [0.0f64; 3];
        let mut n = 0.0f64;
        for t in &self.textures {
            for p in t.pixels().step_by(7) {
                let a = p.0[3] as f64 / 255.0;
                for (acc, c) in sum.iter_mut().zip(p.0) {
                    *acc += c as f64 * a;
                }
                n += a;
            }
        }
        let n = n.max(1.0);
        [
            (sum[0] / n) as f32 * self.tint[0],
            (sum[1] / n) as f32 * self.tint[1],
            (sum[2] / n) as f32 * self.tint[2],
        ]
    }

    /// Copy with tint changed so that the mean color becomes `target` (RGB 0..255).
    /// `strength` 0..1 interpolates between unchanged and full color match.
    pub fn recolored(&self, target: [f32; 3], strength: f32) -> TextureSet {
        let mean = self.mean_rgb();
        let mut out = self.clone();
        for i in 0..3 {
            let factor = (target[i] / mean[i].max(1.0)).clamp(0.3, 3.0);
            out.tint[i] = self.tint[i] * (1.0 + (factor - 1.0) * strength);
        }
        out
    }

    /// Bilinear wrapped sample of texture `index`.
    fn sample_one(&self, index: usize, u: f32, v: f32) -> [f32; 4] {
        let t = &self.textures[index];
        let (w, h) = (t.width() as i64, t.height() as i64);
        let x = u - 0.5;
        let y = v - 0.5;
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let px = |x: i64, y: i64| {
            t.get_pixel(x.rem_euclid(w) as u32, y.rem_euclid(h) as u32)
                .0
        };
        let (x0, y0) = (x0 as i64, y0 as i64);
        let (a, b, c, d) = (
            px(x0, y0),
            px(x0 + 1, y0),
            px(x0, y0 + 1),
            px(x0 + 1, y0 + 1),
        );
        let mut out = [0.0; 4];
        for i in 0..4 {
            let top = a[i] as f32 + (b[i] as f32 - a[i] as f32) * fx;
            let bottom = c[i] as f32 + (d[i] as f32 - c[i] as f32) * fx;
            out[i] = top + (bottom - top) * fy;
        }
        out
    }

    /// Sample with variant selection `variant` (0..1, typically large scale noise).
    pub fn sample(&self, u: f32, v: f32, variant: f32) -> [f32; 4] {
        let (u, v) = (u / self.scale, v / self.scale);
        let n = self.textures.len();
        let mut color = if n == 1 {
            self.sample_one(0, u, v)
        } else {
            let p = variant.clamp(0.0, 0.9999) * (n - 1) as f32;
            let i = p.floor() as usize;
            // Sharpen transition between variants
            let f = smoothstep(0.3, 0.7, p - i as f32);
            let a = self.sample_one(i, u, v);
            if f <= 0.0 {
                a
            } else {
                let b = self.sample_one((i + 1).min(n - 1), u, v);
                [
                    a[0] + (b[0] - a[0]) * f,
                    a[1] + (b[1] - a[1]) * f,
                    a[2] + (b[2] - a[2]) * f,
                    a[3] + (b[3] - a[3]) * f,
                ]
            }
        };
        for (c, t) in color.iter_mut().zip(self.tint) {
            *c = (*c * t).min(255.0);
        }
        color
    }
}

/// Texture coordinates transform: rotation + offset (pixels).
#[derive(Debug, Clone, Copy)]
pub struct TexTransform {
    pub cos: f32,
    pub sin: f32,
    pub ox: f32,
    pub oy: f32,
    pub scale: f32,
}

impl TexTransform {
    pub fn identity() -> Self {
        Self::new(0.0, 0.0, 0.0)
    }

    pub fn new(angle: f32, ox: f32, oy: f32) -> Self {
        Self {
            cos: angle.cos(),
            sin: angle.sin(),
            ox,
            oy,
            scale: 1.0,
        }
    }

    #[inline]
    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (x * self.cos + y * self.sin) / self.scale + self.ox,
            (-x * self.sin + y * self.cos) / self.scale + self.oy,
        )
    }
}

/// Alpha-over `color` (straight alpha, 0..255 floats) with extra `alpha` factor onto `dst`.
#[inline]
pub fn blend(dst: &mut [u8], color: [f32; 4], alpha: f32) {
    let sa = (color[3] / 255.0 * alpha).clamp(0.0, 1.0);
    if sa <= 0.0 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let oa = sa + da * (1.0 - sa);
    if oa <= 0.0 {
        return;
    }
    for i in 0..3 {
        let c = (color[i] * sa + dst[i] as f32 * da * (1.0 - sa)) / oa;
        dst[i] = c.round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (oa * 255.0).round() as u8;
}

/// Paint a texture through a mask on a layer. The mask top-left corner is at `origin` in the
/// layer (masks can be smaller than layers, for per feature painting).
#[allow(clippy::too_many_arguments)]
pub fn paint_texture(
    layer: &mut RgbaImage,
    mask: &Mask,
    origin: (i64, i64),
    texture: &TextureSet,
    transform: TexTransform,
    noise: &NoiseField,
    variant_salt: u32,
    variant_strength: f32,
) {
    for_mask_pixels(layer, mask, origin, |x, y, m, px| {
        let (fx, fy) = (x as f32, y as f32);
        // Sample at pixel centers (no half pixel bilinear blur of textures)
        let (u, v) = transform.apply(fx + 0.5, fy + 0.5);
        let variant =
            0.5 + (noise.large_salted(fx, fy, variant_salt) - 0.5) * 2.0 * variant_strength;
        let color = texture.sample(u, v, variant);
        blend(px, color, m);
    });
}

/// Paint a plain color through a mask on a layer.
pub fn paint_color(layer: &mut RgbaImage, mask: &Mask, origin: (i64, i64), rgba: [u8; 4]) {
    let color = [
        rgba[0] as f32,
        rgba[1] as f32,
        rgba[2] as f32,
        rgba[3] as f32,
    ];
    for_mask_pixels(layer, mask, origin, |_, _, m, px| blend(px, color, m));
}

/// Call `f(layer_x, layer_y, mask_value, pixel)` for each layer pixel covered by the mask
/// (mask value > 0), in parallel by rows.
pub fn for_mask_pixels(
    layer: &mut RgbaImage,
    mask: &Mask,
    origin: (i64, i64),
    f: impl Fn(u32, u32, f32, &mut [u8]) + Sync,
) {
    let lw = layer.width() as i64;
    let lh = layer.height() as i64;
    let (ox, oy) = origin;
    let y_start = oy.max(0);
    let y_end = (oy + mask.h as i64).min(lh);
    if y_end <= y_start {
        return;
    }
    let x_start = ox.max(0);
    let x_end = (ox + mask.w as i64).min(lw);
    if x_end <= x_start {
        return;
    }
    layer
        .par_chunks_mut(lw as usize * 4)
        .enumerate()
        .skip(y_start as usize)
        .take((y_end - y_start) as usize)
        .for_each(|(y, row)| {
            let my = (y as i64 - oy) as u32;
            for x in x_start..x_end {
                let m = mask.at((x - ox) as u32, my);
                if m > 0.0 {
                    let i = x as usize * 4;
                    f(x as u32, y as u32, m, &mut row[i..i + 4]);
                }
            }
        });
}

/// Paint a relief mask (-1..1): white where positive, black where negative.
pub fn paint_relief(layer: &mut RgbaImage, relief: &Mask, opacity: f32) {
    let w = layer.width() as usize;
    layer
        .par_chunks_mut(w * 4)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..w {
                let r = relief.data[y * w + x];
                if r.abs() < 0.004 {
                    continue;
                }
                let color = if r > 0.0 {
                    [255.0, 250.0, 235.0, 255.0]
                } else {
                    [0.0, 0.0, 0.0, 255.0]
                };
                blend(&mut row[x * 4..x * 4 + 4], color, r.abs() * opacity);
            }
        });
}

/// Composite `src` over `dst` with opacity.
pub fn composite(dst: &mut RgbaImage, src: &RgbaImage, opacity: f32) {
    let w = dst.width() as usize;
    dst.par_chunks_mut(w * 4)
        .zip(src.par_chunks(w * 4))
        .for_each(|(d, s)| {
            for x in 0..w {
                let p = &s[x * 4..x * 4 + 4];
                if p[3] == 0 {
                    continue;
                }
                blend(
                    &mut d[x * 4..x * 4 + 4],
                    [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32],
                    opacity,
                );
            }
        });
}

/// Draw a sprite (straight alpha) centered on (cx, cy), rotated by `angle` (radians, image
/// coordinates), scaled by `scale`, with an optional color override (for shadows).
#[allow(clippy::too_many_arguments)]
pub fn draw_sprite(
    dst: &mut RgbaImage,
    sprite: &RgbaImage,
    cx: f32,
    cy: f32,
    angle: f32,
    scale: f32,
    color: Option<[f32; 3]>,
    opacity: f32,
) {
    let (sw, sh) = (sprite.width() as f32, sprite.height() as f32);
    let radius = (sw.hypot(sh) / 2.0 * scale).ceil();
    let (cos, sin) = (angle.cos(), angle.sin());
    let x0 = (cx - radius).floor().max(0.0) as u32;
    let y0 = (cy - radius).floor().max(0.0) as u32;
    let x1 = ((cx + radius).ceil() as u32).min(dst.width());
    let y1 = ((cy + radius).ceil() as u32).min(dst.height());
    for y in y0..y1 {
        for x in x0..x1 {
            // Inverse transform: destination to sprite coordinates
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let u = (dx * cos + dy * sin) / scale + sw / 2.0;
            let v = (-dx * sin + dy * cos) / scale + sh / 2.0;
            if u < 0.0 || v < 0.0 || u >= sw || v >= sh {
                continue;
            }
            let p = sample_clamped(sprite, u, v);
            if p[3] <= 0.5 {
                continue;
            }
            let c = match color {
                Some(c) => [c[0], c[1], c[2], p[3]],
                None => p,
            };
            let px = dst.get_pixel_mut(x, y);
            blend(&mut px.0, c, opacity);
        }
    }
}

/// Bilinear sample with transparent outside, premultiplied interpolation.
pub fn sample_clamped(img: &RgbaImage, u: f32, v: f32) -> [f32; 4] {
    let x = u - 0.5;
    let y = v - 0.5;
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let (w, h) = (img.width() as i64, img.height() as i64);
    let px = |x: i64, y: i64| -> [f32; 4] {
        if x < 0 || y < 0 || x >= w || y >= h {
            return [0.0; 4];
        }
        let p = img.get_pixel(x as u32, y as u32).0;
        let a = p[3] as f32 / 255.0;
        [
            p[0] as f32 * a,
            p[1] as f32 * a,
            p[2] as f32 * a,
            p[3] as f32,
        ]
    };
    let (x0, y0) = (x0 as i64, y0 as i64);
    let (a, b, c, d) = (
        px(x0, y0),
        px(x0 + 1, y0),
        px(x0, y0 + 1),
        px(x0 + 1, y0 + 1),
    );
    let mut out = [0.0; 4];
    for i in 0..4 {
        let top = a[i] + (b[i] - a[i]) * fx;
        let bottom = c[i] + (d[i] - c[i]) * fx;
        out[i] = top + (bottom - top) * fy;
    }
    if out[3] > 0.0 {
        let a = out[3] / 255.0;
        for c in out.iter_mut().take(3) {
            *c /= a;
        }
    }
    out
}

/// Transparent layer.
pub fn empty_layer(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_preserves_mass() {
        let mut mask = Mask::new(50, 50);
        mask.data[25 * 50 + 25] = 1.0;
        let blurred = mask.blur(3.0);
        let sum: f32 = blurred.data.iter().sum();
        assert!((sum - 1.0).abs() < 1e-3, "{sum}");
    }

    #[test]
    fn blend_over_opaque() {
        let mut dst = [0u8, 0, 0, 255];
        blend(&mut dst, [255.0, 255.0, 255.0, 255.0], 0.5);
        assert_eq!(dst[3], 255);
        assert!((dst[0] as i32 - 128).abs() <= 1);
    }

    #[test]
    fn shifted_mask() {
        let mut mask = Mask::new(10, 10);
        mask.data[0] = 1.0;
        let s = mask.shifted(2, 3);
        assert_eq!(s.at(2, 3), 1.0);
        assert_eq!(s.at(0, 0), 0.0);
    }
}
