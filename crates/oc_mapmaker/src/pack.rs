//! Climate texture packs: `resources/climates/<id>/climate.toml`.
//!
//! ```toml
//! name = "Temperate (summer)"
//! [materials.grass]
//! textures = ["textures/grass/dodamgrass01.png", "textures/grass/dodamgrass02.png"]
//! tint = [1.0, 1.0, 1.0]   # optional RGB multiplier
//! scale = 1.0              # optional texture scale
//! [trees]
//! deciduous = ["trees/deciduous/oak01.png"]
//! conifer = ["trees/conifer/pine01.png"]
//! ```
//!
//! Texture paths are relative to the resources folder.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use image::RgbaImage;
use serde::Deserialize;

use crate::raster::TextureSet;

pub const CLIMATES_DIR: &str = "climates";
pub const CLIMATE_FILE: &str = "climate.toml";

/// Materials used by the generator. Missing materials fall back to others.
pub const MATERIALS: &[(&str, &[&str])] = &[
    ("grass", &[]),
    ("meadow", &["grass"]),
    ("field", &["meadow", "grass"]),
    ("wheat", &["field", "high_grass", "meadow", "grass"]),
    ("crops", &["field", "meadow", "grass"]),
    ("plowed", &["field", "dirt"]),
    ("field_margin", &["dirt", "grass"]),
    ("canopy", &["hedge", "forest_floor"]),
    ("trench", &["dirt", "mud"]),
    ("high_grass", &["meadow", "grass"]),
    ("scrub", &["high_grass", "meadow", "grass"]),
    ("dirt", &["grass"]),
    ("forest_floor", &["dirt", "grass"]),
    ("residential", &["grass"]),
    ("farmyard", &["dirt"]),
    ("sand", &["dirt"]),
    ("rock", &["dirt"]),
    ("mud", &["dirt"]),
    ("water", &[]),
    ("asphalt", &["cobblestone", "gravel", "dirt"]),
    ("cobblestone", &["asphalt", "gravel", "dirt"]),
    ("paved_area", &["cobblestone", "asphalt"]),
    ("gravel", &["dirt"]),
    ("track", &["dirt"]),
    ("verge", &["gravel", "dirt"]),
    ("hedge", &["forest_floor", "high_grass"]),
    ("wall", &["rock", "gravel"]),
    ("roof", &[]),
    ("roof_tiles", &["roof"]),
    ("roof_slate", &["roof"]),
    ("floor", &["dirt"]),
    ("ballast", &["gravel"]),
];

#[derive(Debug, Clone, Deserialize)]
pub struct MaterialDef {
    pub textures: Vec<PathBuf>,
    #[serde(default = "default_tint")]
    pub tint: [f32; 3],
    #[serde(default = "default_scale")]
    pub scale: f32,
}

fn default_tint() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

fn default_trees() -> TreesDef {
    TreesDef {
        deciduous: vec![],
        conifer: vec![],
        bush: vec![],
        tint: default_tint(),
        default_conifer_ratio: default_conifer_ratio(),
    }
}

fn default_scale() -> f32 {
    1.0
}

#[derive(Debug, Clone, Deserialize)]
pub struct TreesDef {
    #[serde(default)]
    pub deciduous: Vec<PathBuf>,
    #[serde(default)]
    pub conifer: Vec<PathBuf>,
    #[serde(default)]
    pub bush: Vec<PathBuf>,
    /// Tint applied to tree sprites.
    #[serde(default = "default_tint")]
    pub tint: [f32; 3],
    /// Proportion of conifers in forests without OSM leaf type.
    #[serde(default = "default_conifer_ratio")]
    pub default_conifer_ratio: f32,
}

fn default_conifer_ratio() -> f32 {
    0.25
}

#[derive(Debug, Clone, Deserialize)]
pub struct ClimateDef {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub materials: BTreeMap<String, MaterialDef>,
    #[serde(default = "default_trees")]
    pub trees: TreesDef,
}

/// Available climates: (id, name).
pub fn list(resources: &Path) -> Vec<(String, String)> {
    let mut out = vec![];
    let Ok(entries) = std::fs::read_dir(resources.join(CLIMATES_DIR)) else {
        return out;
    };
    for entry in entries.flatten() {
        let file = entry.path().join(CLIMATE_FILE);
        if let Ok(content) = std::fs::read_to_string(&file)
            && let Ok(def) = toml::from_str::<ClimateDef>(&content)
        {
            out.push((entry.file_name().to_string_lossy().to_string(), def.name));
        }
    }
    out.sort();
    out
}

