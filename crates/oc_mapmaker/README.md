# oc_mapmaker

Graphical tool generating OpenCombat maps from OpenStreetMap data, following Close Combat map
making practices (see [`mapmaking/GUIDELINES.md`](../../mapmaking/GUIDELINES.md)).

```bash
cargo run --release -p oc_mapmaker
```

1. Right click on the OSM map to choose the map center, set width/height (meters).
2. Choose a climate (texture pack from `mapmaking/resources/climates`) and tune parameters.
3. Click **Generate map**. OSM data is downloaded once per area (cached in `<output>/osm`).
   If Overpass fails (502, timeout...), the download waits and resumes automatically
   (*Extraction* parameters: wait, max resumes, 0 = unlimited). **■ Stop** stops download
   and generation at any time; layers already downloaded are kept and reused by the next run
   (`<output>/osm/download.json`).

Headless generation (parameters file is written in each output folder):

```bash
cargo run --release -p oc_mapmaker -- --headless --config mapmaking/output/my_map/mapmaker.toml
```

## Output

| File | Content |
|---|---|
| `map.xcf` | GIMP file, one layer per stage (ground, landuse, forest floor, water, road edges, roads, road shading, hillshade, hedges & walls and their shadows, building shadows, roofs, tree shadows, trees preview, hidden interiors) |
| `background.png` | Flattened background (trees excluded: they are `decor` sprites) |
| `interiors.png` | Buildings interiors (floors, walls, door), transparent elsewhere |
| `world.tmx` | Tiled map: `terrain` natures, `height`, `decor` (trees), image layers, `interiors_zones`, `spawn_zones` (North/South/West/East), `flags`, `places` |
| `terrain.tsx/png`, `height.tsx/png`, `decor.tsx/png` | Tilesets (decor built from climate tree sprites) |
| `meta.toml`, `minimap.png`, `hud_minimap.png` | OpenCombat map metadata and minimaps |
| `preview.png`, `terrain_preview.png` | Previews (background + trees, natures colors) |

After retouching `map.xcf` in GIMP, export the visible layers (without the trees preview) as
`background.png` and the `interiors` layer as `interiors.png`.

To play the map, copy the output folder into `maps/<name>` (and reference its spawn zones and
flags in a battle).

## Texture packs

`mapmaking/resources/climates/<id>/climate.toml` maps materials (`grass`, `meadow`, `field`,
`dirt`, `forest_floor`, `water`, `asphalt`, `cobblestone`, `gravel`, `track`, `hedge`, `roof`,
`floor`, ...) to texture files, with optional `tint` and `scale`, and lists tree sprites. See
`src/pack.rs`. Textures credits: [CREDITS.md](CREDITS.md).
