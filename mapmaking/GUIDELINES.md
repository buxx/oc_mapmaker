# Map making guidelines (inspired by Close Combat modding)

This document summarizes how Close Combat (CC) map makers build maps, and how `oc_mapmaker`
transposes this workflow to generate OpenCombat maps from OpenStreetMap data.

Main sources: Mafi's *5CC* map editor manual and element tables (`5CC/5CC v1.22/Manuals`),
Dodam's tutorials (cliff, stream, crater), AA_Jimbo's *Dirt Roads* tutorial, the CC modding
file share (`filedn.com/.../Close Combat Series Downloads/Modmaking`).

## 1. What a Close Combat map is

| CC file | Content | OpenCombat equivalent |
|---|---|---|
| `.bgm` | Full background image (ground, roads, roofs, shadows) | `background.png` (`background_image` layer) |
| `.rfm` | Per building: *exterior* (roof) image + *interior* (floor plan) image + polygon | `interiors.png` + `interiors_zones` polygons |
| `.txt` | Terrain *element* grid + elevation | `terrain` tile layer + `height` tile layer of `world.tmx` |
| `.ovm` / `.mmm` | Downscaled overview / minimap | `minimap.png` / `hud_minimap.png` |
| tree patches (5CC `.5tl`) | Tree sprite + shadow + elements footprint | `decor` tile layer (sprites) + shadows baked in background + `Trunk`/`Underbrush` natures |

Scale: **5 pixels per meter** in CC2..CC5/TLD/WaR (8 px/m in newer games). OpenCombat also uses
**5 px/m**, with a 5 px (1 m) terrain tile, so CC textures can be used **without rescaling**.

CC elements are 10x10 px (2 m). OpenCombat terrain tiles are finer (1 m).

## 2. Layered art workflow (from CC tutorials)

The 5CC manual recommends, in order:

1. Paint a **basic background** without shadows and buildings: base ground pattern
   (grass), patches of other textures to break repetition, fields, dirt, water.
2. **Roads**: textured strip, irregular gravel/dirt **edges with gaps**, a shading layer
   (~35%): highlight on top/left edge, shadow on bottom/right edge. Dirt tracks get wheel ruts.
3. **Buildings and their shadows**. Keep this stage.
4. **Tree shadows** baked in the background (45..55% opacity, overlapping shadows must not
   stack: draw all shadows into one mask then apply opacity once).
5. Duplicate the background and paint **interiors** (floor + 1 element thick walls, doors, windows)
   on the copy.
6. Downscale for overview/minimap.

Rules of thumb:

- **Sun comes from top-left**: shadows fall to the bottom-right, highlights on top/left edges.
- Shadows are black, low opacity (30..50% for terrain detail, ~50% trees, buildings solid
  ~55..65%), each on its own layer so they can be tuned in the image editor.
- **Break repetition**: mix several variants of a texture with large scale noise.
- **Roughen hard edges** (spatter erasers, dissolve): never leave perfectly clean vector edges.
- Elevation is not shaded by the engine: suggest relief with hillshading (light from top-left).
- Walls are 1 element thick and must leave doors so soldiers can pass. Everything with a roof
  needs a floor.
- Each season/climate is a **separate repaint**: snowy ground, snowy roads, bare/conifer trees,
  frozen water... not a filter on a summer map.

## 3. Element (terrain) grid

Each terrain tile carries a *nature* (`mods/std1/natures.ron`) that defines cover, movement,
projectile interception... It must match the art. Mapping used by `oc_mapmaker`:

| Art | OpenCombat nature |
|---|---|
| Lawn, meadow, park | `ShortGrass` / `MiddleGrass` |
| Fields (crops), scrub, heath | `HighGrass` |
| Dirt track, farmyard, bare ground | `Dirt` |
| Paved road, parking, square | `Concrete` |
| Gravel path, railway ballast | `Gravel` |
| Sand, beach | `Sand` |
| Wetland | `Mud` |
| Water, river (deep in middle) | `Water` / `DeepWater` |
| Forest floor | `LightUnderbrush` / `Underbrush` |
| Tree trunk | `Trunk` |
| Hedge / bocage | `Hedge` |
| Stone wall / fence | `MiddleStoneWall` |
| Building walls | `BrickWall` (1 tile thick, with door gaps) |
| Building floor | `Concrete` |

## 4. Procedural generation from OpenStreetMap

Techniques retained (from CC tutorials and procedural generation literature):

- **Texture splatting**: one tiled texture per material, blended through per material masks.
  Masks are rasterized from OSM polygons, then their borders are perturbed with fractal noise
  (dissolve-like) so transitions look natural.
- **Large scale variation**: several variants of the same material are mixed by low frequency
  noise to avoid visible tiling.
- **Roads**: OSM ways are buffered by a width depending on `highway` class/`surface`; a wider,
  noisy "verge" (gravel/dirt) mask is drawn below; highlight/shadow offsets give relief; tracks
  get two wheel ruts.
- **Buildings**: OSM footprints. Roof = roof texture oriented along the building main axis
  with a ridge (two shaded halves, light from top-left), drop shadow to the bottom-right
  proportional to height (`building:levels`). Interior = floor texture + wall outline with door
  gaps, written to `interiors.png`, footprint polygon written as `interiors_zones` object.
- **Fields**: `landuse=farmland` texture chosen by `crop` (`wheat`/cereals -> yellow wheat rows,
  `vegetables`/`potato`/`maize`... -> green crop rows, `fallow` -> plowed), one texture per
  field randomly rotated, with an irregular trampled **margin** (dirt / sparse grass) inside the
  border (`ground.field_margin_m`).
