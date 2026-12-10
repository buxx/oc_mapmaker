//! Buildings: roofs, shadows, interiors, natures and interior zones. Also flags placement.
//!
//! The look is tuned against the hand made Dieppe map (`maps/dieppe`): gabled roofs with light
//! gable end walls and a ridge line, faces shaded by the top left sun, dormers, long soft shadows
//! toward the bottom right, schematic interiors and one tile thick terrain walls.

use image::RgbaImage;
use osm_extractor::feature::Feature;
use tiny_skia::{LineJoin, Stroke};

use super::Ctx;
use crate::{
    data::{bounds, id_hash, point_in_ring, ring_area, rings_path, splitmix, unit},
    params::TILE_SIZE,
    raster::{
        Canvas, Mask, NoiseField, TexTransform, TextureSet, blend, empty_layer, for_mask_pixels,
        paint_color,
    },
    terrain::Nature,
};

/// Roofs and interiors are drawn this far (m) inside footprints (outlines are drawn around the
/// walls, roofs and floors of the hand made maps are a bit smaller).
const ROOF_INSET_M: f32 = 0.5;
/// A terrain tile belongs to a building when its center is at least this far (m) inside.
const TILE_INSIDE_M: f32 = 0.4;
/// Terrain doors (two, on facing walls): wall tiles closer than this (m) to door points, which
/// are this far (m) inside the footprint (on the walls tiles).
const DOOR_RADIUS_M: f32 = 1.1;
const DOOR_INWARD_M: f32 = 0.9;
/// A building mostly (this fraction of its area) inside a bigger one is part of it.
const MERGE_INSIDE: f32 = 0.5;
/// Roof faces brightness: 1 + FACE_CONTRAST * (face direction . sun direction).
const FACE_CONTRAST: f32 = 0.32;
/// Ridge line half width (m).
const RIDGE_M: f32 = 0.3;
/// Tops of the gable end walls, at both ends of gabled roofs.
const GABLE_M: f32 = 0.6;
const GABLE_RGB: [f32; 3] = [178.0, 170.0, 140.0];
/// Eaves outline.
const EAVES_WIDTH_PX: f32 = 1.0;
const EAVES_RGBA: [u8; 4] = [22, 20, 16, 110];
/// Probability of dormers on pitched roofs of long (m) buildings with 2+ levels.
const DORMER_PROBABILITY: f32 = 0.85;
const DORMER_MIN_LENGTH_M: f32 = 28.0;
/// Building shadows: length multiplier over `shadows.length_factor`, opacity multiplier over
/// `shadows.building_opacity`, fading toward the shadow end, and blur radius (m). Painted
/// shadows of the hand made maps are long and light.
const SHADOW_LENGTH_SCALE: f32 = 3.4;
const SHADOW_OPACITY_SCALE: f32 = 0.5;
const SHADOW_FADE: f32 = 0.25;
const SHADOW_BLUR_M: f32 = 1.0;
/// Interiors (schematic floors and walls, like the hand made maps).
const FLOOR_RGB: [f32; 3] = [198.0, 118.0, 48.0];
const WALL_RGB: [f32; 3] = [109.0, 75.0, 45.0];
const CONCRETE_FLOOR_RGB: [f32; 3] = [156.0, 156.0, 154.0];
const CONCRETE_WALL_RGB: [f32; 3] = [82.0, 82.0, 76.0];
/// Direction toward the sun (top left).
const SUN: (f32, f32) = (
    -std::f32::consts::FRAC_1_SQRT_2,
    -std::f32::consts::FRAC_1_SQRT_2,
);

/// A generated building (pixels coordinates).
#[derive(Debug, Clone)]
pub struct Building {
    pub id: String,
    /// Footprint, clamped to map, without closing point.
    pub ring: Vec<(f32, f32)>,
    pub center: (f32, f32),
    pub height_m: f32,
}

pub struct Buildings {
    pub roofs: RgbaImage,
    pub shadows: RgbaImage,
    pub interiors: RgbaImage,
    pub buildings: Vec<Building>,
}

/// Oriented minimum bounding rectangle: (angle of main axis, center, half length, half width).
fn oriented_box(ring: &[(f32, f32)]) -> (f32, (f32, f32), f32, f32) {
    let mut best = (f32::MAX, 0.0, (0.0, 0.0), 0.0, 0.0);
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        if dx.hypot(dy) < 0.5 {
            continue;
        }
        let angle = dy.atan2(dx);
        let (c, s) = (angle.cos(), angle.sin());
        let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for (x, y) in ring {
            let u = x * c + y * s;
            let v = -x * s + y * c;
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(v);
            v1 = v1.max(v);
        }
        let area = (u1 - u0) * (v1 - v0);
        if area < best.0 {
            let (cu, cv) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
            let center = (cu * c - cv * s, cu * s + cv * c);
            let (hl, hw, angle) = if u1 - u0 >= v1 - v0 {
                ((u1 - u0) / 2.0, (v1 - v0) / 2.0, angle)
            } else {
                (
                    (v1 - v0) / 2.0,
                    (u1 - u0) / 2.0,
                    angle + std::f32::consts::FRAC_PI_2,
                )
            };
            best = (area, angle, center, hl, hw);
        }
    }
    (best.1, best.2, best.3, best.4)
}

