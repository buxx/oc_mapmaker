//! Map editing utilities.
//!
//! Examples:
//!
//! ```text
//! # Check detection first: list occurrences and write a review image (worst scores first)
//! cargo run --release -p oc_map_utils -- detect maps/dieppe maps/dieppe/trunk.png --sheet sheet.png
//! # Detect trunks drawn on background.png, erase them and place decor tiles in world.tmx
//! cargo run --release -p oc_map_utils -- remove-trunks maps/dieppe maps/dieppe/trunk.png 2007,2008,2009
//! # Draw trunks on background.png at decor tiles positions of world.tmx
//! cargo run --release -p oc_map_utils -- draw-trunks maps/dieppe maps/dieppe/trunk.png 2007,2008,2009
//! # Same, and also place terrain tile 42 at trunks positions in world.tmx terrain layer
//! cargo run --release -p oc_map_utils -- draw-trunks maps/dieppe maps/dieppe/trunk.png 2007,2008,2009 --trunk-tile-id 42
//! # Vectorize a hand-made map into an OSM-like extraction directory (osm_extractor format)
//! cargo run --release -p oc_map_utils -- vectorize maps/dieppe mapmaking/sources/dieppe --lat 49.9 --lon 1.07
//! ```

mod detect;
mod inpaint;
mod template;
mod tmx;
mod vectorize;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use image::{
    RgbaImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};

use crate::{
    inpaint::{Inpainter, Rect},
    template::Template,
    tmx::Tmx,
};

#[derive(Parser)]
#[command(about = "OpenCombat map utilities")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List template (ex: trunk) occurrences found in the map background image
    Detect {
        #[command(flatten)]
        map: MapArgs,
        #[command(flatten)]
        detect: DetectArgs,
        /// Write a contact sheet image of occurrences (sorted by score, worst first) to review
        /// detection parameters
        #[arg(long)]
        sheet: Option<PathBuf>,
    },
    /// Find template occurrences in background image, erase them (filled with surrounding
    /// texture) and place random decor tiles at their positions in the TMX
    RemoveTrunks {
        #[command(flatten)]
        map: MapArgs,
        #[command(flatten)]
        detect: DetectArgs,
        /// Decor tile gids (as written in the TMX layer), comma separated. One is picked
        /// randomly for each trunk
        #[arg(value_delimiter = ',', required = true)]
        tiles: Vec<u32>,
        /// Pixels around the template also erased (template borders are blended)
        #[arg(long, default_value_t = 1)]
        margin: i64,
        /// Search radius (pixels) of texture used to fill erased areas
        #[arg(long, default_value_t = 24)]
        radius: i64,
        /// Random seed for tile choice
        #[arg(long)]
        seed: Option<u64>,
        /// Write the image here instead of overwriting the background image
        #[arg(long)]
        output: Option<PathBuf>,
        /// Only print what would be done
        #[arg(long)]
        dry_run: bool,
    },
    /// Draw the template image on background image at positions of given decor tiles
    DrawTrunks {
        #[command(flatten)]
        map: MapArgs,
        /// Template image (ex: trunk.png)
        template: PathBuf,
        /// Decor tile gids, comma separated
        #[arg(value_delimiter = ',', required = true)]
        tiles: Vec<u32>,
        /// Terrain tile id (as shown in Tiled, in `--terrain-tileset`) placed in terrain layer at
        /// each trunk position (TMX is updated)
        #[arg(long)]
        trunk_tile_id: Option<u32>,
        /// Tileset source (as written in the TMX) of `--trunk-tile-id`
        #[arg(long, default_value = "terrain.tsx")]
        terrain_tileset: String,
        /// TMX terrain layer name (see `--trunk-tile-id`)
        #[arg(long, default_value = "terrain")]
        terrain_layer: String,
        /// Write the image here instead of overwriting the background image
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Vectorize the map (terrain layer, interiors zones, decor trees, background image) into
    /// an OSM-like extraction directory (GeoJSON layers, meta.json, flat height.png), in the
    /// `osm_extractor` format, readable by `oc_mapmaker`. 1 tile = 1 meter
    Vectorize {
        /// Map folder (ex: maps/dieppe), with world.tmx, background.png and decor.png
        map: PathBuf,
        /// Output directory (ex: mapmaking/sources/dieppe)
        output: PathBuf,
        /// Latitude of the map center (bbox computed like oc_mapmaker `[area]`)
        #[arg(long)]
        lat: f64,
        /// Longitude of the map center
        #[arg(long)]
        lon: f64,
    },
}

