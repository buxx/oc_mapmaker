//! Minimal TMX editing: the file is edited as text to preserve everything else untouched
//! (order, formatting, properties). Only CSV encoded layers are supported.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

pub struct Tmx {
    path: PathBuf,
    content: String,
    pub width: u32,
    pub height: u32,
    pub tile_width: u32,
    pub tile_height: u32,
    tilesets: Vec<TilesetRef>,
}

struct TilesetRef {
    /// `source` attribute (ex: terrain.tsx)
    source: String,
    first_gid: u32,
    tile_width: u32,
    tile_height: u32,
    offset_x: i32,
    offset_y: i32,
}

/// CSV content of a layer, as gids
pub struct Layer {
    /// Byte range of the CSV text in the TMX content
    range: (usize, usize),
    pub gids: Vec<u32>,
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let needle = format!(" {name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')? + start;
    Some(tag[start..end].to_string())
}

fn attr_u32(tag: &str, name: &str) -> Result<u32> {
    attr(tag, name)
        .with_context(|| format!("Missing attribute {name} in {tag}"))?
        .parse()
        .with_context(|| format!("Invalid attribute {name} in {tag}"))
}

/// Iterate on opening tags `<name ...>` with their byte start
fn tags<'a>(content: &'a str, name: &str) -> Vec<(usize, &'a str)> {
    let needle = format!("<{name} ");
    content
        .match_indices(needle.as_str())
        .filter_map(|(i, _)| {
            let end = content[i..].find('>')? + i;
            Some((i, &content[i..=end]))
        })
        .collect()
}

impl Tmx {
    pub fn load(path: &Path) -> Result<Self> {
        let content =
            std::fs::read_to_string(path).with_context(|| format!("Read {}", path.display()))?;
        let (_, map) = tags(&content, "map")
            .into_iter()
            .next()
            .context("No <map> tag")?;
        let (width, height) = (attr_u32(map, "width")?, attr_u32(map, "height")?);
        let (tile_width, tile_height) = (attr_u32(map, "tilewidth")?, attr_u32(map, "tileheight")?);

        let dir = path.parent().unwrap_or(Path::new("."));
        let mut tilesets = vec![];
        for (_, tag) in tags(&content, "tileset") {
            let first_gid = attr_u32(tag, "firstgid")?;
            let tileset = match attr(tag, "source") {
                Some(source) => tiled::Loader::new()
                    .load_tsx_tileset(dir.join(&source))
                    .with_context(|| format!("Load tileset {source}"))?,
                None => bail!("Embedded tilesets are not supported (firstgid {first_gid})"),
            };
            tilesets.push(TilesetRef {
                source: attr(tag, "source").unwrap_or_default(),
                first_gid,
                tile_width: tileset.tile_width,
                tile_height: tileset.tile_height,
                offset_x: tileset.offset_x,
                offset_y: tileset.offset_y,
            });
        }
        tilesets.sort_by_key(|t| t.first_gid);

        Ok(Self {
            path: path.to_path_buf(),
            content,
            width,
            height,
            tile_width,
            tile_height,
            tilesets,
        })
    }

    /// Gid of the tile `tile_id` (as shown in Tiled) of the tileset whose source is `source`
    pub fn gid(&self, source: &str, tile_id: u32) -> Result<u32> {
        let t = self
            .tilesets
            .iter()
            .find(|t| t.source == source)
            .with_context(|| format!("No tileset with source '{source}'"))?;
        Ok(t.first_gid + tile_id)
    }

    fn tileset(&self, gid: u32) -> Result<&TilesetRef> {
        self.tilesets
            .iter()
            .rev()
            .find(|t| t.first_gid <= gid)
            .with_context(|| format!("No tileset for gid {gid}"))
    }

    /// Pixel position where the center of the tile sprite is drawn (same rule as Tiled and the
    /// game: sprite bottom aligned on the cell bottom, then the tileset offset is applied).
    pub fn sprite_center(&self, gid: u32, tx: u32, ty: u32) -> Result<(f32, f32)> {
        let t = self.tileset(gid)?;
        Ok((
            (tx * self.tile_width) as f32 + t.offset_x as f32 + t.tile_width as f32 / 2.,
            ((ty + 1) * self.tile_height) as f32 + t.offset_y as f32 - t.tile_height as f32 / 2.,
        ))
    }

