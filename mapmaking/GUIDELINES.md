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
- **Trees**: **Poisson disk sampling** inside forests (min spacing), along tree rows and on
  OSM `natural=tree` nodes. Random sprite/scale per tree. Shadows are offset/blurred silhouettes
  accumulated in one mask then applied once (no stacking).
- **Hedges / walls**: OSM `barrier=*` ways buffered by 1..2 m, foliage or stone texture,
  noisy outline, drop shadow.
- **Elevation**: from Terrarium DEM tiles, resampled to the tile grid, exported in the `height`
  layer; a soft hillshade layer is added to the art.

## 5. Output of `oc_mapmaker`

```
<output>/
  mapmaker.toml      generation parameters (re-load in the GUI)
  osm/               raw extraction (GeoJSON + height.png + meta.json)
  map.xcf            GIMP file, one layer per stage
  background.png     flattened visible art (without tree sprites, which are decor)
  interiors.png      building interiors (transparent elsewhere)
  minimap.png, hud_minimap.png
  world.tmx          Tiled map: terrain, height, decor (trees), background/interiors images,
                     interiors_zones, spawn_zones, flags, places
  terrain.tsx/png, decor.tsx/png, height.tsx/png, meta.toml
```

GIMP layers (top to bottom): hidden `interiors`, `trees (decor preview)` (not part of
`background.png`: trees are `decor` sprites in game), `tree shadows`, `roofs`,
`building shadows`, `hedges & walls`, `hedge & wall shadows`, `hillshade`, `road shading`,
`roads`, `road edges`, `water`, `forest floor`, `landuse`, `ground`.

## 6. Resources

`mapmaking/scripts/fetch_resources.py` downloads the CC modding textures in
`mapmaking/downloads` (not versioned), `mapmaking/scripts/build_resources.py` converts the
selected ones into `mapmaking/resources/textures` and `mapmaking/resources/trees` (CC3 tree
chart sprites are already at 5 px/m). Climate packs are `mapmaking/resources/climates/*/climate.toml`:
`temperate_summer`, `temperate_autumn`, `winter`, `mediterranean`, `desert`.
Credits: `crates/oc_mapmaker/CREDITS.md`.
