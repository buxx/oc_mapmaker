//! Binary masks and label grids operations (1 cell = 1 tile = 1 meter).

use std::collections::VecDeque;

#[derive(Clone)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub data: Vec<bool>,
}

impl Mask {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            data: vec![false; w * h],
        }
    }

    pub fn from_fn(w: usize, h: usize, f: impl Fn(usize) -> bool) -> Self {
        Self {
            w,
            h,
            data: (0..w * h).map(f).collect(),
        }
    }

    pub fn get(&self, x: i64, y: i64) -> bool {
        x >= 0
            && y >= 0
            && (x as usize) < self.w
            && (y as usize) < self.h
            && self.data[y as usize * self.w + x as usize]
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.data.iter().filter(|v| **v).count()
    }

    pub fn and_not(&self, other: &Mask) -> Mask {
        Mask::from_fn(self.w, self.h, |i| self.data[i] && !other.data[i])
    }

    pub fn not(&self) -> Mask {
        Mask::from_fn(self.w, self.h, |i| !self.data[i])
    }

    pub fn or(&self, other: &Mask) -> Mask {
        Mask::from_fn(self.w, self.h, |i| self.data[i] || other.data[i])
    }

    /// Euclidean distance of each cell to the nearest cell where `self` is `!value`
    /// (image borders are not considered as such cells).
    fn distance_to(&self, value: bool) -> Vec<f32> {
        let (w, h) = (self.w, self.h);
        const INF: f64 = 1e12;
        let mut d: Vec<f64> = self
            .data
            .iter()
            .map(|v| if *v == value { INF } else { 0.0 })
            .collect();
        let mut buf = vec![0.0; w.max(h)];
        let mut out = vec![0.0; w.max(h)];
        for x in 0..w {
            for y in 0..h {
                buf[y] = d[y * w + x];
            }
            edt_1d(&buf[..h], &mut out[..h]);
            for y in 0..h {
                d[y * w + x] = out[y];
            }
        }
        for y in 0..h {
            buf[..w].copy_from_slice(&d[y * w..(y + 1) * w]);
            edt_1d(&buf[..w], &mut out[..w]);
            d[y * w..(y + 1) * w].copy_from_slice(&out[..w]);
        }
        d.into_iter().map(|v| v.sqrt() as f32).collect()
    }

    /// Distance of set cells to the nearest unset cell (0 for unset cells).
    pub fn distance_inside(&self) -> Vec<f32> {
        self.distance_to(true)
    }

    pub fn erode(&self, r: f32) -> Mask {
        let d = self.distance_inside();
        Mask::from_fn(self.w, self.h, |i| d[i] > r)
    }

    pub fn dilate(&self, r: f32) -> Mask {
        let d = self.distance_to(false);
        Mask::from_fn(self.w, self.h, |i| d[i] <= r)
    }

    pub fn open(&self, r: f32) -> Mask {
        self.erode(r).dilate(r)
    }

    pub fn close(&self, r: f32) -> Mask {
        self.dilate(r).erode(r)
    }

    /// Connected components (`diagonal`: 8-connectivity) as lists of cell indexes.
    pub fn components(&self, diagonal: bool) -> Vec<Vec<usize>> {
        let mut seen = vec![false; self.data.len()];
        let mut result = vec![];
        for start in 0..self.data.len() {
            if !self.data[start] || seen[start] {
                continue;
            }
            seen[start] = true;
            let mut cells = vec![start];
            let mut k = 0;
            while k < cells.len() {
                let i = cells[k];
                k += 1;
                for j in neighbours(i, self.w, self.h, diagonal) {
                    if self.data[j] && !seen[j] {
                        seen[j] = true;
                        cells.push(j);
                    }
                }
            }
            result.push(cells);
        }
        result
    }

    /// Remove components smaller than `min` cells.
    pub fn remove_small(&self, min: usize, diagonal: bool) -> Mask {
        let mut out = Mask::new(self.w, self.h);
        for c in self.components(diagonal) {
            if c.len() >= min {
                for i in c {
                    out.data[i] = true;
                }
            }
        }
        out
    }

    /// Zhang-Suen thinning.
    pub fn thin(&self) -> Mask {
        let (w, h) = (self.w as i64, self.h as i64);
        let mut m = self.clone();
        loop {
            let mut changed = false;
            for step in 0..2 {
                let mut remove = vec![];
                for y in 0..h {
                    for x in 0..w {
                        if !m.get(x, y) {
                            continue;
                        }
                        // P2..P9 clockwise from north
                        let p = [
                            m.get(x, y - 1),
                            m.get(x + 1, y - 1),
                            m.get(x + 1, y),
                            m.get(x + 1, y + 1),
                            m.get(x, y + 1),
                            m.get(x - 1, y + 1),
                            m.get(x - 1, y),
                            m.get(x - 1, y - 1),
                        ];
                        let b = p.iter().filter(|v| **v).count();
                        if !(2..=6).contains(&b) {
                            continue;
                        }
                        let a = (0..8).filter(|&k| !p[k] && p[(k + 1) % 8]).count();
                        if a != 1 {
                            continue;
                        }
                        let ok = if step == 0 {
                            !(p[0] && p[2] && p[4]) && !(p[2] && p[4] && p[6])
                        } else {
                            !(p[0] && p[2] && p[6]) && !(p[0] && p[4] && p[6])
                        };
                        if ok {
                            remove.push((y * w + x) as usize);
                        }
                    }
                }
                changed |= !remove.is_empty();
                for i in remove {
                    m.data[i] = false;
                }
            }
            if !changed {
                break;
            }
        }
        m
    }
}

