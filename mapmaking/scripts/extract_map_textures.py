#!/usr/bin/env python3
"""Extract seamless tileable textures (5 px/m) from a hand made OpenCombat map.

Usage: python3 -I mapmaking/scripts/extract_map_textures.py <map_dir> <out_dir> [prefix]

<map_dir> contains `world.tmx` (layer `terrain`, objectgroup `interiors_zones`), `terrain.tsx`
and `background.png` (1 terrain tile = 5x5 px). Writes `<prefix><name>_<a..>.png` in <out_dir>
and prints, per texture, its source and its mean color vs the mean color of the source nature.

Method, per texture class:
- mask = tiles of the source nature(s), eroded by a few tiles (away from class borders), minus
  painted shadows (`compare_maps.shadow_mask`) and, for roads, minus buildings (Concrete under
  roofs: `interiors_zones` polygons, grown).
- "square" classes: largest squares fully inside the mask (integral image), candidates taken in
  different places, ranked by mean color distance to the nature mean + painted cracks; when not
  enough clean squares, completed by quilted variants. Crop fields (`rows`): per field
  (connected component), the rows direction is estimated (structure tensor) and the field is
  rotated so rows are horizontal before searching the square; the square size is then adjusted
  so the rows repeat at the vertical seam (not enough large fields: quilt of patches of all the
  rotated fields, flips only). Large scale lighting gradient removed (plane fit), then borders
  cross-faded (`build_resources.tileable`).
- "quilt" classes (thin areas: roads, hedges, tracks): patches fully inside the mask, the most
  typical ones (dominant color cluster, homogeneous) are stitched on a toroidal canvas (patch
  quilting: best matching patch in the overlaps, feathered blend), so the result is seamless by
  construction.
- Mean color moved half way (COLOR_MATCH) towards the nature mean (shadows excluded).
Deterministic (seeded). Requires numpy and Pillow only.
"""
import math
import os
import re
import sys
from collections import deque

import numpy as np
from PIL import Image, ImageDraw

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import compare_maps as cm  # noqa: E402
from build_resources import tileable  # noqa: E402

Image.MAX_IMAGE_PIXELS = None
TILE = 5
# Fraction of the gap between a sample mean color and its nature mean color which is corrected
COLOR_MATCH = 0.5

# name: (natures, mode, options)
CLASSES = [
    ("meadow", ("ShortGrass",), "square", dict(erode=3, variants=3, min_size=200, max_size=512, candidates=16,
                                             max_score=25, quilt=dict(patch=48, overlap=14, size=256, keep=0.3))),
    ("crops", ("MiddleGrass",), "rows", dict(erode=2, variants=3, min_size=192, max_size=512, patch=48, overlap=14)),
    ("wheat", ("HighGrass",), "rows", dict(erode=2, variants=3, min_size=192, max_size=512, patch=48, overlap=14)),
    ("canopy", ("Underbrush", "Trunk"), "square", dict(erode=3, variants=4, min_size=256, max_size=512, despeckle=True)),
    ("scrub", ("LightUnderbrush",), "square", dict(erode=1, variants=2, min_size=192, max_size=512,
                                                     quilt=dict(patch=24, overlap=8, size=256))),
    # Dirt: compact areas (earthworks, clearings) vs long thin tracks
    ("dirt", ("Dirt",), "square", dict(erode=1, variants=2, min_size=160, max_size=384, exclude_near=(("Trench",), 6),
                                       quilt=dict(patch=24, overlap=8, size=256, keep=0.3))),
    ("track", ("Dirt",), "quilt", dict(erode=1, region="thin", variants=2, patch=20, overlap=7, size=256)),
    ("asphalt", ("Concrete",), "quilt", dict(erode=1, variants=2, patch=20, overlap=7, size=256, no_buildings=True)),
    ("hedge", ("Hedge",), "quilt", dict(erode=0, variants=2, patch=14, overlap=5, size=256, inside=0.97, keep=0.4)),
]


def letters(i):
    return "abcdefghijklmnopqrstuvwxyz"[i]


def erode(mask, r):
    """Tiles whose (2r+1)^2 neighbourhood is fully inside the mask."""
    if r < 1:
        return mask.copy()
    return cm.box_blur(mask.astype(np.float64), r) > 0.999


