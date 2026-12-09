//! Fill rectangular holes with surrounding texture: for each hole, the nearby patch whose
//! surrounding ring best matches the hole's ring is copied into the hole (texture synthesis,
//! keeps the noisy look of maps better than blur/diffusion).

use image::RgbaImage;

#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

pub struct Inpainter {
    /// Width of the context ring compared around holes
    pub ring: i64,
    /// Search radius (pixels) around the hole for source patches
    pub radius: i64,
}

impl Inpainter {
    /// Fill all holes. Holes are filled one by one; a filled hole becomes valid context.
    pub fn fill(&self, img: &mut RgbaImage, holes: &[Rect]) {
        let (w, h) = (img.width() as i64, img.height() as i64);
        // One byte per pixel: ~15Mo for a 3500x4200 map
        let mut mask = vec![false; (w * h) as usize];
        for r in holes {
            for_each_in(r, w, h, |x, y| mask[(y * w + x) as usize] = true);
        }

        for hole in holes {
            match self.best_source(img, &mask, hole) {
                Some((dx, dy)) => {
                    for yy in 0..hole.h {
                        for xx in 0..hole.w {
                            let (x, y) = (hole.x + xx, hole.y + yy);
                            if inside(x, y, w, h) {
                                let p = *img.get_pixel((x + dx) as u32, (y + dy) as u32);
                                img.put_pixel(x as u32, y as u32, p);
                            }
                        }
                    }
                }
                None => diffuse(img, &mask, hole),
            }
            for_each_in(hole, w, h, |x, y| mask[(y * w + x) as usize] = false);
        }
    }

    fn best_source(&self, img: &RgbaImage, mask: &[bool], hole: &Rect) -> Option<(i64, i64)> {
        let (w, h) = (img.width() as i64, img.height() as i64);
        let masked = |x: i64, y: i64| mask[(y * w + x) as usize];
        let ring = self.ring;

        // Destination ring pixels (known pixels only)
        let mut dest_ring = vec![];
        for y in (hole.y - ring)..(hole.y + hole.h + ring) {
            for x in (hole.x - ring)..(hole.x + hole.w + ring) {
                let in_hole =
                    x >= hole.x && x < hole.x + hole.w && y >= hole.y && y < hole.y + hole.h;
                if !in_hole && inside(x, y, w, h) && !masked(x, y) {
                    dest_ring.push((x, y));
                }
            }
        }

        let mut best: Option<(u64, (i64, i64))> = None;
        for dy in -self.radius..=self.radius {
            for dx in -self.radius..=self.radius {
                // Source block (hole + ring) must not overlap the hole itself
                if dx.abs() < hole.w + ring && dy.abs() < hole.h + ring {
                    continue;
                }
                // Source block must be inside the image and free of any hole
                let (sx0, sy0) = (hole.x - ring + dx, hole.y - ring + dy);
                let (sx1, sy1) = (hole.x + hole.w + ring + dx, hole.y + hole.h + ring + dy);
                if sx0 < 0 || sy0 < 0 || sx1 > w || sy1 > h {
                    continue;
                }
                let free = (sy0..sy1).all(|y| (sx0..sx1).all(|x| !masked(x, y)));
                if !free {
                    continue;
                }

                let limit = best.map(|b| b.0).unwrap_or(u64::MAX);
                let mut sum = 0u64;
                for (x, y) in &dest_ring {
                    let a = img.get_pixel(*x as u32, *y as u32);
                    let b = img.get_pixel((x + dx) as u32, (y + dy) as u32);
                    for c in 0..3 {
                        let d = a[c] as i64 - b[c] as i64;
                        sum += (d * d) as u64;
                    }
                    if sum >= limit {
                        break;
                    }
                }
                if sum < limit {
                    best = Some((sum, (dx, dy)));
                }
            }
        }

        best.map(|b| b.1)
    }
}

fn inside(x: i64, y: i64, w: i64, h: i64) -> bool {
    x >= 0 && y >= 0 && x < w && y < h
}

fn for_each_in(r: &Rect, w: i64, h: i64, mut f: impl FnMut(i64, i64)) {
    for y in r.y.max(0)..(r.y + r.h).min(h) {
        for x in r.x.max(0)..(r.x + r.w).min(w) {
            f(x, y)
        }
    }
}

/// Fallback: fill hole from its borders inward by averaging known neighbours.
fn diffuse(img: &mut RgbaImage, mask: &[bool], hole: &Rect) {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let known = |x: i64, y: i64, filled: &[bool]| {
        let in_hole = x >= hole.x && x < hole.x + hole.w && y >= hole.y && y < hole.y + hole.h;
        if in_hole {
            filled[((y - hole.y) * hole.w + (x - hole.x)) as usize]
        } else {
            inside(x, y, w, h) && !mask[(y * w + x) as usize]
        }
    };
    let mut filled = vec![false; (hole.w * hole.h) as usize];
    loop {
        let mut progress = false;
        let mut todo = vec![];
        for yy in 0..hole.h {
            for xx in 0..hole.w {
                let (x, y) = (hole.x + xx, hole.y + yy);
                if filled[(yy * hole.w + xx) as usize] || !inside(x, y, w, h) {
                    continue;
                }
                let mut acc = [0u32; 4];
                let mut n = 0;
                for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                    if known(nx, ny, &filled) {
                        let p = img.get_pixel(nx as u32, ny as u32);
                        (0..4).for_each(|c| acc[c] += p[c] as u32);
                        n += 1;
                    }
                }
                if n > 0 {
                    todo.push((xx, yy, acc.map(|v| (v / n) as u8)));
                }
            }
        }
        for (xx, yy, p) in todo {
            img.put_pixel((hole.x + xx) as u32, (hole.y + yy) as u32, image::Rgba(p));
            filled[(yy * hole.w + xx) as usize] = true;
            progress = true;
        }
        if !progress {
            break;
        }
    }
}