/// 1D squared euclidean distance transform (Felzenszwalb & Huttenlocher).
#[allow(clippy::needless_range_loop)]
fn edt_1d(f: &[f64], d: &mut [f64]) {
    let n = f.len();
    let mut v = vec![0usize; n];
    let mut z = vec![0f64; n + 1];
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        loop {
            let p = v[k];
            let s =
                ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2.0 * (q as f64 - p as f64));
            if s <= z[k] && k > 0 {
                k -= 1;
                continue;
            }
            if s <= z[k] {
                // k == 0
                v[0] = q;
                z[0] = f64::NEG_INFINITY;
                z[1] = f64::INFINITY;
                break;
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f64::INFINITY;
            break;
        }
    }
    k = 0;
    for q in 0..n {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let p = v[k];
        d[q] = (q as f64 - p as f64).powi(2) + f[p];
    }
}

pub fn neighbours(i: usize, w: usize, h: usize, diagonal: bool) -> impl Iterator<Item = usize> {
    let (x, y) = ((i % w) as i64, (i / w) as i64);
    const D4: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    const D8: [(i64, i64); 8] = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
    ];
    let dirs: &'static [(i64, i64)] = if diagonal { &D8 } else { &D4 };
    dirs.iter().filter_map(move |(dx, dy)| {
        let (nx, ny) = (x + dx, y + dy);
        (nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h)
            .then_some(ny as usize * w + nx as usize)
    })
}

pub const NONE: u8 = u8::MAX;

/// Assign `NONE` cells of a label grid the majority label of their (already assigned)
/// neighbours, growing from assigned areas.
pub fn fill_none(labels: &mut [u8], w: usize, h: usize) {
    let mut queue: VecDeque<usize> = (0..labels.len())
        .filter(|&i| labels[i] == NONE && neighbours(i, w, h, true).any(|j| labels[j] != NONE))
        .collect();
    let mut queued = vec![false; labels.len()];
    for &i in &queue {
        queued[i] = true;
    }
    while let Some(i) = queue.pop_front() {
        let mut counts = [0u8; 256];
        for j in neighbours(i, w, h, true) {
            if labels[j] != NONE {
                counts[labels[j] as usize] += 1;
            }
        }
        let best = (0..255).max_by_key(|&l| counts[l]).unwrap_or(0);
        if counts[best] == 0 {
            continue;
        }
        labels[i] = best as u8;
        for j in neighbours(i, w, h, true) {
            if labels[j] == NONE && !queued[j] {
                queued[j] = true;
                queue.push_back(j);
            }
        }
    }
}

/// Replace components (4-connected) of a label grid smaller than `min` cells by the
/// surrounding labels.
pub fn remove_small_labels(labels: &mut [u8], w: usize, h: usize, min: usize) {
    for _ in 0..3 {
        let mut changed = false;
        let mut seen = vec![false; labels.len()];
        for start in 0..labels.len() {
            if seen[start] || labels[start] == NONE {
                continue;
            }
            let label = labels[start];
            seen[start] = true;
            let mut cells = vec![start];
            let mut k = 0;
            while k < cells.len() {
                let i = cells[k];
                k += 1;
                for j in neighbours(i, w, h, false) {
                    if labels[j] == label && !seen[j] {
                        seen[j] = true;
                        cells.push(j);
                    }
                }
            }
            if cells.len() < min {
                changed = true;
                for i in cells {
                    labels[i] = NONE;
                }
            }
        }
        fill_none(labels, w, h);
        if !changed {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance() {
        let m = Mask::from_fn(7, 1, |i| (1..6).contains(&i));
        let d = m.distance_inside();
        assert_eq!(d, vec![0., 1., 2., 3., 2., 1., 0.]);
    }

    #[test]
    fn thin_bar() {
        let m = Mask::from_fn(20, 5, |i| {
            (1..4).contains(&(i / 20)) && (2..18).contains(&(i % 20))
        });
        let t = m.thin();
        assert!(t.count() >= 10);
        assert!((0..20).all(|x| !t.data[x] && !t.data[80 + x]));
    }
}
