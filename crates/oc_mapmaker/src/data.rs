//! OSM data extraction (with cache) and projection to map pixels.

use std::{path::Path, time::Duration};

use anyhow::{Context, Result};
use osm_extractor::{
    feature::{DataType, Feature, FeatureCollection, Geometry, Point},
    geo::{BBox, Projector},
    height,
    meta::{HeightMeta, Meta},
    overpass::Overpass,
};
use serde::{Deserialize, Serialize};
use tiny_skia::{Path as SkPath, PathBuilder};

use crate::{
    params::Params,
    progress::{Cancelled, Progress},
};

/// Download state of an extraction directory, saved after each downloaded layer so that an
/// interrupted extraction (Overpass errors...) resumes where it stopped.
#[derive(Debug, Default, Serialize, Deserialize)]
struct DownloadState {
    bbox: Option<BBox>,
    /// Names of the layers already downloaded for `bbox`.
    done: Vec<String>,
    /// Elevation downloaded for `bbox`.
    #[serde(default)]
    height: Option<HeightMeta>,
}

const DOWNLOAD_STATE_FILE: &str = "download.json";

impl DownloadState {
    fn load(dir: &Path, bbox: &BBox) -> Self {
        let state: Self = std::fs::read_to_string(dir.join(DOWNLOAD_STATE_FILE))
            .ok()
            .and_then(|content| serde_json::from_str(&content).ok())
            .unwrap_or_default();
        if state.bbox.as_ref() == Some(bbox) {
            state
        } else {
            Self {
                bbox: Some(*bbox),
                ..Default::default()
            }
        }
    }

    fn save(&self, dir: &Path) -> Result<()> {
        let path = dir.join(DOWNLOAD_STATE_FILE);
        std::fs::write(&path, serde_json::to_string_pretty(self)?)
            .with_context(|| format!("write {}", path.display()))
    }

    fn has_layer(&self, dir: &Path, type_: DataType) -> bool {
        self.done.iter().any(|name| name == type_.name())
            && dir.join(type_.geojson_file()).is_file()
    }
}

const ELEVATION_ATTEMPTS: u32 = 3;

/// Run `download`, and when it fails (Overpass overloaded...) wait and resume automatically,
/// until it succeeds, `max_retries` is reached or the user stops.
fn with_resume<T>(
    params: &Params,
    progress: &Progress,
    what: &str,
    mut download: impl FnMut() -> Result<T>,
) -> Result<T> {
    let base = params.extraction.retry_wait_s.max(1);
    let max = params.extraction.max_retries;
    let mut failures: u32 = 0;
    loop {
        match download() {
            Ok(value) => return Ok(value),
            Err(_) if progress.is_cancelled() => return Err(Cancelled.into()),
            Err(error) => {
                failures += 1;
                if max != 0 && failures > max {
                    return Err(error.context(format!(
                        "{what}: gave up after {max} automatic resume(s) \
                         (downloaded layers are kept, retry to resume)"
                    )));
                }
                let wait = Duration::from_secs((base << (failures - 1).min(4)).min(base * 10));
                let limit = if max == 0 {
                    String::new()
                } else {
                    format!("/{max}")
                };
                progress.log(format!(
                    "WARNING: {what} failed ({error:#}). Automatic resume {failures}{limit} in {}s",
                    wait.as_secs()
                ));
                progress.sleep(wait)?;
                progress.log(format!("Resume {what}"));
            }
        }
    }
}

