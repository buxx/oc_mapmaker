//! Map generation pipeline: OSM data + climate pack -> art layers + terrain/height/decor grids.

mod buildings;
mod relief;
mod roads;
mod surface;
pub mod trees;

use anyhow::Result;
use image::RgbaImage;

use crate::{
    data::{MapData, bounds, rings_path},
    pack::Pack,
    params::{PIXELS_PER_METER, Params},
    progress::Progress,
    raster::{Canvas, Mask, NoiseField, empty_layer},
    terrain::{Nature, Terrain},
};

pub use buildings::Building;
pub use trees::Tree;

/// Art layer (one GIMP layer).
pub struct Layer {
    pub name: &'static str,
    pub image: RgbaImage,
    /// Visible in GIMP file and composited in background.png.
    pub in_background: bool,
    pub opacity: f32,
}

/// Everything produced by the generation.
pub struct Generated {
    pub w: u32,
    pub h: u32,
    /// Layers, bottom to top.
    pub layers: Vec<Layer>,
    pub interiors: RgbaImage,
    pub terrain: Terrain,
    /// Height (z) per tile, 0..=99.
    pub heights: Vec<u8>,
    pub meters_per_z: f32,
    pub trees: Vec<Tree>,
    pub buildings: Vec<Building>,
    /// Flags: (name, x, y, w, h) in pixels.
    pub flags: Vec<(String, f32, f32, f32, f32)>,
}

/// Shared generation context.
pub(crate) struct Ctx<'a> {
    pub params: &'a Params,
    pub pack: &'a Pack,
    pub data: &'a MapData,
    pub progress: &'a Progress,
    pub noise: NoiseField,
    pub w: u32,
    pub h: u32,
    pub terrain: Terrain,
    /// Where trees can't be planted (roads, buildings, water, ...).
    pub occupied: Mask,
}

impl Ctx<'_> {
    /// Meters to pixels.
    pub fn m(&self, meters: f32) -> f32 {
        meters * PIXELS_PER_METER as f32
    }

    /// Rasterize polygon rings into a local mask (with `pad` pixels around).
    /// Returns None if outside of the map.
    pub fn area_mask(&self, rings: &[Vec<(f32, f32)>], pad: f32) -> Option<(Mask, (i64, i64))> {
        if rings.is_empty() {
            return None;
        }
        let (x0, y0, x1, y1) = bounds(rings);
        let x0 = (x0 - pad).floor().max(0.0);
        let y0 = (y0 - pad).floor().max(0.0);
        let x1 = (x1 + pad).ceil().min(self.w as f32);
        let y1 = (y1 + pad).ceil().min(self.h as f32);
        if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
            return None;
        }
        let mut canvas = Canvas::new((x1 - x0) as u32, (y1 - y0) as u32);
        canvas.fill(&rings_path(rings, (x0, y0))?);
        let mask = canvas.mask();
        if mask.is_empty() {
            return None;
        }
        Some((mask, (x0 as i64, y0 as i64)))
    }

    pub fn full_canvas(&self) -> Canvas {
        Canvas::new(self.w, self.h)
    }

    /// Mark (local) mask as occupied.
    pub fn occupy(&mut self, mask: &Mask, origin: (i64, i64)) {
        for y in 0..mask.h {
            let gy = y as i64 + origin.1;
            if gy < 0 || gy >= self.h as i64 {
                continue;
            }
            for x in 0..mask.w {
                let gx = x as i64 + origin.0;
                if gx < 0 || gx >= self.w as i64 {
                    continue;
                }
                let v = mask.at(x, y);
                let i = (gy as u32 * self.w + gx as u32) as usize;
                if v > self.occupied.data[i] {
                    self.occupied.data[i] = v;
                }
            }
        }
    }
}

pub fn generate(params: &Params, pack: &Pack, progress: &Progress) -> Result<Generated> {
    let data = MapData::load(params)?;
    let (w, h) = (data.w, data.h);
    let (tw, th) = params.area.tiles();
    progress.log(format!(
        "Generate {w}x{h} px map ({tw}x{th} tiles), climate {}",
        pack.def.name
    ));
    let noise = NoiseField::new(
        params.seed as u32,
        w,
        h,
        params.ground.variation_scale_m * PIXELS_PER_METER as f32,
    );
    let default_nature = if pack.id.contains("desert") {
        Nature::Sand
    } else {
        Nature::ShortGrass
    };
    let mut ctx = Ctx {
        params,
        pack,
        data: &data,
        progress,
        noise,
        w,
        h,
        terrain: Terrain::new(tw, th, default_nature),
        occupied: Mask::new(w, h),
    };

    let steps = 10.0;
    progress.step("Ground", 0.0 / steps)?;
    let ground = surface::ground(&ctx);
    progress.step("Land use", 1.0 / steps)?;
    let landuse = surface::landuse(&mut ctx);
    progress.step("Forests", 2.0 / steps)?;
    let (forest, forest_mask) = surface::forests(&mut ctx);
    progress.step("Water", 3.0 / steps)?;
    let water = surface::water(&mut ctx);
    progress.step("Roads", 4.0 / steps)?;
    let roads = roads::roads(&mut ctx);
    progress.step("Relief", 5.0 / steps)?;
    let (hillshade, heights, meters_per_z) = relief::relief(&ctx);
    progress.step("Hedges and walls", 6.0 / steps)?;
    let barriers = surface::barriers(&mut ctx);
    progress.step("Buildings", 7.0 / steps)?;
    let buildings = buildings::buildings(&mut ctx);
    progress.step("Trees", 8.0 / steps)?;
    let trees = trees::trees(&mut ctx, &forest_mask, &barriers.hedge_lines);
    progress.step("Flags and zones", 9.0 / steps)?;
    let flags = buildings::flags(&ctx, &buildings.buildings);

    let mut layers = vec![
        Layer {
            name: "ground",
            image: ground,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "landuse",
            image: landuse,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "forest floor",
            image: forest,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "water",
            image: water,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "road edges",
            image: roads.verges,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "roads",
            image: roads.roads,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "road shading",
            image: roads.shading,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "hillshade",
            image: hillshade,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "hedge & wall shadows",
            image: barriers.shadows,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "hedges & walls",
            image: barriers.image,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "building shadows",
            image: buildings.shadows,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "roofs",
            image: buildings.roofs,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "tree shadows",
            image: trees.shadows,
            in_background: true,
            opacity: 1.0,
        },
        Layer {
            name: "trees (decor preview)",
            image: trees.preview,
            in_background: false,
            opacity: 1.0,
        },
    ];
    // Empty layers are kept: map makers can paint into them in GIMP
    layers.retain(|l| l.image.width() == w);
    progress.step("Done", 1.0)?;

    Ok(Generated {
        w,
        h,
        layers,
        interiors: buildings.interiors,
        terrain: ctx.terrain,
        heights,
        meters_per_z,
        trees: trees.trees,
        buildings: buildings.buildings,
        flags,
    })
}

impl Generated {
    /// Flatten layers which are part of the background.
    pub fn background(&self) -> RgbaImage {
        let mut out = empty_layer(self.w, self.h);
        for layer in self.layers.iter().filter(|l| l.in_background) {
            crate::raster::composite(&mut out, &layer.image, layer.opacity);
        }
        out
    }

    /// Background with trees (preview / minimap).
    pub fn preview(&self, background: &RgbaImage) -> RgbaImage {
        let mut out = background.clone();
        for layer in self.layers.iter().filter(|l| !l.in_background) {
            crate::raster::composite(&mut out, &layer.image, layer.opacity);
        }
        out
    }
}
