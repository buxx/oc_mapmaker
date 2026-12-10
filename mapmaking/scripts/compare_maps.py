#!/usr/bin/env python3
"""Compare a generated OpenCombat map with a reference (hand made) map.

Usage: python3 -I mapmaking/scripts/compare_maps.py <reference_map_dir> <generated_map_dir> <report_dir>

Both directories contain `world.tmx`, `terrain.tsx`, `background.png` (same size).
Writes in <report_dir>:
- `report.txt`: terrain natures agreement (confusion, IoU), colors per reference nature,
  texture detail per nature, global image distances.
- `side_<name>.png`: reference | generated crops, `overview.png`: both maps downscaled.
Requires numpy and Pillow only.
"""
import os
import re
import sys

import numpy as np
from PIL import Image

Image.MAX_IMAGE_PIXELS = None

# Crops (x, y, w, h) in pixels for side by side views (Dieppe-ish layout, clamped to the map)
CROPS = {
    "village": (1500, 1000, 1000, 1000),
    "orchard_houses": (400, 400, 1000, 1000),
    "trenches": (700, 1600, 1000, 800),
    "forest_road": (1300, 2800, 1000, 1000),
    "fields_west": (0, 1400, 800, 1200),
    "east_houses": (2400, 1300, 1055, 1000),
    "south_east": (2400, 3200, 1055, 1020),
}


def tmx_layer(text, name):
    m = re.search(r'<layer id="\d+" name="' + name + r'"[^>]*>\s*<data encoding="csv">(.*?)</data>', text, re.S)
    if not m:
        return None
    return np.array([int(x) for x in m.group(1).replace("\n", "").split(",") if x.strip()], np.int64)


def tmx_size(text):
    tag = re.search(r"<map [^>]*>", text).group(0)
    return int(re.search(r' width="(\d+)"', tag).group(1)), int(re.search(r' height="(\d+)"', tag).group(1))


def natures(map_dir, text):
    """gid -> nature name for the terrain tileset."""
    m = re.search(r'<tileset firstgid="(\d+)" source="([^"]+)"', text)
    firstgid, source = int(m.group(1)), m.group(2)
    tsx = open(os.path.join(map_dir, source)).read()
    out = {}
    for tid, name in re.findall(r'<tile id="(\d+)">\s*<properties>\s*<property name="ID" value="([^"]+)"', tsx):
        out[firstgid + int(tid)] = name
    return out


def load_terrain(map_dir):
    text = open(os.path.join(map_dir, "world.tmx")).read()
    w, h = tmx_size(text)
    gids = tmx_layer(text, "terrain").reshape(h, w)
    names = natures(map_dir, text)
    return np.vectorize(lambda g: names.get(g, "?"))(gids), (w, h)


def load_art(map_dir):
    """Background with buildings exteriors (roofs, own layer `exteriors.png`) over it."""
    img = Image.open(os.path.join(map_dir, "background.png")).convert("RGBA")
    exteriors = os.path.join(map_dir, "exteriors.png")
    if os.path.isfile(exteriors):
        img = Image.alpha_composite(img, Image.open(exteriors).convert("RGBA"))
    return img


def tile_mean(img, w, h):
    """Average RGB per 5x5 tile."""
    a = np.asarray(img.convert("RGB"), np.float32)[: h * 5, : w * 5]
    return a.reshape(h, 5, w, 5, 3).mean(axis=(1, 3))


def tile_detail(img, w, h):
    """Luminance std dev inside each 5x5 tile (fine texture detail)."""
    a = np.asarray(img.convert("L"), np.float32)[: h * 5, : w * 5]
    return a.reshape(h, 5, w, 5).std(axis=(1, 3))


# Natures where painted shadows are searched (open ground). Forests and hedges are dark by nature.
SHADOW_NATURES = ("ShortGrass", "MiddleGrass", "HighGrass", "Dirt", "Trench", "Barbed")
SHADOW_RATIO = 0.84


def box_blur(a, r):
    """Box blur (radius r cells) of a 2D array, edges clamped."""
    if r < 1:
        return a.copy()
    p = np.pad(a, r, mode="edge").astype(np.float64)
    c = p.cumsum(0)
    c = np.vstack([np.zeros((1, c.shape[1])), c])
    v = (c[2 * r + 1 :] - c[: -2 * r - 1]) / (2 * r + 1)
    c = v.cumsum(1)
    c = np.hstack([np.zeros((c.shape[0], 1)), c])
    return (c[:, 2 * r + 1 :] - c[:, : -2 * r - 1]) / (2 * r + 1)


def shadow_mask(terrain, tiles_rgb):
    """Painted shadows of a hand made map (tree/building shadows drawn in the art, absent from
    vector data): tiles of open ground clearly darker than the same nature around them.

    Luminance is smoothed over ~2 m (texture noise), compared to a robust local baseline of
    the same nature (normalized blur over ~30 m, shadows excluded at the 2nd pass)."""
    lum = tiles_rgb.mean(2)
    smooth = box_blur(lum, 1)
    shadow = np.zeros(lum.shape, bool)
    for nature in SHADOW_NATURES:
        sel = terrain == nature
        if sel.sum() < 100:
            continue
        weight = sel.astype(np.float64)
        for _ in range(2):
            base = box_blur(smooth * weight, 15) / np.maximum(box_blur(weight, 15), 1e-6)
            dark = sel & (smooth < base * SHADOW_RATIO)
            weight = (sel & ~dark).astype(np.float64)
        shadow |= dark
    # Grow a little (soft shadow borders)
    return box_blur(shadow.astype(np.float64), 1) > 0.2