/// Download OSM data and elevation in `params.osm_dir()`, unless already present for the
/// same area (or `force`). Layers already downloaded by an interrupted extraction of the same
/// area are reused.
pub fn extract(params: &Params, force: bool, progress: &Progress) -> Result<()> {
    let dir = params.osm_dir();
    if params.extraction.source_dir.is_some() {
        Meta::load(&dir).context("source_dir is not an osm_extractor directory")?;
        progress.log(format!("Use existing vector data from {}", dir.display()));
        return Ok(());
    }
    let bbox = params.download_bbox();
    let cached = Meta::load(&dir).ok().is_some_and(|m| m.bbox == bbox)
        && DataType::LAYERS
            .iter()
            .all(|t| dir.join(t.geojson_file()).is_file())
        && dir.join(height::HEIGHT_FILE).is_file();
    if cached && !force {
        progress.log("OSM data already extracted for this area (use force to re-download)");
        return Ok(());
    }
    std::fs::create_dir_all(&dir)?;
    let size = bbox.size_meters();
    progress.log(format!(
        "Extract area {bbox} ({:.0}m x {:.0}m)",
        size.0, size.1
    ));

    let mut state = if force {
        DownloadState {
            bbox: Some(bbox),
            ..Default::default()
        }
    } else {
        DownloadState::load(&dir, &bbox)
    };
    let steps = (DataType::LAYERS.len() + 1) as f32;
    // Retries are done by `with_resume` (visible in logs, interruptible)
    let overpass = Overpass::new(&params.extraction.overpass_url)?
        .with_stop(progress.cancel_flag())
        .with_max_attempts(1);
    for (i, type_) in DataType::LAYERS.iter().enumerate() {
        if state.has_layer(&dir, *type_) {
            progress.log(format!("{type_}: already downloaded"));
            continue;
        }
        progress.step(format!("Download {type_}"), i as f32 / steps)?;
        let features = with_resume(params, progress, &format!("download {type_}"), || {
            overpass.fetch(*type_, &bbox)
        })?;
        progress.log(format!("{type_}: {} feature(s)", features.len()));
        FeatureCollection::new(features).save(&dir.join(type_.geojson_file()))?;
        state.done.retain(|name| name != type_.name());
        state.done.push(type_.name().to_string());
        state.save(&dir)?;
    }

    progress.step("Download elevation", DataType::LAYERS.len() as f32 / steps)?;
    if state.height.is_none() || !dir.join(height::HEIGHT_FILE).is_file() {
        let cancel = progress.cancel_flag();
        let mut attempt = 0;
        let grid = loop {
            attempt += 1;
            match height::fetch_with_stop(
                &bbox,
                params.extraction.height_zoom,
                &params.extraction.height_url,
                Some(&cancel),
            ) {
                Ok(grid) => break Some(grid),
                Err(_) if progress.is_cancelled() => return Err(Cancelled.into()),
                Err(error) if attempt < ELEVATION_ATTEMPTS => {
                    let wait = Duration::from_secs(10 * u64::from(attempt));
                    progress.log(format!(
                        "WARNING: elevation download failed ({error:#}), retry in {}s",
                        wait.as_secs()
                    ));
                    progress.sleep(wait)?;
                }
                Err(error) => {
                    progress.log(format!("WARNING: elevation not available: {error:#}"));
                    break None;
                }
            }
        };
        if let Some(grid) = grid {
            let height_meta = height::save(
                &grid,
                &dir,
                &bbox,
                params.extraction.height_zoom,
                &params.extraction.height_url,
            )?;
            progress.log(format!(
                "elevation: {}x{} px, {:.1}m..{:.1}m",
                height_meta.width, height_meta.height, height_meta.min, height_meta.max
            ));
            state.height = Some(height_meta);
            state.save(&dir)?;
        }
    } else {
        progress.log("elevation: already downloaded");
    }
    Meta {
        bbox,
        size_meters: size,
        height: state.height,
    }
    .save(&dir)?;
    Ok(())
}

/// Elevation in meters, covering the download bbox.
pub struct Elevation {
    pub bbox: BBox,
    pub w: u32,
    pub h: u32,
    pub values: Vec<f32>,
}

impl Elevation {
    fn load(dir: &Path, meta: &Meta) -> Result<Option<Self>> {
        let Some(height) = &meta.height else {
            return Ok(None);
        };
        let path = dir.join(&height.file);
        let image = image::open(&path)
            .with_context(|| format!("open {}", path.display()))?
            .to_luma16();
        let range = (height.max - height.min) as f32;
        let values = image
            .pixels()
            .map(|p| height.min as f32 + p.0[0] as f32 / 65535.0 * range)
            .collect();
        Ok(Some(Self {
            bbox: meta.bbox,
            w: image.width(),
            h: image.height(),
            values,
        }))
    }