fn height_m(feature: &Feature, ctx: &Ctx) -> f32 {
    if let Some(h) = feature
        .tag("height")
        .and_then(|h| h.trim_end_matches(" m").parse::<f32>().ok())
    {
        return h.clamp(2.0, 60.0);
    }
    let levels = feature
        .tag("building:levels")
        .and_then(|l| l.parse::<f32>().ok())
        .unwrap_or(match feature.tag("building") {
            Some("garage" | "garages" | "shed" | "hut" | "cabin" | "carport" | "roof") => 1.0,
            Some("church" | "cathedral" | "chapel") => 4.0,
            _ => ctx.params.buildings.default_levels,
        });
    levels.clamp(1.0, 20.0) * ctx.params.buildings.level_height_m + 1.5
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RoofShape {
    Flat,
    Gabled,
    Hipped,
}

fn is_bunker(feature: &Feature) -> bool {
    feature.tag("building") == Some("bunker") || feature.tag("military") == Some("bunker")
}

/// Roof shape from tags, or guessed from the building type, area and elongation.
fn roof_shape(feature: &Feature, area_m2: f32, elongation: f32) -> RoofShape {
    match feature.tag("roof:shape") {
        Some("flat") => return RoofShape::Flat,
        Some("hipped" | "half-hipped" | "pyramidal" | "mansard" | "dome" | "round" | "onion") => {
            return RoofShape::Hipped;
        }
        Some(_) => return RoofShape::Gabled,
        None => {}
    }
    let flat = is_bunker(feature)
        || matches!(
            feature.tag("building"),
            Some("industrial" | "commercial" | "retail" | "warehouse" | "supermarket" | "office")
        ) && area_m2 > 300.0
        || area_m2 > 1500.0;
    if flat {
        RoofShape::Flat
    } else if elongation > 1.25 {
        RoofShape::Gabled
    } else {
        RoofShape::Hipped
    }
}

/// Doors: middle of the longest edge and of the facing edge, moved `inward` (pixels) toward
/// the walls tiles.
fn door_points(ring: &[(f32, f32)], inward: f32) -> Vec<(f32, f32)> {
    /// Edge: length, middle, unit direction.
    type Edge = (f32, (f32, f32), (f32, f32));
    let n = ring.len();
    let edges: Vec<Edge> = (0..n)
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-6);
            let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            (len, middle, ((b.0 - a.0) / len, (b.1 - a.1) / len))
        })
        .collect();
    let door = |(_, m, d): Edge| {
        // Inward normal: the one pointing inside the ring
        let normal = (-d.1, d.0);
        let probe = (m.0 + normal.0 * 0.5, m.1 + normal.1 * 0.5);
        let sign = if point_in_ring(probe, ring) {
            1.0
        } else {
            -1.0
        };
        (
            m.0 + normal.0 * sign * inward,
            m.1 + normal.1 * sign * inward,
        )
    };
    let Some(&longest) = edges.iter().max_by(|a, b| a.0.total_cmp(&b.0)) else {
        return vec![];
    };
    let mut doors = vec![door(longest)];
    let distance = |e: &Edge| (e.1.0 - longest.1.0).hypot(e.1.1 - longest.1.1);
    if let Some(&facing) = edges
        .iter()
        .filter(|e| e.0 >= longest.0 * 0.5)
        .max_by(|a, b| distance(a).total_cmp(&distance(b)))
        // Second door only when the facing edge is far enough from the first one
        .filter(|e| distance(e) > longest.0 * 0.3)
    {
        doors.push(door(facing));
    }
    doors
}

/// Distance from `p` to the ring outline, positive inside.
fn signed_distance(p: (f32, f32), ring: &[(f32, f32)]) -> f32 {
    let mut d2 = f32::MAX;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
        let (ex, ey) = (p.0 - a.0 - t * dx, p.1 - a.1 - t * dy);
        d2 = d2.min(ex * ex + ey * ey);
    }
    let d = d2.sqrt();
    if point_in_ring(p, ring) { d } else { -d }
}

/// Distance inside the union of rings (negative outside).
fn union_distance(p: (f32, f32), rings: &[Vec<(f32, f32)>]) -> f32 {
    rings
        .iter()
        .map(|r| signed_distance(p, r))
        .fold(f32::MIN, f32::max)
}

