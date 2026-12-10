//! Roads, tracks, paths and railways.
//!
//! Lines are smoothed (rounded corners) then stroked per surface into one mask each, so junctions
//! and road ends are clean unions. Asphalt, tracks and paths are painted procedurally (base color
//! from the climate material mean, structure from noise): worn asphalt with patches, cracks and
//! dirty edges, compacted dirt tracks with wheel ruts, grass strips and grass tufts on the edges.

use image::RgbaImage;
use osm_extractor::feature::Feature;
use rayon::prelude::*;
use tiny_skia::{LineCap, LineJoin, Stroke, StrokeDash};

use super::Ctx;
use crate::{
    data::{MapData, id_hash, line_path, rings_path, splitmix, unit},
    pack::Pack,
    params::TILE_SIZE,
    raster::{
        Canvas, Mask, NoiseField, TexTransform, TextureSet, blend, empty_layer, for_mask_pixels,
        paint_color, paint_relief, paint_texture, smoothstep,
    },
    terrain::Nature,
};

/// Relative luminance amplitude (one std dev) of the fine grain of asphalt and dirt surfaces.
const ASPHALT_GRAIN: f32 = 0.14;
const DIRT_GRAIN: f32 = 0.09;
/// Amplitude of per pixel speckles (grit) of asphalt and dirt surfaces.
const ASPHALT_SPECK: f32 = 0.28;
const DIRT_SPECK: f32 = 0.2;

/// Factor applied to the `roads.shading` parameter.
const RELIEF_FACTOR: f32 = 0.5;

/// Trampled margin of tracks and paths (terrain `Dirt` on grass tiles beyond the painted
/// surface: hand made maps paint mixed border tiles as dirt), in meters on each side.
const DIRT_MARGIN_M: f32 = 0.5;

/// Darkening of roads under forest canopies (0..1).
const FOREST_SHADE: f32 = 0.45;

fn is_forest(n: Nature) -> bool {
    matches!(n, Nature::Underbrush)
}

/// Forest proximity per pixel (0..1), from the terrain natures before roads are applied.
fn forest_proximity(ctx: &Ctx) -> Mask {
    let t = TILE_SIZE;
    let mut mask = Mask::new(ctx.w, ctx.h);
    let terrain = &ctx.terrain;
    mask.data
        .par_chunks_mut(ctx.w as usize)
        .enumerate()
        .for_each(|(y, row)| {
            let ty = y as u32 / t;
            if ty >= terrain.h {
                return;
            }
            for (x, v) in row.iter_mut().enumerate() {
                let tx = x as u32 / t;
                if tx < terrain.w && is_forest(terrain.get(tx, ty)) {
                    *v = 1.0;
                }
            }
        });
    mask.blur(ctx.m(1.5))
}

/// Darken (and slightly green) painted pixels under forest canopies.
fn shade_under_forest(layer: &mut RgbaImage, forest: &Mask) {
    for_mask_pixels(layer, forest, (0, 0), |_, _, f, px| {
        if px[3] == 0 {
            return;
        }
        let f = smoothstep(0.25, 0.9, f);
        let k = 1.0 - FOREST_SHADE * f;
        let green = 1.0 - 0.08 * f;
        px[0] = (px[0] as f32 * k * green).round() as u8;
        px[1] = (px[1] as f32 * k).round() as u8;
        px[2] = (px[2] as f32 * k * green * green).round() as u8;
    });
}

fn is_grass(n: Nature) -> bool {
    matches!(
        n,
        Nature::ShortGrass | Nature::MiddleGrass | Nature::HighGrass
    )
}

pub struct Roads {
    pub verges: RgbaImage,
    pub roads: RgbaImage,
    pub shading: RgbaImage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Surface {
    Track,
    /// Paths (trampled dirt).
    Dirt,
    Gravel,
    Cobblestone,
    Asphalt,
}

impl Surface {
    const ALL: [Surface; 5] = [
        Surface::Track,
        Surface::Dirt,
        Surface::Gravel,
        Surface::Cobblestone,
        Surface::Asphalt,
    ];

    fn material(&self) -> &'static str {
        match self {
            Surface::Track => "track",
            Surface::Dirt => "dirt",
            Surface::Gravel => "gravel",
            Surface::Cobblestone => "cobblestone",
            Surface::Asphalt => "asphalt",
        }
    }