    /// Bilinear elevation at a geographic point.
    pub fn at(&self, lon: f64, lat: f64) -> f32 {
        let x = ((lon - self.bbox.west) / (self.bbox.east - self.bbox.west) * self.w as f64 - 0.5)
            as f32;
        let y = ((self.bbox.north - lat) / (self.bbox.north - self.bbox.south) * self.h as f64
            - 0.5) as f32;
        let get = |x: i64, y: i64| {
            let x = x.clamp(0, self.w as i64 - 1) as u32;
            let y = y.clamp(0, self.h as i64 - 1) as u32;
            self.values[(y * self.w + x) as usize]
        };
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let top = get(x0, y0) + (get(x0 + 1, y0) - get(x0, y0)) * fx;
        let bottom = get(x0, y0 + 1) + (get(x0 + 1, y0 + 1) - get(x0, y0 + 1)) * fx;
        top + (bottom - top) * fy
    }
}

/// Extracted data ready to be drawn.
pub struct MapData {
    pub w: u32,
    pub h: u32,
    pub bbox: BBox,
    pub projector: Projector,
    pub roads: Vec<Feature>,
    pub buildings: Vec<Feature>,
    pub water: Vec<Feature>,
    pub forests: Vec<Feature>,
    pub landuse: Vec<Feature>,
    pub barriers: Vec<Feature>,
    pub trees: Vec<Feature>,
    pub elevation: Option<Elevation>,
}

impl MapData {
    pub fn load(params: &Params) -> Result<Self> {
        let dir = params.osm_dir();
        let meta = Meta::load(&dir).context("OSM data not extracted (run extraction first)")?;
        let load = |type_: DataType| -> Result<Vec<Feature>> {
            Ok(FeatureCollection::load(&dir.join(type_.geojson_file()))?.features)
        };
        let (w, h) = params.area.pixels();
        let bbox = params.area.bbox();
        Ok(Self {
            w,
            h,
            bbox,
            projector: Projector::new(bbox, w, h),
            roads: load(DataType::Road)?,
            buildings: load(DataType::Building)?,
            water: load(DataType::Water)?,
            forests: load(DataType::Forest)?,
            landuse: load(DataType::Landuse)?,
            barriers: load(DataType::Barrier)?,
            trees: load(DataType::Tree)?,
            elevation: Elevation::load(&dir, &meta)?,
        })
    }

    pub fn px(&self, p: Point) -> (f32, f32) {
        self.projector.project(p)
    }

    /// Geographic coordinates of a pixel.
    pub fn lonlat(&self, x: f32, y: f32) -> (f64, f64) {
        let lon = self.bbox.west + (x as f64 / self.w as f64) * (self.bbox.east - self.bbox.west);
        let lat =
            self.bbox.north - (y as f64 / self.h as f64) * (self.bbox.north - self.bbox.south);
        (lon, lat)
    }

    /// Polygon rings of an area geometry, in pixels.
    pub fn rings(&self, geometry: &Geometry) -> Vec<Vec<(f32, f32)>> {
        let rings: Vec<&Vec<Point>> = match geometry {
            Geometry::Polygon(rings) => rings.iter().collect(),
            Geometry::MultiPolygon(polygons) => polygons.iter().flatten().collect(),
            _ => vec![],
        };
        rings
            .into_iter()
            .map(|ring| ring.iter().map(|p| self.px(*p)).collect())
            .collect()
    }

    /// Outer rings only (one per polygon), in pixels.
    pub fn outer_rings(&self, geometry: &Geometry) -> Vec<Vec<(f32, f32)>> {
        match geometry {
            Geometry::Polygon(rings) => rings
                .first()
                .map(|r| vec![r.iter().map(|p| self.px(*p)).collect()])
                .unwrap_or_default(),
            Geometry::MultiPolygon(polygons) => polygons
                .iter()
                .filter_map(|p| p.first())
                .map(|r| r.iter().map(|p| self.px(*p)).collect())
                .collect(),
            _ => vec![],
        }
    }