/// Ring shrunk by `d` pixels (edges moved inward, consecutive edges intersected).
fn inset_ring(ring: &[(f32, f32)], d: f32) -> Vec<(f32, f32)> {
    let n = ring.len();
    let mut area2 = 0.0;
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        area2 += a.0 * b.1 - b.0 * a.1;
    }
    let sign = if area2 > 0.0 { 1.0 } else { -1.0 };
    // Offset edges: (point, direction)
    let edges: Vec<((f32, f32), (f32, f32))> = (0..n)
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = dx.hypot(dy).max(1e-6);
            let normal = (-dy / len * sign, dx / len * sign);
            ((a.0 + normal.0 * d, a.1 + normal.1 * d), (dx, dy))
        })
        .collect();
    let out: Vec<(f32, f32)> = (0..n)
        .map(|i| {
            let ((p1, d1), (p2, d2)) = (edges[(i + n - 1) % n], edges[i]);
            let den = d1.0 * d2.1 - d1.1 * d2.0;
            let corner = if den.abs() < 1e-6 {
                p2
            } else {
                let t = ((p2.0 - p1.0) * d2.1 - (p2.1 - p1.1) * d2.0) / den;
                (p1.0 + d1.0 * t, p1.1 + d1.1 * t)
            };
            // Sharp corners: keep close to the original point
            if (corner.0 - ring[i].0).hypot(corner.1 - ring[i].1) > d * 4.0 {
                p2
            } else {
                corner
            }
        })
        .collect();
    if ring_area(&out) < ring_area(ring) * 0.3 {
        ring.to_vec()
    } else {
        out
    }
}

/// Fraction of the area of ring `a` inside ring `b` (sampled).
fn inside_fraction(a: &[(f32, f32)], b: &[(f32, f32)]) -> f32 {
    let (x0, y0, x1, y1) = bounds(&[a.to_vec()]);
    let (bx0, by0, bx1, by1) = bounds(&[b.to_vec()]);
    if x1 < bx0 || bx1 < x0 || y1 < by0 || by1 < y0 {
        return 0.0;
    }
    let step = ((x1 - x0).max(y1 - y0) / 24.0).max(0.5);
    let (mut total, mut inside) = (0u32, 0u32);
    let mut y = y0 + step / 2.0;
    while y < y1 {
        let mut x = x0 + step / 2.0;
        while x < x1 {
            if point_in_ring((x, y), a) {
                total += 1;
                if point_in_ring((x, y), b) {
                    inside += 1;
                }
            }
            x += step;
        }
        y += step;
    }
    if total == 0 {
        0.0
    } else {
        inside as f32 / total as f32
    }
}

/// One roof texture of a material, avoiding small (out of scale, big shingles) textures.
fn roof_texture<'a>(ctx: &'a Ctx, material: &str, hash: u64) -> &'a TextureSet {
    (0..8)
        .map(|k| ctx.pack.single(material, hash.wrapping_add(k)))
        .find(|t| t.textures.first().is_none_or(|i| i.width() >= 100))
        .unwrap_or_else(|| ctx.pack.single(material, hash))
}

/// Per pixel white noise (0..1).
fn pixel_noise(x: u32, y: u32, salt: u64) -> f32 {
    unit(splitmix(((x as u64) << 32 | y as u64) ^ salt))
}

/// Roof geometry of one building (pixels): ridge axis and inset half sizes.
struct Roof<'a> {
    shape: RoofShape,
    center: (f32, f32),
    cos: f32,
    sin: f32,
    half_len: f32,
    half_width: f32,
    texture: Option<&'a TextureSet>,
    transform: TexTransform,
    tint: f32,
    slate: bool,
    bunker: bool,
    /// Dormers positions along the ridge (from center).
    dormers: Vec<f32>,
    dormer_len: f32,
    dormer_half: f32,
    ridge: f32,
    gable: f32,
    rings: Vec<Vec<(f32, f32)>>,
    salt: u64,
}