def buildings_mask(map_dir, w, h, grow=3):
    """Tiles inside / near buildings (`interiors_zones` polygons)."""
    text = open(os.path.join(map_dir, "world.tmx")).read()
    m = re.search(r'<objectgroup[^>]*name="interiors_zones"[^>]*>(.*?)</objectgroup>', text, re.S)
    img = Image.new("L", (w, h), 0)
    draw = ImageDraw.Draw(img)
    if m:
        for ox, oy, pts in re.findall(
            r'<object [^>]*x="([-\d.]+)" y="([-\d.]+)"[^>]*>(?:(?!</object>).)*?<polygon points="([^"]+)"', m.group(1), re.S
        ):
            poly = [((float(ox) + float(a)) / TILE, (float(oy) + float(b)) / TILE)
                    for a, b in (p.split(",") for p in pts.split())]
            draw.polygon(poly, fill=255)
    mask = np.asarray(img) > 0
    return cm.box_blur(mask.astype(np.float64), grow) > 0.0


def components(mask):
    """Connected components (4-connectivity) of a tile mask: list of tile index arrays."""
    h, w = mask.shape
    label = np.zeros(mask.shape, np.int32)
    comps = []
    ys, xs = np.nonzero(mask)
    for y0, x0 in zip(ys, xs):
        if label[y0, x0]:
            continue
        n = len(comps) + 1
        label[y0, x0] = n
        q = deque([(y0, x0)])
        pts = []
        while q:
            y, x = q.popleft()
            pts.append((y, x))
            for yy, xx in ((y - 1, x), (y + 1, x), (y, x - 1), (y, x + 1)):
                if 0 <= yy < h and 0 <= xx < w and mask[yy, xx] and not label[yy, xx]:
                    label[yy, xx] = n
                    q.append((yy, xx))
        comps.append(np.array(pts))
    return comps


def dilate(mask, r):
    return cm.box_blur(mask.astype(np.float64), r) > 1e-6


def crack_fraction(a):
    """Fraction of pixels much lighter than their surroundings (painted cracks, paths)."""
    lum = a.astype(np.float64).mean(2)
    return float((np.abs(lum - cm.box_blur(lum, 4)) > 20).mean())


def sample_score(a, ref):
    """Lower is better: mean color far from the nature mean, painted cracks."""
    mean = a.reshape(-1, 3).mean(0)
    return float(np.abs(mean - ref).mean() + 400 * crack_fraction(a))


def integral(mask):
    s = np.zeros((mask.shape[0] + 1, mask.shape[1] + 1), np.int64)
    s[1:, 1:] = mask.astype(np.int64).cumsum(0).cumsum(1)
    return s


def window_sums(ii, k):
    return ii[k:, k:] - ii[:-k, k:] - ii[k:, :-k] + ii[:-k, :-k]


def largest_square(mask, max_size):
    """(size, y, x) of a largest square fully inside the boolean mask (binary search)."""
    ii = integral(mask)
    lo, hi, best = 1, min(max_size, *mask.shape), None
    while lo <= hi:
        k = (lo + hi) // 2
        full = window_sums(ii, k) == k * k
        if full.any():
            ys, xs = np.nonzero(full)
            # most central candidate (farthest from the mask borders on average)
            i = len(ys) // 2
            best = (k, ys[i], xs[i])
            lo = k + 1
        else:
            hi = k - 1
    return best


def rows_angle(lum, mask):
    """Direction (degrees, image coordinates) of the dominant luminance gradient in the masked
    area (perpendicular to crop rows) and its coherence (0..1)."""
    gy, gx = np.gradient(cm.box_blur(lum, 1))  # light blur: rows (period ~6-10 px) over pixel noise
    jxx, jyy, jxy = (gx * gx)[mask].sum(), (gy * gy)[mask].sum(), (gx * gy)[mask].sum()
    theta = 0.5 * math.atan2(2 * jxy, jxx - jyy)
    coherence = math.sqrt((jxx - jyy) ** 2 + 4 * jxy ** 2) / max(jxx + jyy, 1e-9)
    return math.degrees(theta), coherence


def despeckle(a):
    """Remove small bright dots (painted trunk markers in forests): pixels much lighter than
    their surroundings are replaced by the mean of the surrounding normal pixels."""
    a = a.astype(np.float64)
    lum = a.mean(2)
    spots = cm.box_blur((lum - cm.box_blur(lum, 4) > 25).astype(np.float64), 1) > 0
    keep = (~spots).astype(np.float64)
    out = a.copy()
    norm = np.maximum(cm.box_blur(keep, 4), 1e-6)
    for c in range(3):
        fill = cm.box_blur(a[..., c] * keep, 4) / norm
        out[..., c] = np.where(spots, fill, a[..., c])
    return out