    fn nature(&self) -> Nature {
        match self {
            Surface::Track | Surface::Dirt => Nature::Dirt,
            Surface::Gravel => Nature::Gravel,
            Surface::Cobblestone | Surface::Asphalt => Nature::Concrete,
        }
    }

    /// Edge roughness, in meters.
    fn edge_m(&self) -> f32 {
        match self {
            Surface::Track => 0.5,
            Surface::Dirt => 0.7,
            Surface::Gravel => 0.4,
            Surface::Cobblestone => 0.2,
            Surface::Asphalt => 0.3,
        }
    }

    /// Minimum tile coverage to set the surface nature.
    fn nature_threshold(&self) -> f32 {
        match self {
            Surface::Track | Surface::Dirt => 0.35,
            _ => 0.4,
        }
    }

    /// Extra painted width on each side of the carriageway, in meters.
    fn border_m(&self) -> f32 {
        match self {
            Surface::Asphalt => 0.5,
            Surface::Track => 0.25,
            _ => 0.0,
        }
    }

    /// Dirt / grass verge along paved roads.
    fn has_verge(&self) -> bool {
        matches!(self, Surface::Asphalt | Surface::Cobblestone)
    }
}

/// (width in meters, surface)
fn road_style(feature: &Feature) -> Option<(f32, Surface)> {
    let highway = feature.tag("highway")?;
    let (width, mut surface) = match highway {
        "motorway" | "trunk" => (12.0, Surface::Asphalt),
        "motorway_link" | "trunk_link" => (7.0, Surface::Asphalt),
        "primary" | "primary_link" => (8.0, Surface::Asphalt),
        "secondary" | "secondary_link" => (7.0, Surface::Asphalt),
        "tertiary" | "tertiary_link" => (6.0, Surface::Asphalt),
        "residential" | "unclassified" | "road" => (5.0, Surface::Asphalt),
        "living_street" => (4.5, Surface::Asphalt),
        "service" => (3.5, Surface::Asphalt),
        "pedestrian" => (4.0, Surface::Cobblestone),
        "track" => (3.0, Surface::Track),
        "footway" | "path" | "cycleway" | "bridleway" | "steps" => (1.4, Surface::Dirt),
        _ => return None,
    };
    if let Some(s) = feature.tag("surface") {
        surface = match s {
            "asphalt" | "paved" | "concrete" | "concrete:plates" | "chipseal" => Surface::Asphalt,
            "paving_stones" | "sett" | "cobblestone" | "unhewn_cobblestone" | "bricks" => {
                Surface::Cobblestone
            }
            "gravel" | "fine_gravel" | "compacted" | "pebblestone" => Surface::Gravel,
            "unpaved" | "dirt" | "ground" | "earth" | "mud" | "sand" | "grass" => {
                if highway == "track" || width >= 2.5 {
                    Surface::Track
                } else {
                    Surface::Dirt
                }
            }
            _ => surface,
        };
    }
    // Footways along streets in towns are usually paved
    if surface == Surface::Dirt && feature.tag("footway") == Some("sidewalk") {
        surface = Surface::Cobblestone;
    }
    let width = feature
        .tag("width")
        .and_then(|w| w.trim_end_matches(" m").parse::<f32>().ok())
        .filter(|w| (0.5..30.0).contains(w))
        .unwrap_or(width);
    Some((width, surface))
}

fn round_stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }
}

/// Offset a polyline by `d` pixels on its left (normal).
fn offset_line(points: &[(f32, f32)], d: f32) -> Vec<(f32, f32)> {
    let n = points.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = points[i.saturating_sub(1)];
        let next = points[(i + 1).min(n - 1)];
        let (dx, dy) = (next.0 - prev.0, next.1 - prev.1);
        let len = dx.hypot(dy).max(1e-3);
        let (nx, ny) = (-dy / len, dx / len);
        out.push((points[i].0 + nx * d, points[i].1 + ny * d));
    }
    out
}

/// Point at distance `min(|to - from| / 4, max)` from `from` toward `to`.
fn toward(from: (f32, f32), to: (f32, f32), max: f32) -> (f32, f32) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = dx.hypot(dy);
    if len < 1e-3 {
        return from;
    }
    let d = (len / 4.0).min(max);
    (from.0 + dx / len * d, from.1 + dy / len * d)
}