impl Roof<'_> {
    /// Roof color (RGBA) at pixel (x, y).
    fn color(&self, x: u32, y: u32, noise: &NoiseField) -> [f32; 4] {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        let (dx, dy) = (fx - self.center.0, fy - self.center.1);
        let (ac, as_) = (self.cos, self.sin);
        let s = dx * ac + dy * as_; // along ridge
        let t = -dx * as_ + dy * ac; // across ridge
        // Weathering: soft blotches and grain
        let blotch = noise.detail(fx * 0.4 + (self.salt % 997) as f32, fy * 0.4);
        let grain = pixel_noise(x, y, self.salt);
        let weather = 1.0 + 0.26 * (blotch - 0.5) + 0.06 * (grain - 0.5);
        if self.shape == RoofShape::Flat {
            return self.flat_color(fx, fy, s, t, weather, grain);
        }
        let side_n = (-as_ * t.signum(), ac * t.signum());
        let hip = (self.half_len - self.half_width).max(0.0);
        let end_face = self.shape == RoofShape::Hipped && s.abs() - hip > t.abs();
        let mut normal = if end_face {
            (ac * s.signum(), as_ * s.signum())
        } else {
            side_n
        };
        let mut contrast = FACE_CONTRAST;
        let mut dormer = false;
        if !end_face {
            let q = self.half_width - t.abs(); // from the eaves
            for sk in &self.dormers {
                let r = s - sk;
                let taper = ((self.dormer_len - q) / (self.dormer_len * 0.9)).clamp(0.0, 1.0);
                if q < self.dormer_len && r.abs() < self.dormer_half * taper {
                    let rs = if r >= 0.0 { 1.0 } else { -1.0 };
                    normal = (
                        ac * rs * 0.9 + side_n.0 * 0.35,
                        as_ * rs * 0.9 + side_n.1 * 0.35,
                    );
                    contrast = FACE_CONTRAST * 2.0;
                    dormer = true;
                    break;
                }
            }
        }
        let facing = normal.0 * SUN.0 + normal.1 * SUN.1;
        if self.shape == RoofShape::Gabled
            && s.abs() > self.half_len - self.gable
            && union_distance((fx, fy), &self.rings) < self.gable * 1.6
        {
            // Gable end wall top
            let b = (1.0 + 0.2 * facing) * weather;
            return [GABLE_RGB[0] * b, GABLE_RGB[1] * b, GABLE_RGB[2] * b, 255.0];
        }
        let (u, v) = self.transform.apply(fx, fy);
        // Tiles rows parallel to the eaves of each face
        let (u, v) = if end_face { (v, u) } else { (u, v) };
        let mut color = match self.texture {
            Some(texture) => texture.sample(u, v, 0.5),
            None => [110.0, 110.0, 108.0, 255.0],
        };
        let mut b = (1.0 + contrast * facing) * weather * self.tint;
        let mut shift = [1.0, 1.0, 1.0];
        let on_ridge = !dormer
            && t.abs() < self.ridge
            && (self.shape == RoofShape::Gabled || s.abs() < hip + self.ridge);
        if on_ridge {
            // Ridge tiles: neutral lighting, a bit darker (slate ridges are zinc/lead grey)
            b = if self.slate { 0.78 } else { 0.88 } * weather * self.tint;
            if self.slate {
                shift = [0.9, 1.05, 1.08];
            }
        } else if self.shape == RoofShape::Hipped
            && !dormer
            && ((s.abs() - hip) - t.abs()).abs() < self.ridge
        {
            // Hip lines
            b *= 0.92;
        }
        for (c, k) in color.iter_mut().take(3).zip(shift) {
            *c = (*c * b * k).clamp(0.0, 255.0);
        }
        color[3] = 255.0;
        color
    }

    fn flat_color(&self, fx: f32, fy: f32, s: f32, t: f32, weather: f32, grain: f32) -> [f32; 4] {
        let edge = union_distance((fx, fy), &self.rings);
        let rgb = if self.bunker {
            // Concrete slab: light rim, darker roof, central block
            let core = self.half_len.min(self.half_width) * 0.5;
            let k = (s.abs()).max(t.abs());
            let rgb = if edge < 2.0 {
                [158.0, 158.0, 151.0]
            } else if k < core - 1.5 {
                [158.0, 158.0, 152.0]
            } else if k < core {
                [175.0, 175.0, 168.0]
            } else {
                [68.0, 68.0, 64.0]
            };
            let b = weather * (0.94 + 0.12 * grain);
            rgb.map(|c| c * b)
        } else {
            let base = self.texture.map_or([105.0, 105.0, 100.0, 255.0], |tex| {
                let (u, v) = self.transform.apply(fx, fy);
                tex.sample(u, v, 0.5)
            });
            let parapet = if edge < 2.0 { 1.25 } else { 0.92 };
            let b = parapet * weather * self.tint;
            [base[0] * b, base[1] * b, base[2] * b]
        };
        [
            rgb[0].clamp(0.0, 255.0),
            rgb[1].clamp(0.0, 255.0),
            rgb[2].clamp(0.0, 255.0),
            255.0,
        ]
    }
}

/// Drop shadow of a mask swept toward the bottom right over `len` pixels (on each axis),
/// fading toward its end.
fn fading_shadow(mask: &Mask, len: f32) -> Mask {
    let steps = len.ceil().max(1.0) as i64;
    let mut out = mask.clone();
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let k = 1.0 - SHADOW_FADE * t;
        let d = (len * t).round() as i64;
        for y in d..mask.h as i64 {
            for x in d..mask.w as i64 {
                let v = mask.at((x - d) as u32, (y - d) as u32) * k;
                let o = &mut out.data[(y * mask.w as i64 + x) as usize];
                *o = o.max(v);
            }
        }
    }
    out
}