def block_mean(a, k):
    h, w = a.shape[0] // k * k, a.shape[1] // k * k
    a = a[:h, :w]
    return a.reshape(h // k, k, w // k, k, *a.shape[2:]).mean(axis=(1, 3))


def main():
    ref_dir, gen_dir, out = sys.argv[1:4]
    os.makedirs(out, exist_ok=True)
    ref_t, (w, h) = load_terrain(ref_dir)
    gen_t, size = load_terrain(gen_dir)
    lines = []
    if size != (w, h):
        lines.append(f"WARNING: size differs {size} vs {(w, h)}")
        gw, gh = min(w, size[0]), min(h, size[1])
        ref_t, gen_t, w, h = ref_t[:gh, :gw], gen_t[:gh, :gw], gw, gh

    # Natures
    acc = (ref_t == gen_t).mean()
    lines.append(f"Terrain nature agreement: {acc * 100:.1f}% of {w}x{h} tiles")
    classes = sorted(set(np.unique(ref_t)) | set(np.unique(gen_t)))
    lines.append(f"{'nature':<18}{'ref %':>8}{'gen %':>8}{'IoU %':>8}  most generated as")
    ious = []
    for c in classes:
        r, g = ref_t == c, gen_t == c
        union = (r | g).sum()
        iou = (r & g).sum() / union if union else 1.0
        if r.sum():
            ious.append((iou, r.mean()))
        vals, counts = np.unique(gen_t[r], return_counts=True)
        top = ", ".join(f"{v} {n / max(r.sum(), 1) * 100:.0f}%" for v, n in sorted(zip(vals, counts), key=lambda x: -x[1])[:3])
        lines.append(f"{c:<18}{r.mean() * 100:8.2f}{g.mean() * 100:8.2f}{iou * 100:8.1f}  {top}")
    miou = np.mean([i for i, _ in ious])
    lines.append(f"Mean IoU (reference natures): {miou * 100:.1f}%")

    # Colors
    ref_img = load_art(ref_dir)
    gen_img = load_art(gen_dir)
    rt, gt = tile_mean(ref_img, w, h), tile_mean(gen_img, w, h)
    rd, gd = tile_detail(ref_img, w, h), tile_detail(gen_img, w, h)
    shadows = shadow_mask(ref_t, rt)
    lines.append("")
    lines.append(
        f"Painted shadows detected in reference: {shadows.mean() * 100:.1f}% of tiles "
        "(excluded from colors comparison: not in vector data)"
    )
    Image.fromarray(np.where(shadows[..., None], [255, 0, 255], rt).astype(np.uint8)).save(
        os.path.join(out, "reference_shadows.png")
    )
    lines.append("Colors per reference nature, without shadows (mean RGB ref -> gen, luminance detail ref -> gen)")
    for c in classes:
        r = (ref_t == c) & ~shadows
        if r.sum() < 50:
            continue
        rc, gc = rt[r].mean(0), gt[r].mean(0)
        lines.append(
            f"{c:<18} ({rc[0]:5.0f},{rc[1]:5.0f},{rc[2]:5.0f}) -> ({gc[0]:5.0f},{gc[1]:5.0f},{gc[2]:5.0f})"
            f"  diff {np.abs(rc - gc).mean():5.1f}   detail {rd[r].mean():5.1f} -> {gd[r].mean():5.1f}"
        )
    lines.append("")
    lit = (~shadows).astype(np.float64)[..., None]
    for k, label in [(1, "1 m"), (4, "4 m"), (16, "16 m")]:
        weight = block_mean(lit, k)
        d = (np.abs(block_mean(rt * lit, k) - block_mean(gt * lit, k)).mean(2, keepdims=True) / np.maximum(weight, 1e-6))
        d = (d * (weight > 0.5)).sum() / max((weight > 0.5).sum(), 1)
        lines.append(f"Mean abs RGB difference at {label:>5} resolution (no shadows): {d:6.2f}")
    lines.append(f"Global mean RGB ref {rt.reshape(-1, 3).mean(0).round(1)} gen {gt.reshape(-1, 3).mean(0).round(1)}")
    lines.append(f"Global luminance std ref {rt.mean(2).std():.1f} gen {gt.mean(2).std():.1f}")
    report = "\n".join(lines)
    open(os.path.join(out, "report.txt"), "w").write(report + "\n")
    print(report)

    # Images
    W, H = ref_img.size
    for name, (x, y, cw, ch) in CROPS.items():
        x, y = min(x, max(W - cw, 0)), min(y, max(H - ch, 0))
        box = (x, y, min(x + cw, W), min(y + ch, H))
        a, b = ref_img.crop(box).convert("RGB"), gen_img.crop(box).convert("RGB")
        side = Image.new("RGB", (a.width * 2 + 10, a.height), (255, 0, 255))
        side.paste(a, (0, 0))
        side.paste(b, (a.width + 10, 0))
        side.thumbnail((1600, 1600))
        side.save(os.path.join(out, f"side_{name}.png"))
    small = (W // 5, H // 5)
    ov = Image.new("RGB", (small[0] * 2 + 10, small[1]), (255, 0, 255))
    ov.paste(ref_img.convert("RGB").resize(small, Image.BOX), (0, 0))
    ov.paste(gen_img.convert("RGB").resize(small, Image.BOX), (small[0] + 10, 0))
    ov.save(os.path.join(out, "overview.png"))


if __name__ == "__main__":
    main()
