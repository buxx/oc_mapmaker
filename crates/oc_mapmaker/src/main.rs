//! oc_mapmaker: GUI (default) or headless generation (`--headless --config mapmaker.toml`).

use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
use oc_mapmaker::{params::Params, progress::Progress};

mod gui;

#[derive(Parser, Debug)]
#[command(about = "Generate OpenCombat maps from OpenStreetMap data")]
struct Args {
    /// Parameters file (mapmaker.toml) to load
    #[arg(long, short)]
    config: Option<PathBuf>,
    /// Generate without GUI (requires --config)
    #[arg(long)]
    headless: bool,
    /// Re-download OSM data even if already extracted
    #[arg(long)]
    force_extract: bool,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let args = Args::parse();
    let params = match &args.config {
        Some(path) => Some(Params::load(path)?),
        None => None,
    };
    if args.headless {
        let params = params.ok_or_else(|| anyhow::anyhow!("--headless requires --config"))?;
        return oc_mapmaker::run(&params, args.force_extract, &Progress::default());
    }
    gui::run(params)
}
