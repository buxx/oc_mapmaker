//! Write generated map: GIMP file, PNGs, Tiled map and tilesets, OpenCombat meta.

use std::{fmt::Write as _, path::Path};

use anyhow::{Context, Result};
use image::{RgbaImage, imageops::FilterType};

use crate::{
    generate::{Generated, trees::SIZE_CLASSES, trees::class_crown_m},
    pack::Pack,
    params::{PIXELS_PER_METER, Params, TILE_SIZE},
    progress::Progress,
    raster::{draw_sprite, empty_layer},
    xcf::{self, XcfLayer},
};

pub const XCF_FILE: &str = "map.xcf";
/// Folder of per element type images (`<index>_<layer>.png`).
pub const LAYERS_DIR: &str = "layers";
const TERRAIN_TILES: u32 = 2000;
const DECOR_COLUMNS: u32 = 10;

pub fn export(
    params: &Params,
    pack: &Pack,
    generated: &Generated,
    progress: &Progress,
) -> Result<()> {
    let out = &params.output;
    std::fs::create_dir_all(out)?;
    params.save(&out.join(crate::params::PARAMS_FILE))?;

    progress.step("Write background, exteriors and interiors", 0.0)?;
    let background = generated.background();
    save_png(&background, &out.join("background.png"))?;
    // Interiors are drawn over the background when buildings are entered: keep only buildings
    save_png(&generated.interiors, &out.join("interiors.png"))?;
    // Buildings exteriors (roofs) are not part of the background: own image layer
    let exteriors = generated
        .exteriors()
        .cloned()
        .unwrap_or_else(|| empty_layer(generated.w, generated.h));
    save_png(&exteriors, &out.join("exteriors.png"))?;
    // One image per element type (fields, roads, hedges, buildings...), for map makers
    let layers_dir = out.join(LAYERS_DIR);
    if layers_dir.is_dir() {
        std::fs::remove_dir_all(&layers_dir)?;
    }
    std::fs::create_dir_all(&layers_dir)?;
    for (i, layer) in generated.layers.iter().enumerate() {
        save_png(
            &layer.image,
            &layers_dir.join(format!("{i:02}_{}.png", layer.slug())),
        )?;
    }
    let preview = generated.preview(&background);
    save_png(&preview, &out.join("preview.png"))?;
    generated
        .terrain
        .preview()
        .save(out.join("terrain_preview.png"))?;

    progress.step("Write minimaps", 0.2)?;
    image::imageops::resize(&preview, 2048, 2048, FilterType::Triangle)
        .save(out.join("minimap.png"))?;
    image::imageops::resize(&preview, 400, 400, FilterType::Triangle)
        .save(out.join("hud_minimap.png"))?;

    progress.step("Write GIMP file", 0.3)?;
    let mut layers: Vec<XcfLayer> = vec![XcfLayer {
        name: "interiors".into(),
        image: &generated.interiors,
        visible: false,
        opacity: 1.0,
    }];
    for layer in generated.layers.iter().rev() {
        layers.push(XcfLayer {
            name: layer.name.into(),
            image: &layer.image,
            visible: true,
            opacity: layer.opacity,
        });
    }
    xcf::write(&out.join(XCF_FILE), generated.w, generated.h, &layers)?;

    progress.step("Write tilesets", 0.7)?;
    copy_resource(params, "tmx/terrain.tsx", out)?;
    copy_resource(params, "tmx/terrain.png", out)?;
    copy_resource(params, "tmx/height.tsx", out)?;
    copy_resource(params, "tmx/height.png", out)?;
    write_decor(params, pack, out)?;

    progress.step("Write world.tmx", 0.8)?;
    let tmx = world_tmx(params, pack, generated);
    std::fs::write(out.join("world.tmx"), tmx)?;
    std::fs::write(
        out.join("meta.toml"),
        format!(
            "revision = 1\ngeo_meters_per_z = {}\naddress = \"{:.5},{:.5}\"\n",
            generated.meters_per_z, params.area.lat, params.area.lon
        ),
    )?;
    write_credits(params, out)?;
    progress.step("Export done", 1.0)?;
    progress.log(format!("Map written in {}", out.display()));
    Ok(())
}

fn save_png(image: &RgbaImage, path: &Path) -> Result<()> {
    image
        .save(path)
        .with_context(|| format!("write {}", path.display()))
}

fn copy_resource(params: &Params, rel: &str, out: &Path) -> Result<()> {
    let from = params.resources.join(rel);
    let name = Path::new(rel).file_name().expect("file name");
    std::fs::copy(&from, out.join(name)).with_context(|| format!("copy {}", from.display()))?;
    Ok(())
}