/// Round polyline corners (Chaikin corner cutting, cut length limited to `max_cut` pixels so
/// junctions on vertices stay connected). End points are kept; closed lines stay closed.
fn smooth_line(points: &[(f32, f32)], max_cut: f32, iterations: usize) -> Vec<(f32, f32)> {
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(points.len());
    for p in points {
        if pts
            .last()
            .is_none_or(|q: &(f32, f32)| (p.0 - q.0).hypot(p.1 - q.1) > 0.1)
        {
            pts.push(*p);
        }
    }
    let closed = pts.len() > 3 && {
        let (a, b) = (pts[0], pts[pts.len() - 1]);
        (a.0 - b.0).hypot(a.1 - b.1) < 0.5
    };
    for _ in 0..iterations {
        let n = pts.len();
        if n < 3 {
            break;
        }
        let mut out = Vec::with_capacity(n * 2);
        if closed {
            // pts[n - 1] == pts[0]
            for i in 0..n - 1 {
                let prev = if i == 0 { pts[n - 2] } else { pts[i - 1] };
                out.push(toward(pts[i], prev, max_cut));
                out.push(toward(pts[i], pts[i + 1], max_cut));
            }
            out.push(out[0]);
        } else {
            out.push(pts[0]);
            for i in 1..n - 1 {
                out.push(toward(pts[i], pts[i - 1], max_cut));
                out.push(toward(pts[i], pts[i + 1], max_cut));
            }
            out.push(pts[n - 1]);
        }
        pts = out;
    }
    pts
}

/// A texture used as luminance grain only (color comes from the material mean): deviation of
/// the luminance from its mean, in units of its standard deviation, so the grain amplitude does
/// not depend on the texture contrast.
struct Grain<'a> {
    texture: &'a TextureSet,
    mean: f32,
    std: f32,
}

impl<'a> Grain<'a> {
    fn new(texture: &'a TextureSet) -> Self {
        let (mut sum, mut sum2, mut n) = (0.0f64, 0.0f64, 0.0f64);
        for t in &texture.textures {
            for p in t.pixels().step_by(3) {
                let c = [0, 1, 2].map(|i| p.0[i] as f32 * texture.tint[i]);
                let l = luma(c) as f64;
                sum += l;
                sum2 += l * l;
                n += 1.0;
            }
        }
        let n = n.max(1.0);
        let mean = sum / n;
        let std = (sum2 / n - mean * mean).max(0.0).sqrt();
        Self {
            texture,
            mean: mean as f32,
            std: (std as f32).max(1.0),
        }
    }

    /// Normalized luminance deviation at a pixel (about -3..3).
    fn at(&self, x: f32, y: f32) -> f32 {
        let c = self.texture.sample(x, y, 0.5);
        ((luma([c[0], c[1], c[2]]) - self.mean) / self.std).clamp(-3.0, 3.0)
    }
}

/// Per pixel white noise (-0.5..0.5): sharp speckles of gritty surfaces.
#[inline]
fn speck(x: u32, y: u32, salt: u64) -> f32 {
    unit(splitmix(((x as u64) << 32 | y as u64) ^ salt)) - 0.5
}

fn luma(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn scale(c: [f32; 3], f: f32) -> [f32; 3] {
    [c[0] * f, c[1] * f, c[2] * f]
}

/// Edge factor: 0 deep inside a mask, 1 on its border (`inner` = blurred mask).
#[inline]
fn edge_factor(inner: f32) -> f32 {
    1.0 - smoothstep(0.5, 0.97, inner)
}

/// Colors and textures shared by the procedural painters.
struct Palette<'a> {
    asphalt: Grain<'a>,
    asphalt_rgb: [f32; 3],
    track: Grain<'a>,
    track_rgb: [f32; 3],
    dirt: Grain<'a>,
    dirt_rgb: [f32; 3],
    grass: &'a TextureSet,
    grass_rgb: [f32; 3],
}

