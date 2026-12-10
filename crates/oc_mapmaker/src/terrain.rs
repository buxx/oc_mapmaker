//! Terrain natures grid (one nature per 1m tile), matching `resources/tmx/terrain.tsx`.

use crate::{params::TILE_SIZE, raster::Mask};

/// OpenCombat natures (see `mods/std1/natures.ron`) with their terrain tileset tile id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Nature {
    ShortGrass,
    MiddleGrass,
    HighGrass,
    Dirt,
    Mud,
    Concrete,
    BrickWall,
    Sand,
    Gravel,
    ConcreteWall,
    Trunk,
    Water,
    DeepWater,
    Underbrush,
    LightUnderbrush,
    Hedge,
    MiddleRock,
    Barbed,
    Trench,
    MiddleStoneWall,
}

impl Nature {
    /// Tile id in terrain tileset.
    pub fn tile_id(&self) -> u32 {
        match self {
            Nature::ShortGrass => 0,
            Nature::MiddleGrass => 1,
            Nature::HighGrass => 2,
            Nature::Dirt => 3,
            Nature::Mud => 4,
            Nature::Concrete => 5,
            Nature::BrickWall => 6,
            Nature::Sand => 7,
            Nature::Gravel => 8,
            Nature::ConcreteWall => 9,
            Nature::Trunk => 100,
            Nature::Water => 101,
            Nature::DeepWater => 102,
            Nature::Underbrush => 103,
            Nature::LightUnderbrush => 104,
            Nature::Hedge => 201,
            Nature::MiddleRock => 202,
            Nature::Barbed => 303,
            Nature::Trench => 304,
            Nature::MiddleStoneWall => 305,
        }
    }

    /// Preview color (for terrain preview image).
    pub fn color(&self) -> [u8; 3] {
        match self {
            Nature::ShortGrass => [150, 190, 100],
            Nature::MiddleGrass => [120, 170, 80],
            Nature::HighGrass => [200, 190, 90],
            Nature::Dirt => [150, 120, 80],
            Nature::Mud => [100, 80, 60],
            Nature::Concrete => [170, 170, 170],
            Nature::BrickWall => [160, 60, 40],
            Nature::Sand => [230, 210, 150],
            Nature::Gravel => [190, 180, 160],
            Nature::ConcreteWall => [120, 120, 130],
            Nature::Trunk => [80, 50, 20],
            Nature::Water => [90, 140, 200],
            Nature::DeepWater => [40, 80, 160],
            Nature::Underbrush => [40, 100, 40],
            Nature::LightUnderbrush => [70, 130, 60],
            Nature::Hedge => [30, 80, 30],
            Nature::MiddleRock => [120, 120, 120],
            Nature::Barbed => [230, 230, 40],
            Nature::Trench => [240, 130, 20],
            Nature::MiddleStoneWall => [100, 100, 110],
        }
    }
}

pub struct Terrain {
    pub w: u32,
    pub h: u32,
    pub natures: Vec<Nature>,
}

impl Terrain {
    pub fn new(w: u32, h: u32, default: Nature) -> Self {
        Self {
            w,
            h,
            natures: vec![default; (w * h) as usize],
        }
    }

    pub fn set(&mut self, x: i64, y: i64, nature: Nature) {
        if x >= 0 && y >= 0 && x < self.w as i64 && y < self.h as i64 {
            self.natures[(y as u32 * self.w + x as u32) as usize] = nature;
        }
    }

    pub fn get(&self, x: u32, y: u32) -> Nature {
        self.natures[(y * self.w + x) as usize]
    }

    /// Set nature on tiles where a (pixel) mask, placed at `origin`, covers more than
    /// `threshold` of the tile.
    pub fn apply_mask(&mut self, mask: &Mask, origin: (i64, i64), threshold: f32, nature: Nature) {
        self.apply_mask_with(mask, origin, threshold, |_| Some(nature));
    }

    /// Like `apply_mask` but nature decided from current nature (None = unchanged).
    pub fn apply_mask_with(
        &mut self,
        mask: &Mask,
        origin: (i64, i64),
        threshold: f32,
        f: impl Fn(Nature) -> Option<Nature>,
    ) {
        let t = TILE_SIZE as i64;
        let tx0 = (origin.0.div_euclid(t)).max(0);
        let ty0 = (origin.1.div_euclid(t)).max(0);
        let tx1 = ((origin.0 + mask.w as i64 + t - 1) / t).min(self.w as i64);
        let ty1 = ((origin.1 + mask.h as i64 + t - 1) / t).min(self.h as i64);
        for ty in ty0..ty1 {
            for tx in tx0..tx1 {
                let mut sum = 0.0;
                for py in 0..t {
                    for px in 0..t {
                        sum += mask.get(tx * t + px - origin.0, ty * t + py - origin.1);
                    }
                }
                if sum / (t * t) as f32 > threshold {
                    let i = (ty as u32 * self.w + tx as u32) as usize;
                    if let Some(n) = f(self.natures[i]) {
                        self.natures[i] = n;
                    }
                }
            }
        }
    }

    pub fn preview(&self) -> image::RgbImage {
        image::RgbImage::from_fn(self.w, self.h, |x, y| image::Rgb(self.get(x, y).color()))
    }
}