/// A building footprint ring before merging.
struct Part<'a> {
    feature: &'a Feature,
    ring: Vec<(f32, f32)>,
    area: f32,
}

/// Remove duplicated and almost collinear points.
fn simplify(ring: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut points: Vec<(f32, f32)> = vec![];
    for p in ring {
        if points
            .last()
            .is_none_or(|l| (l.0 - p.0).hypot(l.1 - p.1) > 0.5)
        {
            points.push(*p);
        }
    }
    if points.len() > 1 && {
        let (f, l) = (points[0], points[points.len() - 1]);
        (f.0 - l.0).hypot(f.1 - l.1) <= 0.5
    } {
        points.pop();
    }
    let mut changed = true;
    while changed && points.len() > 3 {
        changed = false;
        for i in 0..points.len() {
            let n = points.len();
            let (a, b, c) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
            let cross = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
            let base = (c.0 - a.0).hypot(c.1 - a.1).max(1e-3);
            if (cross / base).abs() < 0.3 {
                points.remove(i);
                changed = true;
                break;
            }
        }
    }
    points
}

/// Parse an OSM colour (`#rrggbb`, `#rgb` or a common name) to RGB.
pub fn parse_colour(value: &str) -> Option<[f32; 3]> {
    let v = value.trim().to_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        let hex: String = if hex.len() == 3 {
            hex.chars().flat_map(|c| [c, c]).collect()
        } else {
            hex.to_string()
        };
        if hex.len() != 6 {
            return None;
        }
        let c = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok().map(f32::from);
        return Some([c(0)?, c(2)?, c(4)?]);
    }
    let rgb: [u8; 3] = match v.as_str() {
        "red" => [150, 60, 45],
        "darkred" | "maroon" => [110, 45, 35],
        "brown" => [120, 75, 50],
        "orange" => [180, 100, 60],
        "grey" | "gray" => [110, 110, 110],
        "darkgrey" | "darkgray" | "darkslategray" | "darkslategrey" => [65, 68, 72],
        "lightgrey" | "lightgray" | "silver" => [170, 170, 170],
        "black" => [40, 40, 42],
        "white" => [220, 220, 215],
        "beige" => [200, 185, 150],
        "green" => [80, 110, 70],
        "blue" => [70, 85, 120],
        _ => return None,
    };
    Some(rgb.map(f32::from))
}

