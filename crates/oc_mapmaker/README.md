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
| `map.xcf` | GIMP file, one layer per element type, plus hidden interiors |
| `layers/NN_<type>.png` | One image per element type: ground, meadows & gardens, bare ground, fields, scrub, forest floor, water, forest canopy (+ shadow), road edges, roads, road shading, trenches, hillshade, hedges (+ shadows), walls & fences (+ shadows), barbed wire, building shadows, tree shadows, roofs (exteriors), trees preview |
| `background.png` | Flattened ground layers (buildings exteriors and trees excluded) |
| `exteriors.png` | Buildings exteriors (roofs), independent layer like interiors |
| `interiors.png` | Buildings interiors (floors, walls, door), transparent elsewhere |
| `world.tmx` | Tiled map: `terrain` natures, `height`, `decor` (trees), hidden `art_layers` group (one image layer per element type), `background_image`, `exteriors_image`, `interiors_image`, `interiors_zones`, `spawn_zones` (North/South/West/East), `flags`, `places` |
| `terrain.tsx/png`, `height.tsx/png`, `decor.tsx/png` | Tilesets (decor built from climate tree sprites) |
| `meta.toml`, `minimap.png`, `hud_minimap.png` | OpenCombat map metadata and minimaps |
| `preview.png`, `terrain_preview.png` | Previews (background + trees, natures colors) |

After retouching `map.xcf` in GIMP, export the ground layers as `background.png`, the roofs
layer as `exteriors.png` and the `interiors` layer as `interiors.png`.

Note: the OpenCombat game reads `background_image` and `interiors_image`; drawing the
`exteriors_image` layer (roofs) must be supported by the game map reader.

## Generate from existing vector data

`[extraction] source_dir = "path"` uses an existing `osm_extractor`-like directory instead of
downloading OSM data (e.g. `mapmaking/sources/dieppe`, made by `oc_map_utils vectorize`
from the hand made Dieppe map). See `mapmaking/sources/dieppe.mapmaker.toml` and the fidelity
loop in [`mapmaking/GUIDELINES.md`](../../mapmaking/GUIDELINES.md).

To play the map, copy the output folder into `maps/<name>` (and reference its spawn zones and
flags in a battle).

## Texture packs

`mapmaking/resources/climates/<id>/climate.toml` maps materials (`grass`, `meadow`, `field`,
`dirt`, `forest_floor`, `water`, `asphalt`, `cobblestone`, `gravel`, `track`, `hedge`, `roof`,
`floor`, `wheat`, `crops`, `plowed`, `field_margin`, `scrub`, `canopy`, `trench`,
`roof_tiles`, `roof_slate`, ...) to texture files, with optional `tint` and `scale`, and lists tree sprites. See
`src/pack.rs`. Textures credits: [mapmaking/CREDITS.md](../../mapmaking/CREDITS.md).