def deplane(a):
    """Remove the large scale lighting gradient (plane fit per channel, mean kept)."""
    h, w = a.shape[:2]
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float64)
    A = np.stack([xx.ravel() - w / 2, yy.ravel() - h / 2, np.ones(h * w)], 1)
    out = a.astype(np.float64).copy()
    for c in range(3):
        coef, *_ = np.linalg.lstsq(A, out[..., c].ravel(), rcond=None)
        out[..., c] -= (A[:, :2] @ coef[:2]).reshape(h, w)
    return np.clip(out, 0, 255)


def row_period_crop(a, size):
    """Square size <= len(a) such that the rows (horizontal) repeat at the vertical seam."""
    prof = a.mean(axis=(1, 2))
    band = 10
    top = prof[:band] - prof[:band].mean()
    best, best_s = None, size
    for s in range(max(size - 24, band + 1), size - band + 1):
        b = prof[s : s + band] - prof[s : s + band].mean()
        d = np.abs(top - b).mean()
        if best is None or d < best:
            best, best_s = d, s
    return best_s


def match_color(a, ref, amount=COLOR_MATCH):
    """Move the mean color of `a` towards the nature mean `ref` (per channel gain)."""
    mean = a.reshape(-1, 3).mean(0)
    gain = 1 + amount * (ref / np.maximum(mean, 1) - 1)
    return np.clip(a * gain, 0, 255)


def save_square(arr, path, rows=False, ref=None):
    a = deplane(arr)
    if ref is not None:
        a = match_color(a, ref)
    s = a.shape[0]
    if rows:
        s = row_period_crop(a, s)
        a = a[:s, :s]
    Image.fromarray(a.round().astype(np.uint8)).save(path)
    tileable(path, blend=0.12 if rows else 0.18, force=True)