/// A tree sprite (RGBA, transparent background).
pub struct TreeSprite {
    pub path: PathBuf,
    pub image: RgbaImage,
    pub kind: TreeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeKind {
    Deciduous,
    Conifer,
    Bush,
}

pub struct Pack {
    pub id: String,
    pub def: ClimateDef,
    materials: BTreeMap<String, TextureSet>,
    /// Individual textures of a material (for per feature choice, ex: roofs, fields).
    singles: BTreeMap<String, Vec<TextureSet>>,
    pub trees: Vec<TreeSprite>,
}

impl Pack {
    pub fn load(resources: &Path, id: &str) -> Result<Self> {
        let file = resources.join(CLIMATES_DIR).join(id).join(CLIMATE_FILE);
        let content =
            std::fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
        let def: ClimateDef =
            toml::from_str(&content).with_context(|| format!("parse {}", file.display()))?;

        let mut materials = BTreeMap::new();
        let mut singles = BTreeMap::new();
        for (name, material) in &def.materials {
            let mut textures = vec![];
            for path in &material.textures {
                let full = resources.join(path);
                let image = image::open(&full)
                    .with_context(|| format!("open texture {}", full.display()))?
                    .to_rgba8();
                textures.push(image);
            }
            if textures.is_empty() {
                continue;
            }
            singles.insert(
                name.clone(),
                textures
                    .iter()
                    .map(|t| TextureSet {
                        textures: vec![t.clone()],
                        tint: material.tint,
                        scale: material.scale,
                    })
                    .collect(),
            );
            materials.insert(
                name.clone(),
                TextureSet {
                    textures,
                    tint: material.tint,
                    scale: material.scale,
                },
            );
        }
        if !materials.contains_key("grass") || !materials.contains_key("water") {
            bail!("climate {id} must define at least 'grass' and 'water' materials");
        }
        if !materials.contains_key("roof") {
            bail!("climate {id} must define 'roof' material");
        }

        let mut trees = vec![];
        for (kind, paths) in [
            (TreeKind::Deciduous, &def.trees.deciduous),
            (TreeKind::Conifer, &def.trees.conifer),
            (TreeKind::Bush, &def.trees.bush),
        ] {
            for path in paths {
                let full = resources.join(path);
                let mut image = image::open(&full)
                    .with_context(|| format!("open tree {}", full.display()))?
                    .to_rgba8();
                if def.trees.tint != [1.0, 1.0, 1.0] {
                    for p in image.pixels_mut() {
                        for i in 0..3 {
                            p.0[i] = (p.0[i] as f32 * def.trees.tint[i]).min(255.0) as u8;
                        }
                    }
                }
                trees.push(TreeSprite {
                    path: path.clone(),
                    image,
                    kind,
                });
            }
        }

        Ok(Self {
            id: id.to_string(),
            def,
            materials,
            singles,
            trees,
        })
    }

    fn resolve(&self, name: &str) -> String {
        if self.materials.contains_key(name) {
            return name.to_string();
        }
        let fallbacks = MATERIALS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, f)| *f)
            .unwrap_or(&[]);
        fallbacks
            .iter()
            .find(|f| self.materials.contains_key(**f))
            .unwrap_or(&"grass")
            .to_string()
    }

    /// Texture set of a material (with fallbacks).
    pub fn material(&self, name: &str) -> &TextureSet {
        &self.materials[&self.resolve(name)]
    }

    /// One texture of a material chosen by hash (for per feature variety).
    pub fn single(&self, name: &str, hash: u64) -> &TextureSet {
        let list = &self.singles[&self.resolve(name)];
        &list[(hash % list.len() as u64) as usize]
    }

    pub fn has(&self, name: &str) -> bool {
        self.materials.contains_key(name)
    }

    pub fn trees_of(&self, kind: TreeKind) -> Vec<usize> {
        let found: Vec<usize> = self
            .trees
            .iter()
            .enumerate()
            .filter(|(_, t)| t.kind == kind)
            .map(|(i, _)| i)
            .collect();
        if found.is_empty() && kind != TreeKind::Deciduous {
            return self.trees_of(TreeKind::Deciduous);
        }
        if found.is_empty() {
            return (0..self.trees.len()).collect();
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All versioned climate packs must load (all referenced files exist).
    #[test]
    fn all_climates_load() {
        let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mapmaking/resources");
        let climates = list(&resources);
        assert!(climates.len() >= 5, "{climates:?}");
        for (id, _) in climates {
            let pack = Pack::load(&resources, &id).unwrap_or_else(|e| panic!("{id}: {e:#}"));
            assert!(!pack.trees.is_empty(), "{id} has no trees");
            for (material, _) in MATERIALS {
                let _ = pack.material(material);
            }
        }
    }
}