impl<'a> Palette<'a> {
    fn new(pack: &'a Pack) -> Self {
        let asphalt = pack.material("asphalt");
        let track = pack.material("track");
        let dirt = pack.material("dirt");
        let grass = pack.material("grass");
        Self {
            asphalt_rgb: asphalt.mean_rgb(),
            asphalt: Grain::new(asphalt),
            track_rgb: track.mean_rgb(),
            track: Grain::new(track),
            dirt_rgb: dirt.mean_rgb(),
            dirt: Grain::new(dirt),
            grass_rgb: grass.mean_rgb(),
            grass,
        }
    }

    /// Mean color of dirt verges and dirty road edges.
    fn verge_rgb(&self) -> [f32; 3] {
        scale(mix(self.dirt_rgb, self.grass_rgb, 0.3), 0.82)
    }
}

/// Worn asphalt: large tone variations, darker repaired patches, cracks, dirty darker edges.
fn paint_asphalt(
    layer: &mut RgbaImage,
    mask: &Mask,
    inner: &Mask,
    cracks: &Mask,
    pal: &Palette,
    noise: &NoiseField,
) {
    let base = pal.asphalt_rgb;
    // Dusty crumbling borders
    let edge_rgb = scale(mix(base, pal.track_rgb, 0.45), 0.92);
    for_mask_pixels(layer, mask, (0, 0), |x, y, m, px| {
        let (fx, fy) = (x as f32, y as f32);
        // Fine sharp grain from the texture sampled at half size (no pebble look)
        let grain = pal.asphalt.at(fx, fy) * ASPHALT_GRAIN + speck(x, y, 0xa5) * ASPHALT_SPECK;
        let big = (noise.large_salted(fx, fy, 61) - 0.5) * 0.4;
        let mid = (noise.detail(fx * 0.3 + 311.0, fy * 0.3 - 77.0) - 0.5) * 0.4;
        let fine = (noise.detail(fx * 3.0 - 53.0, fy * 3.0 + 19.0) - 0.5) * 0.24;
        // Repaired patches (darker, sharp borders) and worn lighter areas
        let p = noise.detail(fx * 0.09 + 1500.0, fy * 0.09 - 400.0);
        let patch = smoothstep(0.6, 0.62, p);
        let worn = smoothstep(0.5, 0.7, noise.detail(fx * 0.12 - 800.0, fy * 0.12 + 900.0));
        let crack = cracks.at(x, y);
        // Edges: irregular darker dirty band, jagged at small scale
        let e = edge_factor(inner.at(x, y));
        let jag = noise.detail(fx * 0.6 + 97.0, fy * 0.6 - 31.0) - 0.5
            + (noise.detail(fx * 2.2 - 13.0, fy * 2.2 + 7.0) - 0.5) * 0.5;
        let e = (e + jag * 0.8).clamp(0.0, 1.0);
        let lum =
            1.0 + grain + big + mid + fine - 0.25 * patch + 0.18 * worn - 0.45 * crack - 0.05 * e;
        // Hue drift: bluish grey here, brownish (dust) there
        let hue = (noise.detail(fx * 0.07 - 1200.0, fy * 0.07 + 333.0) - 0.5) * 2.0;
        let tint = [1.0 - 0.05 * hue, 1.0 - 0.01 * hue, 1.0 + 0.08 * hue];
        let mut col = scale(base, lum.max(0.2));
        col = [col[0] * tint[0], col[1] * tint[1], col[2] * tint[2]];
        col = mix(
            col,
            scale(edge_rgb, 1.0 + grain * 1.5 + mid),
            smoothstep(0.5, 0.7, e) * 0.8,
        );
        blend(px, [col[0], col[1], col[2], 255.0], m);
    });
}