- **Forests**: painted as a continuous **canopy** in the background, like CC maps (not only
  decor sprites): crowns are domes on a jittered grid (lobed outlines), shaded from the
  height field gradient (sun top-left), with self shadows (ray toward the light), darker crown
  borders, per crown tone variation, large scale light/dark masses, and a drop shadow on the
  ground around the forest. Decor trees are then sparser (`trees.canopy_tree_spacing_m`).
  Natures: `Underbrush` (dense, `trees.dense_underbrush`) and `LightUnderbrush` borders
  (`trees.forest_edge_m`).
- **Trees**: **Poisson disk sampling** inside forests (min spacing), along tree rows and on
  OSM `natural=tree` nodes (size from `diameter_crown`), `natural=shrub` nodes are bushes
  (`Hedge` nature on their crown). Random sprite/scale per tree. Shadows are offset/blurred
  silhouettes accumulated in one mask then applied once (no stacking). `trees.only_data_trees`
  disables every invented tree (forests, orchards, hedges, scattered): only the data trees, and
  so only their shadows, are drawn.
- **Hedges / walls**: OSM `barrier=*` ways buffered by their `width`, foliage base plus bushy
  shaded crowns (same crown painter as forests), noisy outline, drop shadow. Natures are a bit
  wider than the art (foliage overhang, 1 tile thick walls).
- **Military works**: `military=trench` lines (dug floor, light revetment rim, raised spoil
  lit on top-left) and areas (gun pits, dugouts); `barrier=fence fence_type=barbed_wire` as
  concertina loops (`Barbed` nature).
- **Buildings**: roofs follow `roof:material` (`roof_tiles`, `slate`) and `roof:colour`.
- **Elevation**: from Terrarium DEM tiles, resampled to the tile grid, exported in the `height`
  layer; a soft hillshade layer is added to the art.

## 5. Output of `oc_mapmaker`

```
<output>/
  mapmaker.toml      generation parameters (re-load in the GUI)
  osm/               raw extraction (GeoJSON + height.png + meta.json), unless
                     `extraction.source_dir` points to an existing extraction
  map.xcf            GIMP file, one layer per element type
  layers/NN_*.png    one image per element type (ground, meadows & gardens, bare ground,
                     fields, scrub, forest floor, water, forest canopy shadow, forest canopy,
                     road edges, roads, road shading, trenches, hillshade, hedge shadows,
                     hedges, wall & fence shadows, walls & fences, barbed wire, building
                     shadows, tree shadows, roofs (exteriors), trees (decor preview))
  background.png     flattening of the ground layers (no buildings exteriors, no tree sprites)
  exteriors.png      buildings exteriors (roofs), own layer like interiors
  interiors.png      building interiors (transparent elsewhere)
  minimap.png, hud_minimap.png, preview.png (everything flattened)
  world.tmx          Tiled map: terrain, height, decor (trees), `art_layers` group (one image
                     layer per element type, hidden), background/exteriors/interiors images,
                     interiors_zones, spawn_zones, flags, places
  terrain.tsx/png, decor.tsx/png, height.tsx/png, meta.toml
```

## 5b. Fidelity loop on a hand made map (Dieppe)

To tune the generator, the hand made `maps/dieppe` is regenerated from its own vector
representation and compared:

1. `cargo run --release -p oc_map_utils -- vectorize maps/dieppe mapmaking/sources/dieppe --lat 49.9 --lon 1.07`
   (terrain natures, interiors zones and decor trees -> OSM-like GeoJSON).
2. `cargo run --release -p oc_mapmaker -- --headless --config mapmaking/sources/dieppe.mapmaker.toml`
3. `python3 -I mapmaking/scripts/compare_maps.py maps/dieppe output/dieppe output/dieppe_compare`:
   terrain natures agreement and IoU, colors per nature, side by side crops. Painted shadows of
   the hand made map (tree/building shadows, absent from vector data) are detected
   (`reference_shadows.png`) and excluded from color comparison: the generator must not
   invent them.
4. `python3 -I mapmaking/scripts/calibrate_climate.py maps/dieppe output/dieppe mapmaking/resources/climates/dieppe/climate.toml`
   adjusts material tints toward the reference colors (repeat 2..3 times with step 2).

`mapmaking/scripts/extract_map_textures.py` extracts seamless textures from a hand made map
(`textures/dieppe/*`, used by the `dieppe` climate); `normandy_1944` is the same palette with
Close Combat community textures.

## 6. Resources

`mapmaking/scripts/fetch_resources.py` downloads the CC modding textures in
`mapmaking/downloads/filedn` (not versioned), `mapmaking/scripts/build_resources.py` converts the
selected ones into `mapmaking/resources/textures` and `mapmaking/resources/trees` (CC3 tree
chart sprites are already at 5 px/m), then `mapmaking/scripts/build_extra_resources.py` adds more
fields (wheat, crops, vegetable gardens), meadows, dirt tracks, hedge foliage textures, tree / hedge
sprites and decals (`mapmaking/resources/decals`: craters, shell holes, trench, weapon pit; it needs
GIMP 3 to read Paint Shop Pro tubes and some PSD layers). Climate packs are `mapmaking/resources/climates/*/climate.toml`:
`temperate_summer`, `temperate_autumn`, `winter`, `mediterranean`, `desert`, `normandy_1944`
(calibrated on Dieppe), `dieppe` (textures extracted from the Dieppe map).
Credits: `mapmaking/CREDITS.md`.