pub fn buildings(ctx: &mut Ctx) -> Buildings {
    let mut roofs = empty_layer(ctx.w, ctx.h);
    let mut interiors = empty_layer(ctx.w, ctx.h);
    let mut shadow_mask = Mask::new(ctx.w, ctx.h);
    let mut footprint = Mask::new(ctx.w, ctx.h);
    let mut result = vec![];
    let ppm2 = ctx.m(1.0) * ctx.m(1.0);
    let wall_px = ctx.m(ctx.params.buildings.wall_m);
    let inset = ctx.m(ROOF_INSET_M);
    let (tw, th) = (ctx.terrain.w as i64, ctx.terrain.h as i64);
    // Terrain: distance of tiles centers inside buildings (max over buildings), doors
    let mut tile_inside = vec![f32::MIN; (tw * th) as usize];
    let mut doors: Vec<(f32, f32)> = vec![];
    // Bunkers footprints: concrete walls
    let mut bunker_rings: Vec<Vec<(f32, f32)>> = vec![];

    // Footprints, biggest first; parts mostly inside a bigger building are merged into it
    let mut parts: Vec<Part> = vec![];
    for feature in ctx.data.buildings.iter() {
        if matches!(feature.tag("building"), Some("roof" | "construction"))
            || feature.tag("location") == Some("underground")
        {
            continue;
        }
        for ring in ctx.data.outer_rings(&feature.geometry) {
            let ring = simplify(&ring);
            if ring.len() < 3 {
                continue;
            }
            let area = ring_area(&ring);
            if area / ppm2 >= ctx.params.buildings.min_area_m2 {
                parts.push(Part {
                    feature,
                    ring,
                    area,
                });
            }
        }
    }
    parts.sort_by(|a, b| b.area.total_cmp(&a.area));
    let mut groups: Vec<Vec<usize>> = vec![];
    for i in 0..parts.len() {
        match groups
            .iter()
            .position(|g| inside_fraction(&parts[i].ring, &parts[g[0]].ring) >= MERGE_INSIDE)
        {
            Some(k) => groups[k].push(i),
            None => groups.push(vec![i]),
        }
    }

    for group in &groups {
        let primary = &parts[group[0]];
        let feature = primary.feature;
        let ring = &primary.ring;
        let rings: Vec<Vec<(f32, f32)>> = group.iter().map(|&i| parts[i].ring.clone()).collect();
        // Roof and interior of the main part (merged parts only add terrain walls)
        let roof_rings = vec![inset_ring(ring, inset)];
        let area_m2 = primary.area / ppm2;
        let height = height_m(feature, ctx);
        let shadow_len = ctx.m(height * ctx.params.shadows.length_factor * SHADOW_LENGTH_SCALE)
            / std::f32::consts::SQRT_2;
        let Some((mask, origin)) = ctx.area_mask(&roof_rings, shadow_len + 4.0) else {
            continue;
        };
        let hash = id_hash(&feature.id, ctx.params.seed);
        let (angle, center, half_len, half_width) = oriented_box(ring);
        let shape = roof_shape(feature, area_m2, half_len / half_width.max(1e-3));
        let bunker = is_bunker(feature);
        if bunker {
            bunker_rings.push(ring.to_vec());
        }

        // Shadow (prism swept toward bottom right)
        let shadow = fading_shadow(&mask, shadow_len);
        for y in 0..shadow.h {
            for x in 0..shadow.w {
                let (gx, gy) = (x as i64 + origin.0, y as i64 + origin.1);
                if gx < ctx.w as i64 && gy < ctx.h as i64 {
                    let i = (gy as u32 * ctx.w + gx as u32) as usize;
                    shadow_mask.data[i] = shadow_mask.data[i].max(shadow.at(x, y));
                    footprint.data[i] = footprint.data[i].max(mask.at(x, y));
                }
            }
        }

        // Roof
        let roof_material = match feature.tag("roof:material") {
            Some("roof_tiles" | "tiles" | "tile" | "clay") => "roof_tiles",
            Some("slate" | "stone") => "roof_slate",
            // Unknown: slate or tiles at random when the climate defines both (each has
            // its own tint), else the generic roof material
            _ if ctx.pack.has("roof_tiles") && ctx.pack.has("roof_slate") => {
                if unit(splitmix(hash ^ 0x5157)) < 0.5 {
                    "roof_tiles"
                } else {
                    "roof_slate"
                }
            }
            _ => "roof",
        };
        let colour = feature.tag("roof:colour").and_then(parse_colour).map(|c| {
            if roof_material == "roof_slate" {
                // Slates are warm greys: tame tags hues (often measured on photos)
                let l = (c[0] + c[1]) / 2.0;
                [(c[0] + l) / 2.0, (c[1] + l) / 2.0, (c[2] + l * 0.93) / 2.0]
            } else {
                c
            }
        });
        let texture = roof_texture(ctx, roof_material, hash);
        let recolored = colour.map(|target| texture.recolored(target, 0.9));
        let texture = recolored.as_ref().unwrap_or(texture);
        let (hl, hw) = ((half_len - inset).max(1.0), (half_width - inset).max(1.0));
        let levels = feature
            .tag("building:levels")
            .and_then(|l| l.parse::<f32>().ok())
            .unwrap_or(ctx.params.buildings.default_levels);
        let dormer_half = ctx.m(3.2).min(hl * 0.2);
        let dormers = if shape != RoofShape::Flat
            && levels >= 2.0
            && half_len * 2.0 >= ctx.m(DORMER_MIN_LENGTH_M)
            && hw > ctx.m(3.0)
            && unit(hash >> 12) < DORMER_PROBABILITY
        {
            // Half length of the side faces (between hips or gable walls)
            let side = if shape == RoofShape::Hipped {
                (hl - hw).max(0.0)
            } else {
                hl - ctx.m(GABLE_M)
            };
            let span = side * 0.85;
            // About one dormer per 14 m, without overlaps
            let n = (hl * 2.0 / ctx.m(14.0))
                .round()
                .min((span * 2.0 / (dormer_half * 3.0)).floor() + 1.0)
                .clamp(1.0, 4.0) as usize;
            (0..n)
                .map(|k| ((k as f32 + 0.5) / n as f32 - 0.5) * 2.0 * span)
                .collect()
        } else {
            vec![]
        };
        let roof = Roof {
            shape,
            center,
            cos: angle.cos(),
            sin: angle.sin(),
            half_len: hl,
            half_width: hw,
            texture: (!bunker).then_some(texture),
            transform: TexTransform::new(angle, unit(hash >> 8) * 300.0, 0.0),
            tint: if colour.is_some() {
                0.96 + unit(hash.rotate_left(32)) * 0.08
            } else {
                0.85 + unit(hash.rotate_left(32)) * 0.25
            },
            slate: roof_material == "roof_slate",
            bunker,
            dormers,
            dormer_len: hw * 0.72,
            dormer_half,
            ridge: ctx.m(RIDGE_M),
            gable: ctx.m(GABLE_M),
            rings: roof_rings.clone(),
            salt: hash,
        };
        let noise = &ctx.noise;
        for_mask_pixels(&mut roofs, &mask, origin, |x, y, m, px| {
            blend(px, roof.color(x, y, noise), m);
        });
        // Eaves outline
        let local = (origin.0 as f32, origin.1 as f32);
        let mut outline = Canvas::new(mask.w, mask.h);
        if let Some(path) = rings_path(&roof_rings, local) {
            outline.stroke(
                &path,
                &Stroke {
                    width: EAVES_WIDTH_PX,
                    line_join: LineJoin::Round,
                    ..Default::default()
                },
            );
        }
        let mut outline = outline.mask();
        outline.intersect(&mask);
        paint_color(&mut roofs, &outline, origin, EAVES_RGBA);

        // Interior: floor and walls
        let (floor_rgb, wall_rgb) = if bunker {
            (CONCRETE_FLOOR_RGB, CONCRETE_WALL_RGB)
        } else {
            (FLOOR_RGB, WALL_RGB)
        };
        for_mask_pixels(&mut interiors, &mask, origin, |x, y, m, px| {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let color = if union_distance(p, &roof_rings) < wall_px {
                wall_rgb
            } else {
                let b = 0.95 + 0.1 * pixel_noise(x, y, hash >> 3);
                floor_rgb.map(|c| c * b)
            };
            blend(px, [color[0], color[1], color[2], 255.0], m);
        });

        // Terrain natures (applied once all buildings are known)
        let t = TILE_SIZE as f32;
        for part in &rings {
            let (x0, y0, x1, y1) = bounds(std::slice::from_ref(part));
            for ty in ((y0 / t).floor() as i64 - 1).max(0)..((y1 / t).ceil() as i64 + 1).min(th) {
                for tx in ((x0 / t).floor() as i64 - 1).max(0)..((x1 / t).ceil() as i64 + 1).min(tw)
                {
                    let d = signed_distance(((tx as f32 + 0.5) * t, (ty as f32 + 0.5) * t), part);
                    let i = (ty * tw + tx) as usize;
                    tile_inside[i] = tile_inside[i].max(d);
                }
            }
        }
        doors.extend(door_points(ring, ctx.m(DOOR_INWARD_M)));
        ctx.occupy(&mask, origin);

        let clamped: Vec<(f32, f32)> = ring
            .iter()
            .map(|(x, y)| (x.clamp(0.0, ctx.w as f32), y.clamp(0.0, ctx.h as f32)))
            .collect();
        if ring_area(&clamped) > ppm2 * 4.0 {
            result.push(Building {
                id: feature.id.clone(),
                ring: clamped,
                center,
                height_m: height,
            });
        }
    }

    // Natures: concrete floor tiles with a one tile thick brick wall perimeter and doors
    let t = TILE_SIZE as f32;
    let min_inside = ctx.m(TILE_INSIDE_M);
    let inside = |tx: i64, ty: i64| {
        tx >= 0
            && ty >= 0
            && tx < tw
            && ty < th
            && tile_inside[(ty * tw + tx) as usize] >= min_inside
    };
    for ty in 0..th {
        for tx in 0..tw {
            if !inside(tx, ty) {
                continue;
            }
            let border = (-1..=1).any(|dy| (-1..=1).any(|dx| !inside(tx + dx, ty + dy)));
            let center = ((tx as f32 + 0.5) * t, (ty as f32 + 0.5) * t);
            let door = doors
                .iter()
                .any(|d| (center.0 - d.0).hypot(center.1 - d.1) < ctx.m(DOOR_RADIUS_M));
            let nature = if border && !door {
                if bunker_rings.iter().any(|r| point_in_ring(center, r)) {
                    Nature::ConcreteWall
                } else {
                    Nature::BrickWall
                }
            } else {
                Nature::Concrete
            };
            ctx.terrain.set(tx, ty, nature);
        }
    }

    let mut shadows = empty_layer(ctx.w, ctx.h);
    let softness = ctx.m(SHADOW_BLUR_M.max(ctx.params.shadows.softness_m));
    let mut shadow_mask = if softness >= 1.0 {
        shadow_mask.blur(softness)
    } else {
        shadow_mask
    };
    shadow_mask.subtract(&footprint);
    paint_color(
        &mut shadows,
        &shadow_mask,
        (0, 0),
        [
            0,
            0,
            0,
            (ctx.params.shadows.building_opacity * SHADOW_OPACITY_SCALE * 255.0) as u8,
        ],
    );

    Buildings {
        roofs,
        shadows,
        interiors,
        buildings: result,
    }
}