/// Compacted dirt tracks (and paths): tone variations, wheel ruts, grass strip in the middle on
/// some tracks, grass invading the irregular edges.
#[allow(clippy::too_many_arguments)]
fn paint_dirt_road(
    layer: &mut RgbaImage,
    mask: &Mask,
    inner: &Mask,
    ruts: &Mask,
    center: &Mask,
    texture: &Grain,
    base: [f32; 3],
    pal: &Palette,
    noise: &NoiseField,
    salt: f32,
    opacity: f32,
) {
    let rut_rgb = scale(mix(base, pal.dirt_rgb, 0.5), 0.62);
    for_mask_pixels(layer, mask, (0, 0), |x, y, m, px| {
        let (fx, fy) = (x as f32, y as f32);
        let grain = texture.at(fx, fy) * DIRT_GRAIN + speck(x, y, 0xd1) * DIRT_SPECK;
        let big = (noise.large_salted(fx, fy, 71 + salt as u32) - 0.5) * 0.4;
        let mid = (noise.detail(fx * 0.25 + salt, fy * 0.25 - 177.0) - 0.5) * 0.35;
        let fine = (noise.detail(fx * 3.0 - 9.0 * salt, fy * 3.0 + 41.0) - 0.5) * 0.14;
        let mut col = scale(base, (1.0 + grain + big + mid + fine).max(0.2));
        // Wheel ruts
        let r = ruts.at(x, y);
        if r > 0.0 {
            let r = r * smoothstep(0.25, 0.5, noise.detail(fx * 0.3 + 300.0, fy * 0.3));
            col = mix(col, scale(rut_rgb, 1.0 + grain + mid), r * 0.65);
        }
        // Grass: middle strip, edges, scattered tufts (sharp borders)
        let g_noise = noise.detail(fx * 0.7 - 400.0 + salt, fy * 0.7 + 600.0)
            + (noise.detail(fx * 2.5 + 77.0, fy * 2.5 - salt) - 0.5) * 0.35;
        let c = center.at(x, y);
        let mut grass = if c > 0.0 {
            c * smoothstep(0.32, 0.4, g_noise)
        } else {
            0.0
        };
        let e = edge_factor(inner.at(x, y));
        let e = (e + (g_noise - 0.5) * 0.9).clamp(0.0, 1.0);
        // Slightly darker dirt toward the edges, then grass
        col = mix(
            col,
            scale(rut_rgb, 1.0 + grain),
            smoothstep(0.3, 0.6, e) * 0.2,
        );
        // Edges: the surrounding ground shows through (irregular grassy border)
        let edge_cut = smoothstep(0.57, 0.62, e);
        grass = grass
            .max(smoothstep(0.83, 0.86, noise.detail(fx * 0.9 + 900.0, fy * 0.9 - salt)) * 0.7);
        if grass > 0.0 {
            let g = pal.grass.sample(fx, fy, 0.5);
            col = mix(col, scale([g[0], g[1], g[2]], 0.85), grass * 0.9);
        }
        blend(
            px,
            [col[0], col[1], col[2], 255.0],
            m * opacity * (1.0 - edge_cut),
        );
    });
}

/// Random thin cracks along an asphalt line: jagged polylines, mostly across the road, some
/// along it, stroked into `canvas`.
fn draw_cracks(canvas: &mut Canvas, line: &RoadLine, px_per_m: f32) {
    let mut h = line.hash ^ 0x5eed_c4ac;
    let mut rnd = || {
        h = splitmix(h);
        unit(h)
    };
    let pts = &line.points;
    let spacing = 5.0 * px_per_m;
    let mut next = rnd() * spacing;
    let mut walked = 0.0;
    for seg in pts.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        if len < 1e-3 {
            continue;
        }
        let (dx, dy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
        while next < walked + len {
            let t = next - walked;
            next += spacing * (0.4 + 1.2 * rnd());
            if rnd() < 0.3 {
                continue;
            }
            let side = (rnd() - 0.5) * line.width * 0.9;
            let start = (a.0 + dx * t - dy * side, a.1 + dy * t + dx * side);
            // Mostly transverse cracks, some longitudinal
            let base = dy.atan2(dx)
                + if rnd() < 0.6 {
                    std::f32::consts::FRAC_PI_2 + (rnd() - 0.5) * 0.9
                } else {
                    (rnd() - 0.5) * 0.4
                };
            // Two arms from the start point (+ an occasional branch)
            for arm in 0..3 {
                if arm == 2 && rnd() < 0.6 {
                    break;
                }
                let dir = match arm {
                    0 => base,
                    1 => base + std::f32::consts::PI,
                    _ => base + (rnd() - 0.5) * 2.5,
                };
                let mut p = start;
                let mut crack = vec![p];
                let n = 2 + (rnd() * 7.0) as usize;
                for _ in 0..n {
                    let angle = dir + (rnd() - 0.5) * 1.0;
                    let l = (0.3 + rnd() * 0.7) * px_per_m;
                    p = (p.0 + angle.cos() * l, p.1 + angle.sin() * l);
                    crack.push(p);
                }
                if let Some(path) = line_path(&crack, (0.0, 0.0)) {
                    canvas.stroke(&path, &round_stroke(0.7 + rnd() * 0.5));
                }
            }
        }
        walked += len;
    }
}

