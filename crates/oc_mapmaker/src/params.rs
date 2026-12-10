//! Map generation parameters (saved as `mapmaker.toml` in the output folder).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use osm_extractor::geo::{BBox, EARTH_RADIUS_M};
use serde::{Deserialize, Serialize};

pub const PARAMS_FILE: &str = "mapmaker.toml";
/// OpenCombat world scale.
pub const PIXELS_PER_METER: f64 = 5.0;
/// OpenCombat terrain tile size, in pixels (1 meter).
pub const TILE_SIZE: u32 = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    /// Map name (folder name when exported into `maps/`).
    pub name: String,
    /// Output folder.
    pub output: PathBuf,
    /// Resources folder (containing `climates/`).
    pub resources: PathBuf,
    pub area: Area,
    /// Climate (texture pack) identifier, ex: `temperate_summer`.
    pub climate: String,
    pub seed: u64,
    pub ground: GroundParams,
    pub roads: RoadParams,
    pub buildings: BuildingParams,
    pub trees: TreeParams,
    pub shadows: ShadowParams,
    pub relief: ReliefParams,
    pub extraction: ExtractionParams,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            name: "osm_map".into(),
            output: PathBuf::from("mapmaking/output/osm_map"),
            resources: PathBuf::from("mapmaking/resources"),
            area: Area::default(),
            climate: "temperate_summer".into(),
            seed: 42,
            ground: GroundParams::default(),
            roads: RoadParams::default(),
            buildings: BuildingParams::default(),
            trees: TreeParams::default(),
            shadows: ShadowParams::default(),
            relief: ReliefParams::default(),
            extraction: ExtractionParams::default(),
        }
    }
}

/// Map area: a north aligned rectangle around a center.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Area {
    pub lat: f64,
    pub lon: f64,
    /// Width in meters.
    pub width_m: f64,
    /// Height in meters.
    pub height_m: f64,
}

impl Default for Area {
    fn default() -> Self {
        // Sainte-Mère-Église
        Self {
            lat: 49.4083,
            lon: -1.3165,
            width_m: 600.0,
            height_m: 600.0,
        }
    }
}

impl Area {
    pub fn bbox(&self) -> BBox {
        let dlat = (self.height_m / 2.0 / EARTH_RADIUS_M).to_degrees();
        let dlon =
            (self.width_m / 2.0 / (EARTH_RADIUS_M * self.lat.to_radians().cos())).to_degrees();
        BBox {
            south: self.lat - dlat,
            west: self.lon - dlon,
            north: self.lat + dlat,
            east: self.lon + dlon,
        }
    }

    /// Map size in tiles (1 tile = 1 meter).
    pub fn tiles(&self) -> (u32, u32) {
        (
            (self.width_m.round() as u32).max(10),
            (self.height_m.round() as u32).max(10),
        )
    }