    pub fn line(&self, geometry: &Geometry) -> Option<Vec<(f32, f32)>> {
        match geometry {
            Geometry::LineString(points) => Some(points.iter().map(|p| self.px(*p)).collect()),
            _ => None,
        }
    }

    pub fn is_area(geometry: &Geometry) -> bool {
        matches!(geometry, Geometry::Polygon(_) | Geometry::MultiPolygon(_))
    }
}

/// Closed path of rings (even-odd filled), translated by `-origin`.
pub fn rings_path(rings: &[Vec<(f32, f32)>], origin: (f32, f32)) -> Option<SkPath> {
    let mut builder = PathBuilder::new();
    for ring in rings {
        for (i, (x, y)) in ring.iter().enumerate() {
            if i == 0 {
                builder.move_to(x - origin.0, y - origin.1);
            } else {
                builder.line_to(x - origin.0, y - origin.1);
            }
        }
        builder.close();
    }
    builder.finish()
}

/// Open path of a polyline, translated by `-origin`.
pub fn line_path(points: &[(f32, f32)], origin: (f32, f32)) -> Option<SkPath> {
    let mut builder = PathBuilder::new();
    for (i, (x, y)) in points.iter().enumerate() {
        if i == 0 {
            builder.move_to(x - origin.0, y - origin.1);
        } else {
            builder.line_to(x - origin.0, y - origin.1);
        }
    }
    builder.finish()
}

/// Pixel bounding box (x0, y0, x1, y1) of rings.
pub fn bounds(rings: &[Vec<(f32, f32)>]) -> (f32, f32, f32, f32) {
    let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in rings.iter().flatten() {
        b.0 = b.0.min(*x);
        b.1 = b.1.min(*y);
        b.2 = b.2.max(*x);
        b.3 = b.3.max(*y);
    }
    b
}

/// Area (absolute) of a ring, in square pixels.
pub fn ring_area(ring: &[(f32, f32)]) -> f32 {
    let mut sum = 0.0;
    for i in 0..ring.len() {
        let (x0, y0) = ring[i];
        let (x1, y1) = ring[(i + 1) % ring.len()];
        sum += x0 * y1 - x1 * y0;
    }
    (sum / 2.0).abs()
}

pub fn point_in_ring(p: (f32, f32), ring: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = ring.len() - 1;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Stable hash of a feature id (for deterministic random choices).
pub fn id_hash(id: &str, seed: u64) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325 ^ seed;
    for b in id.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    splitmix(h)
}

pub fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Uniform float in 0..1 from a hash (uses the 24 high bits: to get several values from one
/// hash, rotate it, don't shift it right by 32 or more).
pub fn unit(h: u64) -> f32 {
    (h >> 40) as f32 / (1u64 << 24) as f32
}

#[cfg(test)]
mod tests {
    use std::{
        net::TcpListener,
        time::{Duration, Instant},
    };

    use super::*;

    /// Stopping interrupts a pending Overpass request (server never answers) quickly.
    #[test]
    fn stop_interrupts_download() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let _server = std::thread::spawn(move || {
            let _connections: Vec<_> = listener.incoming().collect();
        });
        let output = std::env::temp_dir().join(format!("oc_mapmaker_stop_{port}"));
        let mut params = Params {
            output: output.clone(),
            ..Default::default()
        };
        params.extraction.overpass_url = format!("http://127.0.0.1:{port}/api/interpreter");
        let progress = Progress::default();
        let canceller = progress.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            canceller.cancel();
        });
        let start = Instant::now();
        let error = extract(&params, false, &progress).unwrap_err();
        assert!(error.is::<Cancelled>(), "{error:#}");
        assert!(start.elapsed() < Duration::from_secs(3));
        let _ = std::fs::remove_dir_all(output);
    }
}