struct RoadLine {
    points: Vec<(f32, f32)>,
    /// Width in pixels.
    width: f32,
    surface: Surface,
    hash: u64,
}

pub fn roads(ctx: &mut Ctx) -> Roads {
    let mut verges = empty_layer(ctx.w, ctx.h);
    let mut roads = empty_layer(ctx.w, ctx.h);
    let mut shading = empty_layer(ctx.w, ctx.h);

    let mut canvases: Vec<Canvas> = Surface::ALL.iter().map(|_| ctx.full_canvas()).collect();
    let mut verge_canvas = ctx.full_canvas();
    let mut ruts_canvas = ctx.full_canvas();
    let mut track_center = ctx.full_canvas();
    let mut cracks = ctx.full_canvas();
    let mut dirt_margin = ctx.full_canvas();
    let mut paved_areas = ctx.full_canvas();
    let mut ballast = ctx.full_canvas();
    let mut sleepers = ctx.full_canvas();
    let mut rails = ctx.full_canvas();
    let factor = ctx.params.roads.width_factor;
    let verge = ctx.params.roads.verge_m;

    let forest = forest_proximity(ctx);
    let mut lines = vec![];
    for feature in &ctx.data.roads {
        if feature.tag("tunnel").is_some_and(|t| t != "no") || feature.tag("indoor") == Some("yes")
        {
            continue;
        }
        if let Some(railway) = feature.tag("railway") {
            let Some(line) = ctx.data.line(&feature.geometry) else {
                continue;
            };
            let line = smooth_line(&line, ctx.m(4.0), 3);
            let Some(path) = line_path(&line, (0.0, 0.0)) else {
                continue;
            };
            let gauge = if railway == "narrow_gauge" {
                1.0
            } else {
                1.435
            };
            ballast.stroke(&path, &round_stroke(ctx.m(gauge + 2.2)));
            let mut stroke = Stroke {
                width: ctx.m(gauge + 1.0),
                line_cap: LineCap::Butt,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            stroke.dash = StrokeDash::new(vec![ctx.m(0.25), ctx.m(0.4)], 0.0);
            sleepers.stroke(&path, &stroke);
            if railway != "disused" {
                for side in [-1.0, 1.0] {
                    let rail = offset_line(&line, side * ctx.m(gauge / 2.0));
                    if let Some(path) = line_path(&rail, (0.0, 0.0)) {
                        rails.stroke(&path, &round_stroke(ctx.m(0.12).max(0.8)));
                    }
                }
            }
            continue;
        }
        if MapData::is_area(&feature.geometry) {
            if feature.tag("highway").is_some() {
                let rings = ctx.data.rings(&feature.geometry);
                if let Some(path) = rings_path(&rings, (0.0, 0.0)) {
                    paved_areas.fill(&path);
                }
            }
            continue;
        }
        let Some((width, surface)) = road_style(feature) else {
            continue;
        };
        let Some(line) = ctx.data.line(&feature.geometry) else {
            continue;
        };
        let width = ctx.m(width * factor);
        let max_cut = (width * 0.6).clamp(3.0, ctx.m(2.5));
        lines.push(RoadLine {
            points: smooth_line(&line, max_cut, 3),
            width,
            surface,
            hash: id_hash(&feature.id, ctx.params.seed),
        });
    }

    for line in &lines {
        let Some(path) = line_path(&line.points, (0.0, 0.0)) else {
            continue;
        };
        let width = line.width;
        let index = Surface::ALL
            .iter()
            .position(|s| *s == line.surface)
            .unwrap_or(0);
        // Painted a bit wider than the carriageway: dirty worn borders
        canvases[index].stroke(
            &path,
            &round_stroke(width + 2.0 * ctx.m(line.surface.border_m())),
        );
        if line.surface == Surface::Asphalt {
            draw_cracks(&mut cracks, line, ctx.m(1.0));
        }
        if matches!(line.surface, Surface::Track | Surface::Dirt) {
            let margin = line.surface.border_m() + DIRT_MARGIN_M;
            dirt_margin.stroke(&path, &round_stroke(width + 2.0 * ctx.m(margin)));
        }
        if line.surface.has_verge() && verge > 0.0 {
            verge_canvas.stroke(
                &path,
                &round_stroke(width + 2.0 * ctx.m(line.surface.border_m() + verge)),
            );
        }
        if line.surface == Surface::Track && ctx.params.roads.ruts {
            // Wheel ruts ~1.5 m apart (closer on narrow tracks)
            let half = ctx.m(0.75).min(width * 0.3);
            for side in [-1.0, 1.0] {
                let rut = offset_line(&line.points, side * half);
                if let Some(path) = line_path(&rut, (0.0, 0.0)) {
                    ruts_canvas.stroke(&path, &round_stroke(ctx.m(0.25)));
                }
            }
            // Grass strip between ruts on some tracks
            let strip_ratio = if width <= ctx.m(5.0) { 0.6 } else { 0.3 };
            if unit(line.hash) < strip_ratio {
                track_center.stroke(&path, &round_stroke(half * 0.9));
            }
        }
    }

    let pal = Palette::new(ctx.pack);

    // Verges: irregular dirt / worn grass band along paved roads
    let verge_mask = verge_canvas.mask();
    let mut paved_roads = Mask::new(ctx.w, ctx.h);
    for surface in [Surface::Asphalt, Surface::Cobblestone] {
        let index = Surface::ALL.iter().position(|s| *s == surface).unwrap_or(0);
        paved_roads.union(&canvases[index].mask());
    }
    if !verge_mask.is_empty() {
        let mut mask = verge_mask.roughen(ctx.m(verge.max(0.4) * 1.5), &ctx.noise, 41.0);
        mask.subtract(&paved_roads);
        let noise = &ctx.noise;
        // Patchy: dirt here, worn grass there
        mask.data
            .iter_mut()
            .enumerate()
            .filter(|(_, v)| **v > 0.0)
            .for_each(|(i, v)| {
                let (x, y) = ((i as u32 % ctx.w) as f32, (i as u32 / ctx.w) as f32);
                *v *= 0.25 + 0.75 * smoothstep(0.35, 0.6, noise.detail(x * 0.5 + 123.0, y * 0.5));
            });
        let rgb = pal.verge_rgb();
        let dirt = &pal.dirt;
        for_mask_pixels(&mut verges, &mask, (0, 0), |x, y, m, px| {
            let (fx, fy) = (x as f32, y as f32);
            let grain = dirt.at(fx, fy) * DIRT_GRAIN;
            let mid = (noise.detail(fx * 0.3 - 51.0, fy * 0.3 + 13.0) - 0.5) * 0.3;
            let col = scale(rgb, 1.0 + grain + mid);
            blend(px, [col[0], col[1], col[2], 255.0], m * 0.85);
        });
        ctx.terrain
            .apply_mask_with(&mask, (0, 0), 0.55, |n| is_grass(n).then_some(Nature::Dirt));
    }

    // Railways
    let ballast_mask = ballast.mask();
    let mut all_roads = Mask::new(ctx.w, ctx.h);
    // Raised surfaces (relief shading): not dirt tracks and paths
    let mut raised = Mask::new(ctx.w, ctx.h);
    if !ballast_mask.is_empty() {
        let mask = ballast_mask.roughen(ctx.m(0.4), &ctx.noise, 47.0);
        paint_texture(
            &mut roads,
            &mask,
            (0, 0),
            ctx.pack.material("ballast"),
            TexTransform::identity(),
            &ctx.noise,
            49,
            0.4,
        );
        paint_color(&mut roads, &sleepers.mask(), (0, 0), [84, 62, 44, 235]);
        let rails_mask = rails.mask();
        let rails_shadow = rails_mask.shifted(1, 1);
        paint_color(&mut roads, &rails_shadow, (0, 0), [0, 0, 0, 120]);
        paint_color(&mut roads, &rails_mask, (0, 0), [150, 145, 140, 255]);
        ctx.terrain.apply_mask(&mask, (0, 0), 0.5, Nature::Gravel);
        all_roads.union(&mask);
        raised.union(&mask);
    }

    // Paved areas (squares, pedestrian areas)
    let paved = paved_areas.mask();
    if !paved.is_empty() {
        paint_texture(
            &mut roads,
            &paved,
            (0, 0),
            ctx.pack.material("paved_area"),
            TexTransform::identity(),
            &ctx.noise,
            51,
            0.4,
        );
        ctx.terrain
            .apply_mask(&paved, (0, 0), 0.5, Nature::Concrete);
        all_roads.union(&paved);
        raised.union(&paved);
    }

    // Road surfaces, from tracks to main roads (main roads drawn over)
    let ruts_mask = ruts_canvas.mask();
    let center_mask = track_center.mask();
    for (surface, canvas) in Surface::ALL.iter().zip(&canvases) {
        let mask = canvas.mask();
        if mask.is_empty() {
            continue;
        }
        let salt = *surface as u8 as f32 * 7.0;
        let mask = mask.roughen(ctx.m(surface.edge_m()), &ctx.noise, salt);
        match surface {
            Surface::Asphalt => {
                let inner = mask.blur(ctx.m(0.6));
                let mut cracks = cracks.mask();
                cracks.intersect(&inner);
                cracks.map(|v| v * 0.8);
                paint_asphalt(&mut roads, &mask, &inner, &cracks, &pal, &ctx.noise);
            }
            Surface::Track => {
                let inner = mask.blur(ctx.m(0.35));
                let mut ruts = ruts_mask.clone();
                ruts.intersect(&mask);
                let mut center = center_mask.roughen(ctx.m(0.5), &ctx.noise, 3.0);
                center.intersect(&mask);
                paint_dirt_road(
                    &mut roads,
                    &mask,
                    &inner,
                    &ruts,
                    &center,
                    &pal.track,
                    pal.track_rgb,
                    &pal,
                    &ctx.noise,
                    salt,
                    1.0,
                );
            }
            Surface::Dirt => {
                let inner = mask.blur(ctx.m(0.3));
                let empty = Mask::new(ctx.w, ctx.h);
                // Trampled paths: a bit darker than tracks, soft
                let base = mix(pal.track_rgb, pal.dirt_rgb, 0.5);
                paint_dirt_road(
                    &mut roads,
                    &mask,
                    &inner,
                    &empty,
                    &empty,
                    &pal.dirt,
                    scale(base, 0.92),
                    &pal,
                    &ctx.noise,
                    salt,
                    0.9,
                );
            }
            _ => {
                paint_texture(
                    &mut roads,
                    &mask,
                    (0, 0),
                    ctx.pack.material(surface.material()),
                    TexTransform::identity(),
                    &ctx.noise,
                    53 + *surface as u32,
                    ctx.params.ground.variation_strength,
                );
            }
        }
        ctx.terrain
            .apply_mask(&mask, (0, 0), surface.nature_threshold(), surface.nature());
        all_roads.union(&mask);
        if !matches!(surface, Surface::Track | Surface::Dirt) {
            raised.union(&mask);
        }
    }

    let margin = dirt_margin.mask();
    if !margin.is_empty() {
        let margin = margin.roughen(ctx.m(0.8), &ctx.noise, 29.0);
        ctx.terrain.apply_mask_with(&margin, (0, 0), 0.5, |n| {
            is_grass(n).then_some(Nature::Dirt)
        });
    }

    if !all_roads.is_empty() {
        // Subtle: roads are barely raised (strong relief outlines them with a dark halo)
        let relief = raised.relief(ctx.m(0.3));
        paint_relief(
            &mut shading,
            &relief,
            ctx.params.roads.shading * RELIEF_FACTOR,
        );
        ctx.occupy(&all_roads, (0, 0));
    }
    if !forest.is_empty() {
        shade_under_forest(&mut roads, &forest);
        shade_under_forest(&mut verges, &forest);
    }

    Roads {
        verges,
        roads,
        shading,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_line_keeps_ends_and_closure() {
        let open = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
        let s = smooth_line(&open, 2.0, 3);
        assert_eq!(s.first(), Some(&(0.0, 0.0)));
        assert_eq!(s.last(), Some(&(10.0, 10.0)));
        assert!(s.len() > open.len());
        // Corner cut limited by max_cut
        assert!(s.iter().all(|p| (p.0 - 10.0).hypot(p.1) > 0.5));
        let closed = [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
            (0.0, 0.0),
        ];
        let s = smooth_line(&closed, 2.0, 2);
        assert_eq!(s.first(), s.last());
    }
}