    /// Map size in pixels.
    pub fn pixels(&self) -> (u32, u32) {
        let (w, h) = self.tiles();
        (w * TILE_SIZE, h * TILE_SIZE)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GroundParams {
    /// Size (in meters) of large scale texture variations.
    pub variation_scale_m: f32,
    /// 0..1: how much textures variants are mixed.
    pub variation_strength: f32,
    /// Width (in meters) of noisy transitions between materials.
    pub edge_width_m: f32,
    /// Width (in meters) of the trampled margin (dirt, grass) along fields borders (0 = none).
    pub field_margin_m: f32,
}

impl Default for GroundParams {
    fn default() -> Self {
        Self {
            variation_scale_m: 60.0,
            variation_strength: 0.6,
            edge_width_m: 2.5,
            field_margin_m: 2.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoadParams {
    /// Multiplier applied to default road widths.
    pub width_factor: f32,
    /// Width (in meters) of gravel/dirt verge on each side of roads.
    pub verge_m: f32,
    /// Draw wheel ruts on tracks.
    pub ruts: bool,
    /// Shading (relief) opacity of road borders.
    pub shading: f32,
}

impl Default for RoadParams {
    fn default() -> Self {
        Self {
            width_factor: 1.0,
            verge_m: 0.8,
            ruts: true,
            shading: 0.35,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildingParams {
    /// Height of one level, in meters.
    pub level_height_m: f32,
    /// Default number of levels when OSM gives none.
    pub default_levels: f32,
    /// Ignore buildings smaller than this area (m²).
    pub min_area_m2: f32,
    /// Interior walls thickness, in meters.
    pub wall_m: f32,
}

impl Default for BuildingParams {
    fn default() -> Self {
        Self {
            level_height_m: 3.0,
            default_levels: 2.0,
            min_area_m2: 6.0,
            wall_m: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TreeParams {
    /// Minimal distance between trees in forests, in meters.
    pub forest_spacing_m: f32,
    /// Minimal distance between trees in orchards, in meters.
    pub orchard_spacing_m: f32,
    /// Distance between trees of tree rows, in meters.
    pub row_spacing_m: f32,
    /// Crown diameter range, in meters.
    pub crown_min_m: f32,
    pub crown_max_m: f32,
    /// Place some isolated trees on meadows/hedges (count per hectare).
    pub scattered_per_ha: f32,
    /// Plant trees along hedges (every N meters, 0 = none).
    pub hedge_tree_spacing_m: f32,
    /// Paint forests as a continuous shaded crown cover in the background (Close Combat
    /// style). Decor trees are then sparser (`canopy_tree_spacing_m`).
    pub canopy: bool,
    /// Canopy crowns diameter range, in meters.
    pub canopy_crown_min_m: f32,
    pub canopy_crown_max_m: f32,
    /// Minimal distance between decor trees in forests painted with a canopy, in meters.
    pub canopy_tree_spacing_m: f32,
    /// Proportion (0..1) of forest depths with dense `Underbrush` (others: `LightUnderbrush`).
    pub dense_underbrush: f32,
    /// Forest border width (meters) kept as `LightUnderbrush`.
    pub forest_edge_m: f32,
    /// Only place the trees of the vector data (`natural=tree`, `tree_row`): no generated
    /// trees in forests, orchards, hedges or meadows (use when data lists every tree).
    pub only_data_trees: bool,
}

impl Default for TreeParams {
    fn default() -> Self {
        Self {
            forest_spacing_m: 6.0,
            orchard_spacing_m: 8.0,
            row_spacing_m: 7.0,
            crown_min_m: 5.0,
            crown_max_m: 10.0,
            scattered_per_ha: 0.5,
            hedge_tree_spacing_m: 18.0,
            canopy: true,
            canopy_crown_min_m: 4.0,
            canopy_crown_max_m: 9.0,
            canopy_tree_spacing_m: 12.0,
            dense_underbrush: 0.45,
            forest_edge_m: 8.0,
            only_data_trees: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShadowParams {
    /// Shadow length per meter of object height.
    pub length_factor: f32,
    pub tree_opacity: f32,
    pub building_opacity: f32,
    pub hedge_opacity: f32,
    /// Blur radius of shadows, in meters.
    pub softness_m: f32,
}

impl Default for ShadowParams {
    fn default() -> Self {
        Self {
            length_factor: 0.45,
            tree_opacity: 0.5,
            building_opacity: 0.55,
            hedge_opacity: 0.45,
            softness_m: 0.5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReliefParams {
    /// Hillshade layer opacity (0 = none).
    pub hillshade: f32,
    /// Vertical exaggeration used for hillshade.
    pub exaggeration: f32,
}

impl Default for ReliefParams {
    fn default() -> Self {
        Self {
            hillshade: 0.35,
            exaggeration: 3.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtractionParams {
    pub overpass_url: String,
    pub height_zoom: u8,
    pub height_url: String,
    /// Extra margin (meters) downloaded around the area (avoid cut objects on borders).
    pub margin_m: f64,
    /// Wait (seconds) before automatically resuming a failed download (doubled at each failure,
    /// up to 10 times this value).
    pub retry_wait_s: u64,
    /// Maximum automatic resumes of a failed download (0: unlimited, until stopped).
    pub max_retries: u32,
    /// Use this existing extraction directory (`osm_extractor` format: GeoJSON layers,
    /// `meta.json`, `height.png`) instead of downloading OSM data. Relative to the current
    /// directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_dir: Option<PathBuf>,
}

impl Default for ExtractionParams {
    fn default() -> Self {
        Self {
            overpass_url: osm_extractor::overpass::DEFAULT_OVERPASS_URL.into(),
            height_zoom: 15,
            height_url: osm_extractor::height::DEFAULT_TILES_URL.into(),
            margin_m: 30.0,
            retry_wait_s: 20,
            max_retries: 0,
            source_dir: None,
        }
    }
}

impl Params {
    pub fn load(path: &Path) -> Result<Self> {
        let content =
            std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        toml::from_str(&content).with_context(|| format!("parse {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, toml::to_string_pretty(self)?)
            .with_context(|| format!("write {}", path.display()))
    }

    /// Folder where raw OSM data is stored.
    pub fn osm_dir(&self) -> PathBuf {
        match &self.extraction.source_dir {
            Some(dir) => dir.clone(),
            None => self.output.join("osm"),
        }
    }

    /// Bbox actually downloaded (area plus margin).
    pub fn download_bbox(&self) -> BBox {
        let mut area = self.area;
        area.width_m += 2.0 * self.extraction.margin_m;
        area.height_m += 2.0 * self.extraction.margin_m;
        area.bbox()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_roundtrip() {
        let params = Params::default();
        let text = toml::to_string_pretty(&params).unwrap();
        let back: Params = toml::from_str(&text).unwrap();
        assert_eq!(params, back);
    }

    #[test]
    fn area_bbox_size() {
        let area = Area::default();
        let (w, h) = area.bbox().size_meters();
        assert!((w - area.width_m).abs() < 1.0, "{w}");
        assert!((h - area.height_m).abs() < 3.0, "{h}");
    }
}