#[derive(Args)]
struct MapArgs {
    /// Map folder (ex: maps/dieppe)
    map: PathBuf,
    /// Background image file name, in map folder
    #[arg(long, default_value = "background.png")]
    background: String,
    /// TMX file name, in map folder
    #[arg(long, default_value = "world.tmx")]
    tmx: String,
    /// TMX decor layer name
    #[arg(long, default_value = "decor")]
    layer: String,
}

#[derive(Args)]
struct DetectArgs {
    /// Template image (ex: trunk.png)
    template: PathBuf,
    /// Min detection score. Score = ncc - peak_diff * peak_penalty, where ncc is the
    /// normalized cross-correlation (shape similarity, -1..1, insensitive to brightness) and
    /// peak_diff the color difference (sum of RGB abs diff) between the template brightest
    /// pixel and the closest pixel of the occurrence (rejects shapes of another color)
    #[arg(long, default_value_t = 0.775)]
    min_score: f32,
    /// See min_score
    #[arg(long, default_value_t = 0.01)]
    peak_penalty: f32,
    /// Min contrast of the occurrence relative to template contrast (1.0 = same contrast).
    /// Rejects textures matching the template shape weakly (ex: fields)
    #[arg(long, default_value_t = 0.65)]
    min_gain: f32,
    /// Max brightening of template dark pixels (mean of positive RGB differences sum). Sprites
    /// can be darkened (shadows) but are not expected to be brighter (rejects ex: fields)
    #[arg(long, default_value_t = 60.)]
    max_brighter: f32,
}

impl DetectArgs {
    fn params(&self) -> detect::Params {
        detect::Params {
            min_score: self.min_score,
            peak_penalty: self.peak_penalty,
            min_gain: self.min_gain,
            max_brighter: self.max_brighter,
        }
    }
}

impl MapArgs {
    fn background(&self) -> PathBuf {
        self.map.join(&self.background)
    }

    fn tmx(&self) -> PathBuf {
        self.map.join(&self.tmx)
    }
}

fn load_image(path: &Path) -> Result<RgbaImage> {
    println!("Load {}", path.display());
    Ok(image::open(path)
        .with_context(|| format!("Open {}", path.display()))?
        .into_rgba8())
}