/// Place capture flags on building clusters (or at the map center).
pub fn flags(ctx: &Ctx, buildings: &[Building]) -> Vec<(String, f32, f32, f32, f32)> {
    let (w, h) = (ctx.w as f32, ctx.h as f32);
    type Cell<'a> = (usize, Vec<&'a Building>, (f32, f32, f32, f32));
    let mut cells: Vec<Cell> = vec![];
    // 3x3 grid on the central 70% of the map
    let (mx, my) = (w * 0.15, h * 0.15);
    let (cw, ch) = (w * 0.7 / 3.0, h * 0.7 / 3.0);
    for cy in 0..3 {
        for cx in 0..3 {
            let rect = (
                mx + cx as f32 * cw,
                my + cy as f32 * ch,
                mx + (cx + 1) as f32 * cw,
                my + (cy + 1) as f32 * ch,
            );
            let inside: Vec<&Building> = buildings
                .iter()
                .filter(|b| {
                    b.center.0 >= rect.0
                        && b.center.0 < rect.2
                        && b.center.1 >= rect.1
                        && b.center.1 < rect.3
                })
                .collect();
            if !inside.is_empty() {
                cells.push((cy * 3 + cx, inside, rect));
            }
        }
    }
    cells.sort_by_key(|c| std::cmp::Reverse(c.1.len()));
    cells.truncate(5);

    let margin = ctx.m(12.0);
    let mut flags: Vec<(String, f32, f32, f32, f32)> = vec![];
    for (index, inside, rect) in cells {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for building in inside {
            for (x, y) in &building.ring {
                b = (b.0.min(*x), b.1.min(*y), b.2.max(*x), b.3.max(*y));
            }
        }
        let x0 = (b.0 - margin).max(rect.0);
        let y0 = (b.1 - margin).max(rect.1);
        let x1 = (b.2 + margin).min(rect.2);
        let y1 = (b.3 + margin).min(rect.3);
        let center = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let name = nearest_name(ctx, center).unwrap_or_else(|| format!("Sector{}", index + 1));
        flags.push((
            name,
            x0,
            y0,
            (x1 - x0).max(ctx.m(10.0)),
            (y1 - y0).max(ctx.m(10.0)),
        ));
    }
    if flags.is_empty() {
        let size = ctx.m(60.0).min(w / 3.0).min(h / 3.0);
        flags.push((
            nearest_name(ctx, (w / 2.0, h / 2.0)).unwrap_or_else(|| "Center".into()),
            w / 2.0 - size / 2.0,
            h / 2.0 - size / 2.0,
            size,
            size,
        ));
    }
    // Unique names
    let mut seen = std::collections::HashMap::new();
    for flag in &mut flags {
        let count = seen.entry(flag.0.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            flag.0 = format!("{}{}", flag.0, count);
        }
    }
    flags
}

