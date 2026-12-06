//! oc_mapmaker: generate OpenCombat maps from OpenStreetMap data.
//!
//! See `mapmaking/GUIDELINES.md` for the approach (inspired by Close Combat map making).

pub mod data;
pub mod export;
pub mod generate;
pub mod pack;
pub mod params;
pub mod progress;
pub mod raster;
pub mod terrain;
pub mod xcf;

use anyhow::Result;

use crate::{pack::Pack, params::Params, progress::Progress};

/// Full pipeline: extraction (cached), generation, export.
pub fn run(params: &Params, force_extract: bool, progress: &Progress) -> Result<()> {
    data::extract(params, force_extract, progress)?;
    progress.step(format!("Load climate {}", params.climate), 0.0)?;
    let pack = Pack::load(&params.resources, &params.climate)?;
    let generated = generate::generate(params, &pack, progress)?;
    export::export(params, &pack, &generated, progress)?;
    Ok(())
}
