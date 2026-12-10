//! Masks to vectors: area boundaries (rings) and skeleton polylines. Coordinates are in cells
//! (1 cell = 1 meter), cell `(x, y)` covering `[x, x + 1] x [y, y + 1]`, y down.

use std::collections::{HashMap, HashSet};

use super::raster::Mask;

pub type Pt = (f64, f64);

/// Polygon: outer ring then holes. Rings are closed (first point repeated last). Outer rings
/// are clockwise on screen (y down), holes counter-clockwise.
pub type Polygon = Vec<Vec<Pt>>;

/// Signed area (positive for clockwise rings on screen, y down).
pub fn signed_area(ring: &[Pt]) -> f64 {
    ring.windows(2)
        .map(|w| w[0].0 * w[1].1 - w[1].0 * w[0].1)
        .sum::<f64>()
        / 2.0
}

pub fn point_in_ring(p: Pt, ring: &[Pt]) -> bool {
    let mut inside = false;
    for w in ring.windows(2) {
        let (a, b) = (w[0], w[1]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
    }
    inside
}

/// Boundaries of the mask set cells, as closed rings on the cell edges lattice. Diagonally
/// touching cells are kept apart (set cells are 4-connected).
pub fn trace_rings(mask: &Mask) -> Vec<Vec<Pt>> {
    let (w, h) = (mask.w as i64, mask.h as i64);
    // Directed edges (inside on the right on screen): from, to
    let mut edges: Vec<((i64, i64), (i64, i64))> = vec![];
    for y in 0..h {
        for x in 0..w {
            if !mask.get(x, y) {
                continue;
            }
            if !mask.get(x, y - 1) {
                edges.push(((x, y), (x + 1, y)));
            }
            if !mask.get(x + 1, y) {
                edges.push(((x + 1, y), (x + 1, y + 1)));
            }
            if !mask.get(x, y + 1) {
                edges.push(((x + 1, y + 1), (x, y + 1)));
            }
            if !mask.get(x - 1, y) {
                edges.push(((x, y + 1), (x, y)));
            }
        }
    }
    let mut outgoing: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, (from, _)) in edges.iter().enumerate() {
        outgoing.entry(*from).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut rings = vec![];
    for start in 0..edges.len() {
        if used[start] {
            continue;
        }
        let mut ring = vec![edges[start].0];
        let mut current = start;
        loop {
            used[current] = true;
            let (from, to) = edges[current];
            let heading = (to.0 - from.0, to.1 - from.1);
            let candidates: Vec<usize> = outgoing[&to]
                .iter()
                .copied()
                .filter(|&e| !used[e] || e == start)
                .collect();
            // Prefer the right turn (towards inside)
            let right = (-heading.1, heading.0);
            let next = candidates
                .iter()
                .copied()
                .find(|&e| {
                    let (f, t) = edges[e];
                    (t.0 - f.0, t.1 - f.1) == right
                })
                .or_else(|| candidates.first().copied());
            let next_heading =
                next.map(|e| (edges[e].1.0 - edges[e].0.0, edges[e].1.1 - edges[e].0.1));
            if next_heading != Some(heading) {
                ring.push(to);
            }
            match next {
                Some(e) if e != start => current = e,
                _ => break,
            }
        }
        // Closed: first point repeated (it may be a non corner point, harmless)
        if ring.first() != ring.last() {
            let first = ring[0];
            ring.push(first);
        }
        rings.push(
            ring.into_iter()
                .map(|(x, y)| (x as f64, y as f64))
                .collect(),
        );
    }
    rings
}

fn bounds(ring: &[Pt]) -> (f64, f64, f64, f64) {
    ring.iter().fold(
        (f64::MAX, f64::MAX, f64::MIN, f64::MIN),
        |(a, b, c, d), p| (a.min(p.0), b.min(p.1), c.max(p.0), d.max(p.1)),
    )
}

/// Group rings into polygons (outer + holes).
pub fn polygons(rings: Vec<Vec<Pt>>) -> Vec<Polygon> {
    let (outers, holes): (Vec<_>, Vec<_>) = rings.into_iter().partition(|r| signed_area(r) > 0.0);
    let outer_info: Vec<(f64, (f64, f64, f64, f64))> =
        outers.iter().map(|r| (signed_area(r), bounds(r))).collect();
    let mut result: Vec<Polygon> = outers.iter().map(|r| vec![r.clone()]).collect();
    for hole in holes {
        let p = ((hole[0].0 + hole[1].0) / 2.0, (hole[0].1 + hole[1].1) / 2.0);
        let best = outers
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                let b = outer_info[*i].1;
                p.0 >= b.0 && p.0 <= b.2 && p.1 >= b.1 && p.1 <= b.3
            })
            .filter(|(_, r)| point_in_ring(p, r))
            .min_by(|a, b| outer_info[a.0].0.total_cmp(&outer_info[b.0].0));
        if let Some((i, _)) = best {
            result[i].push(hole);
        }
    }
    result
}