/// Name of the nearest named road (or place), as a compact identifier.
fn nearest_name(ctx: &Ctx, p: (f32, f32)) -> Option<String> {
    let mut best: Option<(f32, &str)> = None;
    for feature in ctx.data.roads.iter().chain(&ctx.data.landuse) {
        let Some(name) = feature.tag("name") else {
            continue;
        };
        let points: Vec<(f32, f32)> = match ctx.data.line(&feature.geometry) {
            Some(line) => line,
            None => ctx.data.outer_rings(&feature.geometry).concat(),
        };
        for q in points {
            let d = (q.0 - p.0).hypot(q.1 - p.1);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, name));
            }
        }
    }
    let (distance, name) = best?;
    if distance > ctx.m(120.0) {
        return None;
    }
    let compact: String = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect();
    (!compact.is_empty()).then_some(compact)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(size: f32) -> Vec<(f32, f32)> {
        vec![(0.0, 0.0), (size, 0.0), (size, size), (0.0, size)]
    }

    #[test]
    fn signed_distance_inside_outside() {
        let ring = square(10.0);
        assert!((signed_distance((5.0, 2.0), &ring) - 2.0).abs() < 1e-4);
        assert!((signed_distance((5.0, -3.0), &ring) + 3.0).abs() < 1e-4);
    }

    #[test]
    fn inset_shrinks_both_orientations() {
        for ring in [square(10.0), square(10.0).into_iter().rev().collect()] {
            let inset = inset_ring(&ring, 1.0);
            assert!((ring_area(&inset) - 64.0).abs() < 1e-3, "{inset:?}");
        }
    }

    #[test]
    fn inside_fraction_of_contained_ring() {
        let big = square(10.0);
        let small: Vec<(f32, f32)> = square(4.0)
            .iter()
            .map(|(x, y)| (x + 1.0, y + 1.0))
            .collect();
        assert!(inside_fraction(&small, &big) > 0.99);
        assert!(inside_fraction(&big, &small) < 0.3);
    }
}