fn write_credits(params: &Params, out: &Path) -> Result<()> {
    // Full credits are in `mapmaking/CREDITS.md` (resources parent), `resources/CREDITS.md`
    // only points to it
    let full = params.resources.join("../CREDITS.md");
    let credits = if full.is_file() {
        full
    } else {
        params.resources.join("CREDITS.md")
    };
    if credits.is_file() {
        std::fs::copy(&credits, out.join("CREDITS"))?;
    }
    Ok(())
}

/// Decor tile size (pixels): fits the biggest crown.
pub fn decor_tile_size(params: &Params) -> u32 {
    let px = (params.trees.crown_max_m * PIXELS_PER_METER as f32).ceil() as u32 + 6;
    px.div_ceil(8) * 8
}

/// Decor tile index of a tree.
pub fn decor_index(sprite: usize, class: usize) -> u32 {
    (sprite * SIZE_CLASSES + class) as u32
}

/// Write decor.png / decor.tsx (one tile per tree sprite and size class).
fn write_decor(params: &Params, pack: &Pack, out: &Path) -> Result<()> {
    let size = decor_tile_size(params);
    let count = (pack.trees.len() * SIZE_CLASSES).max(1) as u32;
    let rows = count.div_ceil(DECOR_COLUMNS);
    let mut atlas = empty_layer(DECOR_COLUMNS * size, rows * size);
    for (sprite_index, sprite) in pack.trees.iter().enumerate() {
        for class in 0..SIZE_CLASSES {
            let index = decor_index(sprite_index, class);
            let crown = class_crown_m(params.trees.crown_min_m, params.trees.crown_max_m, class)
                * PIXELS_PER_METER as f32;
            let scale = crown / sprite.image.width().max(sprite.image.height()) as f32;
            let cx = (index % DECOR_COLUMNS * size) as f32 + size as f32 / 2.0;
            let cy = (index / DECOR_COLUMNS * size) as f32 + size as f32 / 2.0;
            draw_sprite(&mut atlas, &sprite.image, cx, cy, 0.0, scale, None, 1.0);
        }
    }
    save_png(&atlas, &out.join("decor.png"))?;

    // Sprite center must be at (tx * 5 + 2, ty * 5 + 2), see `Tree::center`
    let offset_x = 2 - (size / 2) as i32;
    let offset_y = (size / 2) as i32 - (TILE_SIZE as i32 - 2);
    let mut tsx = String::new();
    let _ = writeln!(tsx, r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    let _ = writeln!(
        tsx,
        r#"<tileset version="1.10" tiledversion="1.12.2" name="decor" tilewidth="{size}" tileheight="{size}" tilecount="{count}" columns="{DECOR_COLUMNS}">"#
    );
    let _ = writeln!(tsx, r#" <tileoffset x="{offset_x}" y="{offset_y}"/>"#);
    let _ = writeln!(
        tsx,
        r#" <image source="decor.png" width="{}" height="{}"/>"#,
        atlas.width(),
        atlas.height()
    );
    for id in 0..count {
        let _ = writeln!(
            tsx,
            r#" <tile id="{id}">
  <properties>
   <property name="DESTRUCTION_RESISTANCE" type="float" value="0.5"/>
  </properties>
 </tile>"#
        );
    }
    let _ = writeln!(tsx, "</tileset>");
    std::fs::write(out.join("decor.tsx"), tsx)?;
    Ok(())
}

fn csv(values: impl Iterator<Item = u32>, width: u32) -> String {
    let values: Vec<String> = values.map(|v| v.to_string()).collect();
    values
        .chunks(width as usize)
        .map(|row| row.join(","))
        .collect::<Vec<_>>()
        .join(",\n")
}

fn world_tmx(params: &Params, pack: &Pack, g: &Generated) -> String {
    let (tw, th) = (g.terrain.w, g.terrain.h);
    let decor_count = (pack.trees.len() * SIZE_CLASSES).max(1) as u32;
    let terrain_gid = 1;
    let decor_gid = terrain_gid + TERRAIN_TILES;
    let height_gid = decor_gid + decor_count;

    let terrain = csv(
        g.terrain.natures.iter().map(|n| n.tile_id() + terrain_gid),
        tw,
    );
    let heights = csv(g.heights.iter().map(|z| *z as u32 + height_gid), tw);
    let mut decor = vec![0u32; (tw * th) as usize];
    for tree in &g.trees {
        decor[(tree.ty * tw + tree.tx) as usize] = decor_index(tree.sprite, tree.class) + decor_gid;
    }
    let decor = csv(decor.into_iter(), tw);
    let (w, h) = (g.w, g.h);
    // Per element type image layers, in a hidden group (background.png is their flattening)
    let mut art = String::new();
    for (i, layer) in g.layers.iter().enumerate() {
        let _ = writeln!(
            art,
            r#"  <imagelayer id="{}" name="{}"{}>
   <image source="{LAYERS_DIR}/{i:02}_{}.png" width="{w}" height="{h}"/>
  </imagelayer>"#,
            100 + i,
            layer.name.replace('&', "&amp;"),
            if layer.in_background {
                ""
            } else {
                r#" visible="0""#
            },
            layer.slug(),
        );
    }

    let mut next_object = 1;
    let mut object = || {
        let id = next_object;
        next_object += 1;
        id
    };

    // Interiors zones (building footprints)
    let mut interiors = String::new();
    for building in &g.buildings {
        let (x0, y0) = building.ring[0];
        let points: Vec<String> = building
            .ring
            .iter()
            .map(|(x, y)| format!("{:.2},{:.2}", x - x0, y - y0))
            .collect();
        let _ = writeln!(
            interiors,
            r#"  <object id="{}" x="{x0:.2}" y="{y0:.2}">
   <polygon points="{}"/>
  </object>"#,
            object(),
            points.join(" ")
        );
    }

    // Spawn zones: map borders
    let depth_x = (w as f32 * 0.12).max(50.0);
    let depth_y = (h as f32 * 0.12).max(50.0);
    let mut spawns = String::new();
    for (name, x, y, zw, zh) in [
        ("North", 0.0, 0.0, w as f32, depth_y),
        ("South", 0.0, h as f32 - depth_y, w as f32, depth_y),
        ("West", 0.0, 0.0, depth_x, h as f32),
        ("East", w as f32 - depth_x, 0.0, depth_x, h as f32),
    ] {
        let _ = writeln!(
            spawns,
            r#"  <object id="{}" name="{name}" x="{x:.1}" y="{y:.1}" width="{zw:.1}" height="{zh:.1}"/>"#,
            object()
        );
    }

    let mut flags = String::new();
    for (name, x, y, fw, fh) in &g.flags {
        let _ = writeln!(
            flags,
            r#"  <object id="{}" name="{name}" x="{x:.1}" y="{y:.1}" width="{fw:.1}" height="{fh:.1}"/>"#,
            object()
        );
    }
    let next_object_id = object();

    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!-- Generated by oc_mapmaker ({name}, {lat:.5},{lon:.5}, climate {climate}) -->
<map version="1.10" tiledversion="1.12.2" orientation="orthogonal" renderorder="right-down" width="{tw}" height="{th}" tilewidth="{ts}" tileheight="{ts}" infinite="0" nextlayerid="200" nextobjectid="{next_object_id}">
 <tileset firstgid="{terrain_gid}" source="terrain.tsx"/>
 <tileset firstgid="{decor_gid}" source="decor.tsx"/>
 <tileset firstgid="{height_gid}" source="height.tsx"/>
 <layer id="1" name="terrain" width="{tw}" height="{th}" visible="0">
  <data encoding="csv">
{terrain}
</data>
 </layer>
 <layer id="2" name="height" width="{tw}" height="{th}" visible="0">
  <data encoding="csv">
{heights}
</data>
 </layer>
 <group id="11" name="art_layers" visible="0">
{art} </group>
 <imagelayer id="3" name="background_image">
  <image source="background.png" width="{w}" height="{h}"/>
 </imagelayer>
 <imagelayer id="10" name="exteriors_image">
  <image source="exteriors.png" width="{w}" height="{h}"/>
 </imagelayer>
 <imagelayer id="4" name="interiors_image" visible="0">
  <image source="interiors.png" width="{w}" height="{h}"/>
 </imagelayer>
 <layer id="5" name="decor" width="{tw}" height="{th}" offsetx="0" offsety="0">
  <data encoding="csv">
{decor}
</data>
 </layer>
 <objectgroup id="6" name="interiors_zones" visible="0">
{interiors} </objectgroup>
 <objectgroup id="7" name="spawn_zones" visible="0">
{spawns} </objectgroup>
 <objectgroup id="8" name="flags">
{flags} </objectgroup>
 <objectgroup id="9" name="places" visible="0">
 </objectgroup>
</map>
"#,
        name = params.name,
        lat = params.area.lat,
        lon = params.area.lon,
        climate = pack.id,
        ts = TILE_SIZE,
    )
}