    /// Inverse of [`Self::sprite_center`]: cell whose sprite center is the nearest of `center`.
    pub fn cell_for_center(&self, gid: u32, center: (f32, f32)) -> Result<Option<(u32, u32)>> {
        let t = self.tileset(gid)?;
        let tx = (center.0 - t.offset_x as f32 - t.tile_width as f32 / 2.) / self.tile_width as f32;
        let ty = (center.1 - t.offset_y as f32 + t.tile_height as f32 / 2.)
            / self.tile_height as f32
            - 1.;
        let (tx, ty) = (tx.round(), ty.round());
        if tx < 0. || ty < 0. || tx >= self.width as f32 || ty >= self.height as f32 {
            return Ok(None);
        }
        Ok(Some((tx as u32, ty as u32)))
    }

    pub fn layer(&self, name: &str) -> Result<Layer> {
        let (start, _) = tags(&self.content, "layer")
            .into_iter()
            .find(|(_, tag)| attr(tag, "name").as_deref() == Some(name))
            .with_context(|| format!("No layer named '{name}'"))?;
        let data_start = self.content[start..].find("<data").context("No <data>")? + start;
        let data_tag_end = self.content[data_start..].find('>').context("Bad <data>")? + data_start;
        let data_tag = &self.content[data_start..=data_tag_end];
        if attr(data_tag, "encoding").as_deref() != Some("csv")
            || attr(data_tag, "compression").is_some()
        {
            bail!("Layer '{name}' must be CSV encoded without compression");
        }
        let csv_start = data_tag_end + 1;
        let csv_end = self.content[csv_start..]
            .find("</data>")
            .context("No </data>")?
            + csv_start;

        let gids = self.content[csv_start..csv_end]
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                s.parse::<u32>()
                    .with_context(|| format!("Invalid gid '{s}'"))
            })
            .collect::<Result<Vec<_>>>()?;
        if gids.len() != (self.width * self.height) as usize {
            bail!(
                "Layer '{name}' has {} tiles, expected {}",
                gids.len(),
                self.width * self.height
            );
        }

        Ok(Layer {
            range: (csv_start, csv_end),
            gids,
        })
    }

    /// Polygons (absolute pixel coordinates) of objects of the object group `name`.
    pub fn polygons(&self, name: &str) -> Result<Vec<Vec<(f64, f64)>>> {
        let (start, _) = tags(&self.content, "objectgroup")
            .into_iter()
            .find(|(_, tag)| attr(tag, "name").as_deref() == Some(name))
            .with_context(|| format!("No object group named '{name}'"))?;
        let end = self.content[start..]
            .find("</objectgroup>")
            .context("No </objectgroup>")?
            + start;
        let group = &self.content[start..end];
        let mut polygons = vec![];
        for (i, object) in tags(group, "object") {
            if object.ends_with("/>") {
                continue;
            }
            let x: f64 = attr(object, "x").context("object x")?.parse()?;
            let y: f64 = attr(object, "y").context("object y")?.parse()?;
            let object_end = group[i..].find("</object>").map_or(group.len(), |e| e + i);
            let Some((_, polygon)) = tags(&group[i..object_end], "polygon").into_iter().next()
            else {
                continue;
            };
            let points = attr(polygon, "points")
                .context("polygon points")?
                .split_whitespace()
                .map(|p| {
                    let (px, py) = p.split_once(',').context("polygon point")?;
                    Ok((x + px.parse::<f64>()?, y + py.parse::<f64>()?))
                })
                .collect::<Result<Vec<_>>>()?;
            polygons.push(points);
        }
        Ok(polygons)
    }

    pub fn set_layer(&mut self, layer: &Layer) {
        let mut csv = String::with_capacity(layer.gids.len() * 2 + self.height as usize);
        csv.push('\n');
        for (i, row) in layer.gids.chunks(self.width as usize).enumerate() {
            for (j, gid) in row.iter().enumerate() {
                csv.push_str(&gid.to_string());
                let last = i + 1 == self.height as usize && j + 1 == row.len();
                if !last {
                    csv.push(',');
                }
            }
            csv.push('\n');
        }
        self.content
            .replace_range(layer.range.0..layer.range.1, &csv);
    }

    pub fn save(&self) -> Result<()> {
        std::fs::write(&self.path, &self.content)
            .with_context(|| format!("Write {}", self.path.display()))
    }
}

impl Layer {
    pub fn index(&self, width: u32, tx: u32, ty: u32) -> usize {
        (ty * width + tx) as usize
    }
}