fn save_image(img: &RgbaImage, path: &Path) -> Result<()> {
    println!("Write {}", path.display());
    let file = std::fs::File::create(path).with_context(|| format!("Create {}", path.display()))?;
    let encoder = PngEncoder::new_with_quality(
        std::io::BufWriter::new(file),
        CompressionType::Best,
        FilterType::Adaptive,
    );
    img.write_with_encoder(encoder)
        .with_context(|| format!("Write {}", path.display()))
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Vectorize {
            map,
            output,
            lat,
            lon,
        } => vectorize::run(&map, &output, lat, lon)?,
        Command::Detect { map, detect, sheet } => {
            let template = Template::load(&detect.template)?;
            let img = load_image(&map.background())?;
            let found = detect::find(&img, &template, &detect.params());
            for f in &found {
                println!(
                    "x={} y={} score={:.3} ncc={:.3} gain={:.2} peak_diff={} brighter={:.1}",
                    f.x, f.y, f.score, f.ncc, f.gain, f.peak_diff, f.brighter
                );
            }
            println!("{} found", found.len());
            if let Some(sheet) = sheet {
                save_image(
                    &detect::sheet(&img, &template, &found, detect.min_score),
                    &sheet,
                )?;
            }
        }
        Command::RemoveTrunks {
            map,
            detect,
            tiles,
            margin,
            radius,
            seed,
            output,
            dry_run,
        } => {
            let template = Template::load(&detect.template)?;
            let mut tmx = Tmx::load(&map.tmx())?;
            let mut layer = tmx.layer(&map.layer)?;
            let mut img = load_image(&map.background())?;
            let mut rng = seed.map(fastrand::Rng::with_seed).unwrap_or_default();

            let found = detect::find(&img, &template, &detect.params());
            println!("{} occurrences found", found.len());

            let mut placed = 0;
            for f in &found {
                let gid = tiles[rng.usize(..tiles.len())];
                match tmx.cell_for_center(gid, f.center(&template))? {
                    Some((tx, ty)) => {
                        let i = layer.index(tmx.width, tx, ty);
                        if layer.gids[i] != 0 {
                            println!(
                                "Cell {tx},{ty} already has decor {}, replaced",
                                layer.gids[i]
                            );
                        }
                        layer.gids[i] = gid;
                        placed += 1;
                    }
                    None => println!("Occurrence at {},{} is outside the map tiles", f.x, f.y),
                }
            }
            println!("{placed} decor tiles placed");
            if dry_run {
                return Ok(());
            }

            let holes = found
                .iter()
                .map(|f| Rect {
                    x: f.x as i64 - margin,
                    y: f.y as i64 - margin,
                    w: template.width() as i64 + 2 * margin,
                    h: template.height() as i64 + 2 * margin,
                })
                .collect::<Vec<_>>();
            Inpainter { ring: 2, radius }.fill(&mut img, &holes);

            save_image(&img, &output.unwrap_or(map.background()))?;
            tmx.set_layer(&layer);
            println!("Write {}", map.tmx().display());
            tmx.save()?;
        }
        Command::DrawTrunks {
            map,
            template,
            tiles,
            trunk_tile_id,
            terrain_tileset,
            terrain_layer,
            output,
        } => {
            let template = Template::load(&template)?;
            let mut tmx = Tmx::load(&map.tmx())?;
            let layer = tmx.layer(&map.layer)?;
            let trunk_gid = trunk_tile_id
                .map(|id| tmx.gid(&terrain_tileset, id))
                .transpose()?;
            let mut terrain = trunk_gid.map(|_| tmx.layer(&terrain_layer)).transpose()?;
            let mut img = load_image(&map.background())?;

            let mut drawn = 0;
            for ty in 0..tmx.height {
                for tx in 0..tmx.width {
                    let gid = layer.gids[layer.index(tmx.width, tx, ty)];
                    if !tiles.contains(&gid) {
                        continue;
                    }
                    let (cx, cy) = tmx.sprite_center(gid, tx, ty)?;
                    let x = (cx - template.width() as f32 / 2.).round() as i64;
                    let y = (cy - template.height() as f32 / 2.).round() as i64;
                    template.draw(&mut img, x, y);
                    if let (Some(terrain), Some(gid)) = (&mut terrain, trunk_gid) {
                        let i = terrain.index(tmx.width, tx, ty);
                        terrain.gids[i] = gid;
                    }
                    drawn += 1;
                }
            }
            if drawn == 0 {
                bail!("No decor tile {tiles:?} found in layer '{}'", map.layer);
            }
            println!("{drawn} drawn");
            save_image(&img, &output.unwrap_or(map.background()))?;
            if let Some(terrain) = &terrain {
                tmx.set_layer(terrain);
                println!("Write {}", map.tmx().display());
                tmx.save()?;
            }
        }
    }
    Ok(())
}