def quilt(sources, patch, overlap, size, rng, ref, inside=0.92, keep=0.5, rotate=True, tries=300, typical=3.0):
    """Toroidal patch quilting from patches (>= `inside`) inside the masks of `sources` (list of
    (image, pixel mask)). Only the `keep` fraction of the patches closest to the dominant
    (median) color and most homogeneous is used. `rotate`: random 90 deg rotations and flips,
    else flips only (keeps horizontal crop rows horizontal)."""
    cs, cy, cx = [], [], []
    for si, (simg, smask) in enumerate(sources):
        if min(smask.shape) <= patch:
            continue
        ok = window_sums(integral(smask), patch) >= inside * patch * patch
        ys, xs = np.nonzero(ok)
        cs.append(np.full(len(ys), si))
        cy.append(ys)
        cx.append(xs)
    if not cs or sum(len(c) for c in cs) < 20:
        return None
    cs, cy, cx = np.concatenate(cs), np.concatenate(cy), np.concatenate(cx)
    sel = rng.choice(len(cy), min(len(cy), 20000), replace=False)
    cs, cy, cx = cs[sel], cy[sel], cx[sel]
    patches = [sources[i][0][y : y + patch, x : x + patch].reshape(-1, 3).astype(np.float64) for i, y, x in zip(cs, cy, cx)]
    means = np.array([p.mean(0) for p in patches])
    stds = np.array([p.mean(1).std() + (p[:, 0] - p[:, 2]).std() for p in patches])
    # Dominant look of the class: center of the largest of 2 color clusters (2-means), prefer
    # homogeneous patches close to it
    centers = np.percentile(means, [25, 75], axis=0)
    for _ in range(15):
        lab = np.abs(means[:, None] - centers[None]).sum(2).argmin(1)
        centers = np.array([means[lab == k].mean(0) if (lab == k).any() else centers[k] for k in (0, 1)])
    target = centers[np.bincount(lab, minlength=2).argmax()]
    dist = np.abs(means - target).mean(1) + 0.5 * stds
    order = np.argsort(dist)[: max(20, int(len(dist) * keep))]
    cs, cy, cx = cs[order], cy[order], cx[order]
    typicality = dist[order] ** 2
    step = patch - overlap
    n = max(2, round(size / step))
    N = n * step
    acc = np.zeros((N, N, 3))
    wsum = np.zeros((N, N))
    ramp = np.minimum(1.0, np.minimum((np.arange(patch) + 0.5) / overlap, (patch - np.arange(patch) - 0.5) / overlap))
    weight = np.outer(ramp, ramp)
    for gy in range(n):
        for gx in range(n):
            ys = (gy * step + np.arange(patch)) % N
            xs = (gx * step + np.arange(patch)) % N
            cur_w = wsum[np.ix_(ys, xs)]
            cur = acc[np.ix_(ys, xs)] / np.maximum(cur_w, 1e-9)[..., None]
            filled = cur_w > 0
            # First patch: a typical one (patches are sorted by distance to the dominant look)
            pick = rng.integers(0, len(cy), tries) if gy or gx else rng.integers(0, max(1, len(cy) // 20), 1)
            cands = []
            for i in pick:
                p = sources[cs[i]][0][cy[i] : cy[i] + patch, cx[i] : cx[i] + patch].astype(np.float64)
                if rotate:
                    p = np.rot90(p, rng.integers(0, 4))
                elif rng.integers(0, 2):
                    p = p[::-1]
                if rng.integers(0, 2):
                    p = p[:, ::-1]
                # Overlap mismatch + penalty for atypical (busy, off color) patches
                d = typical * typicality[i]
                if filled.any():
                    d += ((p - cur) ** 2).sum(2)[filled].mean()
                cands.append((d, p))
            cands.sort(key=lambda c: c[0])
            d, p = cands[rng.integers(0, min(3, len(cands)))]
            acc[np.ix_(ys, xs)] += p * weight[..., None]
            wsum[np.ix_(ys, xs)] += weight
    return match_color(np.clip(acc / wsum[..., None], 0, 255), ref)


def main():
    map_dir, out_dir = sys.argv[1:3]
    prefix = sys.argv[3] if len(sys.argv) > 3 else ""
    os.makedirs(out_dir, exist_ok=True)
    rng = np.random.default_rng(1944)

    terrain, (w, h) = cm.load_terrain(map_dir)
    art = cm.load_art(map_dir).convert("RGB")
    img = np.asarray(art)[: h * TILE, : w * TILE]
    tiles = cm.tile_mean(art, w, h)
    buildings = buildings_mask(map_dir, w, h)
    # Shadows: also searched on roads (tree shadows), buildings excluded from the baseline
    t2 = terrain.copy()
    t2[buildings & (terrain == "Concrete")] = "Building"
    cm.SHADOW_NATURES = tuple(cm.SHADOW_NATURES) + ("Concrete", "Hedge", "LightUnderbrush")
    shadows = cm.shadow_mask(t2, tiles)
    print(f"map {w}x{h} tiles, shadows {shadows.mean() * 100:.1f}%, building tiles {buildings.mean() * 100:.1f}%")

    def up(m):
        return np.repeat(np.repeat(m, TILE, 0), TILE, 1)

    report = []
    for name, natures, mode, opt in CLASSES:
        cls = np.isin(terrain, natures)
        ref = tiles[cls & ~shadows].mean(0) if (cls & ~shadows).any() else tiles[cls].mean(0)
        base = cls & ~shadows
        if opt.get("no_buildings"):
            base &= ~buildings
            ref = tiles[base].mean(0)
        mask = erode(base, opt["erode"])
        if "exclude_near" in opt:
            other, r = opt["exclude_near"]
            mask &= ~dilate(np.isin(terrain, other), r)
        if "region" in opt:
            # Wide (compact) areas = morphological opening; thin areas (tracks) = the rest
            wide = dilate(erode(base, 3), 3)
            mask &= wide if opt["region"] == "wide" else ~wide
        outputs = []
        if mode == "square":
            mpx = up(mask)
            cands = []
            while len(cands) < opt.get("candidates", 10):
                best = largest_square(mpx, opt["max_size"])
                if not best or best[0] < opt["min_size"]:
                    break
                k, y, x = best
                sample = img[y : y + k, x : x + k]
                cands.append((sample_score(sample, ref), k, y, x))
                # Exclude this square (and around it) for the next candidates
                mpx[max(0, y - k // 4) : y + k + k // 4, max(0, x - k // 4) : x + k + k // 4] = False
            cands.sort(key=lambda c: c[0])
            cands = [c for c in cands if c[0] <= opt.get("max_score", 1e9)]
            for score, k, y, x in cands[: opt["variants"]]:
                path = os.path.join(out_dir, f"{prefix}{name}_{letters(len(outputs))}.png")
                sample = img[y : y + k, x : x + k]
                save_square(despeckle(sample) if opt.get("despeckle") else sample, path, ref=ref)
                outputs.append((path, f"square {k}px at px ({x},{y}), score {score:.1f} (best {len(outputs) + 1} of {len(cands)})"))
            if len(outputs) < opt["variants"] and "quilt" in opt:
                # Not enough clean large squares: complete with quilted variants
                mode = "quilt"
                opt = dict(opt, **opt["quilt"])
        if mode == "rows":
            cands, sources = [], []
            for comp in components(mask):
                if len(comp) < 200:
                    continue
                y0, x0 = comp.min(0)
                y1, x1 = comp.max(0) + 1
                cmask = np.zeros((y1 - y0, x1 - x0), bool)
                cmask[comp[:, 0] - y0, comp[:, 1] - x0] = True
                mpx = up(cmask)
                crop = img[y0 * TILE : y1 * TILE, x0 * TILE : x1 * TILE]
                lum = crop.astype(np.float64).mean(2)
                theta, coh = rows_angle(lum, mpx)
                # Rotate so that the gradient is vertical (rows horizontal)
                best = None
                for rot in (90 - theta, -90 - theta, theta - 90, theta + 90):
                    rimg = Image.fromarray(crop).rotate(rot, resample=Image.BICUBIC, expand=True)
                    rmask = Image.fromarray((mpx * 255).astype(np.uint8)).rotate(rot, resample=Image.NEAREST, expand=True)
                    rl = np.asarray(rimg, np.float64).mean(2)
                    rm = np.asarray(rmask) > 127
                    t2_, _ = rows_angle(rl, erode(rm, 2))
                    err = abs(abs(t2_) - 90)
                    if best is None or err < best[0]:
                        best = (err, rot, np.asarray(rimg), rm)
                err, rot, rimg, rm = best
                sources.append((rimg, rm))
                sq = largest_square(rm, opt["max_size"])
                if sq and sq[0] >= opt["min_size"]:
                    cands.append((sq[0], sq, rimg, rot, coh, (int(x0) * TILE, int(y0) * TILE)))
            cands.sort(key=lambda c: -c[0])
            for k, (yy, xx), rimg, rot, coh, origin in [(c[0], c[1][1:], c[2], c[3], c[4], c[5]) for c in cands[: opt["variants"]]]:
                path = os.path.join(out_dir, f"{prefix}{name}_{letters(len(outputs))}.png")
                save_square(rimg[yy : yy + k, xx : xx + k], path, rows=True, ref=ref)
                outputs.append((path, f"field at px {origin}, rotated {rot:.0f} deg (rows horizontal, coherence {coh:.2f}), square {k}px"))
            while len(outputs) < opt["variants"]:
                # Not enough large fields: quilt patches of all the fields, rotated rows horizontal
                out = quilt(sources, opt["patch"], opt["overlap"], 256, rng, ref, rotate=False, keep=0.6)
                if out is None:
                    break
                path = os.path.join(out_dir, f"{prefix}{name}_{letters(len(outputs))}.png")
                Image.fromarray(out.round().astype(np.uint8)).save(path)
                outputs.append((path, f"quilt of {opt['patch']}px patches of {len(sources)} fields rotated rows horizontal"))
        if mode == "quilt":
            mpx = up(mask)
            while len(outputs) < opt["variants"]:
                out = quilt([(img, mpx)], opt["patch"], opt["overlap"], opt["size"], rng, ref,
                            inside=opt.get("inside", 1.0), keep=opt.get("keep", 0.5),
                            rotate=opt.get("rotate", True), typical=opt.get("typical", 3.0))
                if out is None:
                    break
                path = os.path.join(out_dir, f"{prefix}{name}_{letters(len(outputs))}.png")
                Image.fromarray(out.round().astype(np.uint8)).save(path)
                outputs.append((path, f"quilt of {opt['patch']}px patches ({mpx.sum() // 25} source tiles)"))
        for path, how in outputs:
            mean = np.asarray(Image.open(path).convert("RGB"), np.float64).reshape(-1, 3).mean(0)
            line = (f"{os.path.basename(path):<14} {'+'.join(natures):<12} mean ({mean[0]:3.0f},{mean[1]:3.0f},{mean[2]:3.0f})"
                    f" vs nature ({ref[0]:3.0f},{ref[1]:3.0f},{ref[2]:3.0f})  {how}")
            report.append(line)
            print(line, flush=True)
        if not outputs:
            print(f"{name}: no area large enough", flush=True)
    return report


if __name__ == "__main__":
    main()