fn segment_distance(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// Douglas-Peucker simplification of an open polyline.
pub fn simplify(points: &[Pt], eps: f64) -> Vec<Pt> {
    if points.len() <= 2 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0, points.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (mut best, mut best_d) = (0, 0.0);
        for i in a + 1..b {
            let d = segment_distance(points[i], points[a], points[b]);
            if d > best_d {
                best = i;
                best_d = d;
            }
        }
        if best_d > eps {
            keep[best] = true;
            stack.push((a, best));
            stack.push((best, b));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(*p))
        .collect()
}

/// Douglas-Peucker simplification of a closed ring (first point == last point).
pub fn simplify_ring(ring: &[Pt], eps: f64) -> Vec<Pt> {
    let n = ring.len() - 1;
    if n < 4 {
        return ring.to_vec();
    }
    // Split at the point the farthest of the first one
    let far = (1..n)
        .max_by(|&a, &b| {
            let da = (ring[a].0 - ring[0].0).hypot(ring[a].1 - ring[0].1);
            let db = (ring[b].0 - ring[0].0).hypot(ring[b].1 - ring[0].1);
            da.total_cmp(&db)
        })
        .unwrap();
    let mut out = simplify(&ring[..=far], eps);
    out.pop();
    out.extend(simplify(&ring[far..], eps));
    out
}

pub fn length(points: &[Pt]) -> f64 {
    points
        .windows(2)
        .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
        .sum()
}

/// Skeleton polyline: cell centers and the skeleton cells (for width estimation).
pub struct Line {
    pub points: Vec<Pt>,
    pub cells: Vec<usize>,
}

struct Edge {
    ends: [usize; 2],
    points: Vec<Pt>,
    cells: Vec<usize>,
    alive: bool,
}

/// Polylines of a one cell wide skeleton. Spurs shorter than `spur` are pruned, lines are
/// joined through junctions when they continue straight.
pub fn skeleton_lines(skel: &Mask, spur: f64) -> Vec<Line> {
    let (w, h) = (skel.w, skel.h);
    let at = |i: usize| ((i % w) as i64, (i / w) as i64);
    let ring = |x: i64, y: i64| {
        [
            (x, y - 1),
            (x + 1, y - 1),
            (x + 1, y),
            (x + 1, y + 1),
            (x, y + 1),
            (x - 1, y + 1),
            (x - 1, y),
            (x - 1, y - 1),
        ]
    };
    let neighbours = |i: usize| -> Vec<usize> {
        let (x, y) = at(i);
        ring(x, y)
            .into_iter()
            .filter(|&(nx, ny)| skel.get(nx, ny))
            .map(|(nx, ny)| ny as usize * w + nx as usize)
            .collect()
    };
    // Node cells: crossing number != 2
    let is_node: Vec<bool> = (0..w * h)
        .map(|i| {
            if !skel.data[i] {
                return false;
            }
            let (x, y) = at(i);
            let p = ring(x, y).map(|(nx, ny)| skel.get(nx, ny));
            let crossings = (0..8).filter(|&k| !p[k] && p[(k + 1) % 8]).count();
            let count = p.iter().filter(|v| **v).count();
            crossings != 2 || count <= 1
        })
        .collect();
    // Node clusters
    let node_mask = Mask {
        w,
        h,
        data: is_node.clone(),
    };
    let mut cluster = vec![usize::MAX; w * h];
    let mut cluster_pos = vec![];
    for (c, cells) in node_mask.components(true).into_iter().enumerate() {
        let (mut sx, mut sy) = (0.0, 0.0);
        for &i in &cells {
            cluster[i] = c;
            let (x, y) = at(i);
            sx += x as f64 + 0.5;
            sy += y as f64 + 0.5;
        }
        cluster_pos.push((sx / cells.len() as f64, sy / cells.len() as f64));
    }
    let center = |i: usize| {
        let (x, y) = at(i);
        (x as f64 + 0.5, y as f64 + 0.5)
    };

    let mut edges: Vec<Edge> = vec![];
    let mut visited = vec![false; w * h];
    let mut direct = HashSet::new();
    for start in 0..w * h {
        if !is_node[start] {
            continue;
        }
        let c0 = cluster[start];
        for first in neighbours(start) {
            if is_node[first] {
                let c1 = cluster[first];
                if c1 != c0 && direct.insert((c0.min(c1), c0.max(c1))) {
                    edges.push(Edge {
                        ends: [c0, c1],
                        points: vec![cluster_pos[c0], cluster_pos[c1]],
                        cells: vec![],
                        alive: true,
                    });
                }
                continue;
            }
            if visited[first] {
                continue;
            }
            let mut cells = vec![first];
            visited[first] = true;
            let (mut prev, mut cur) = (start, first);
            let end_cluster = loop {
                let next = neighbours(cur);
                if let Some(&n) = next
                    .iter()
                    .find(|&&n| is_node[n] && (cluster[n] != c0 || cells.len() >= 4))
                {
                    break Some(cluster[n]);
                }
                match next
                    .iter()
                    .copied()
                    .filter(|&n| n != prev && !is_node[n] && !visited[n])
                    // Prefer 4-neighbours
                    .min_by_key(|&n| {
                        let (a, b) = (at(n), at(cur));
                        (a.0 - b.0).abs() + (a.1 - b.1).abs()
                    }) {
                    Some(n) => {
                        visited[n] = true;
                        cells.push(n);
                        prev = cur;
                        cur = n;
                    }
                    None => break None,
                }
            };
            let c1 = end_cluster.unwrap_or_else(|| {
                cluster_pos.push(center(cur));
                cluster_pos.len() - 1
            });
            let mut points = vec![cluster_pos[c0]];
            points.extend(cells.iter().map(|&i| center(i)));
            points.push(cluster_pos[c1]);
            edges.push(Edge {
                ends: [c0, c1],
                points,
                cells,
                alive: true,
            });
        }
    }
    // Loops without nodes
    for start in 0..w * h {
        if !skel.data[start] || visited[start] || is_node[start] {
            continue;
        }
        let mut cells = vec![start];
        visited[start] = true;
        let mut cur = start;
        while let Some(n) = neighbours(cur)
            .into_iter()
            .find(|&n| !visited[n] && !is_node[n])
        {
            visited[n] = true;
            cells.push(n);
            cur = n;
        }
        let mut points: Vec<Pt> = cells.iter().map(|&i| center(i)).collect();
        if cells.len() > 2 {
            points.push(points[0]);
        }
        let c = cluster_pos.len();
        cluster_pos.push(points[0]);
        edges.push(Edge {
            ends: [c, c],
            points,
            cells,
            alive: true,
        });
    }

    // Prune spurs
    let n_clusters = cluster_pos.len();
    for _ in 0..4 {
        let mut degree = vec![0usize; n_clusters];
        for e in edges.iter().filter(|e| e.alive) {
            degree[e.ends[0]] += 1;
            degree[e.ends[1]] += 1;
        }
        let mut changed = false;
        for e in edges.iter_mut().filter(|e| e.alive) {
            let (d0, d1) = (degree[e.ends[0]], degree[e.ends[1]]);
            let len = length(&e.points);
            let spur_edge = (d0 == 1 && d1 >= 3) || (d1 == 1 && d0 >= 3);
            if (spur_edge && len < spur) || (d0 == 1 && d1 == 1 && len < spur) {
                e.alive = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let edges: Vec<Edge> = edges.into_iter().filter(|e| e.alive).collect();

    // Pair edge ends at clusters
    let mut ends_at: Vec<Vec<(usize, usize)>> = vec![vec![]; n_clusters];
    for (i, e) in edges.iter().enumerate() {
        ends_at[e.ends[0]].push((i, 0));
        ends_at[e.ends[1]].push((i, 1));
    }
    let direction = |e: &Edge, end: usize| -> Pt {
        let pts: Vec<Pt> = if end == 0 {
            e.points.clone()
        } else {
            e.points.iter().rev().copied().collect()
        };
        let mut far = pts[pts.len() - 1];
        let mut acc = 0.0;
        for w in pts.windows(2) {
            acc += (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
            if acc >= 5.0 {
                far = w[1];
                break;
            }
        }
        let (dx, dy) = (far.0 - pts[0].0, far.1 - pts[0].1);
        let n = dx.hypot(dy).max(1e-9);
        (dx / n, dy / n)
    };
    let mut partner: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    for ends in &ends_at {
        if ends.len() == 2 {
            if ends[0].0 != ends[1].0 {
                partner.insert(ends[0], ends[1]);
                partner.insert(ends[1], ends[0]);
            }
            continue;
        }
        let dirs: Vec<Pt> = ends.iter().map(|&(e, s)| direction(&edges[e], s)).collect();
        let mut pairs = vec![];
        for a in 0..ends.len() {
            for b in a + 1..ends.len() {
                if ends[a].0 == ends[b].0 {
                    continue;
                }
                let cos = dirs[a].0 * dirs[b].0 + dirs[a].1 * dirs[b].1;
                if cos < -0.7 {
                    pairs.push((cos, a, b));
                }
            }
        }
        pairs.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut taken = vec![false; ends.len()];
        for (_, a, b) in pairs {
            if !taken[a] && !taken[b] {
                taken[a] = true;
                taken[b] = true;
                partner.insert(ends[a], ends[b]);
                partner.insert(ends[b], ends[a]);
            }
        }
    }

    // Chain
    let mut used = vec![false; edges.len()];
    let mut lines = vec![];
    for e in 0..edges.len() {
        if used[e] {
            continue;
        }
        let (mut ce, mut cs) = (e, 0);
        for _ in 0..edges.len() {
            match partner.get(&(ce, cs)) {
                Some(&(e2, s2)) if e2 != e => {
                    ce = e2;
                    cs = 1 - s2;
                }
                _ => break,
            }
        }
        let mut points: Vec<Pt> = vec![];
        let mut cells = vec![];
        loop {
            used[ce] = true;
            let edge = &edges[ce];
            let mut pts = edge.points.clone();
            if cs == 1 {
                pts.reverse();
            }
            if !points.is_empty() {
                pts.remove(0);
            }
            points.extend(pts);
            cells.extend(edge.cells.iter().copied());
            match partner.get(&(ce, 1 - cs)) {
                Some(&(e2, s2)) if !used[e2] => {
                    ce = e2;
                    cs = s2;
                }
                _ => break,
            }
        }
        lines.push(Line { points, cells });
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_with_hole() {
        // 5x5 square with a 1x1 hole in the middle, plus a diagonal isolated cell
        let mut mask = Mask::new(8, 8);
        for y in 1..6 {
            for x in 1..6 {
                mask.data[y * 8 + x] = !(x == 3 && y == 3);
            }
        }
        mask.data[6 * 8 + 6] = true;
        let polygons = polygons(trace_rings(&mask));
        assert_eq!(polygons.len(), 2);
        let big = polygons.iter().find(|p| p.len() == 2).unwrap();
        assert_eq!(signed_area(&big[0]), 25.0);
        assert_eq!(signed_area(&big[1]), -1.0);
        assert_eq!(big[0].len(), 5); // 4 corners, closed
        let single = polygons.iter().find(|p| p.len() == 1).unwrap();
        assert_eq!(signed_area(&single[0]), 1.0);
    }

    #[test]
    fn skeleton_cross() {
        let mut mask = Mask::new(21, 21);
        for i in 0..21 {
            mask.data[10 * 21 + i] = true;
            mask.data[i * 21 + 10] = true;
        }
        let lines = skeleton_lines(&mask, 3.0);
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|l| length(&l.points) > 19.0));
    }
}
