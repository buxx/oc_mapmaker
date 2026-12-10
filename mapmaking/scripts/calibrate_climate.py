#!/usr/bin/env python3
"""Calibrate the material tints of a climate pack so that a generated map gets the colors of a
reference (hand made) map.

Usage: python3 -I mapmaking/scripts/calibrate_climate.py <reference_map_dir> <generated_map_dir>
           <climate.toml> [strength]

Painted shadows of the reference (absent from vector data) are detected and excluded.
For each material below, the mean color of the reference map is measured on the tiles of the
associated reference nature, and compared to the generated map on the same tiles. The material
`tint` is multiplied by (reference / generated) ** strength (default 0.8), per channel.
Run generation + calibration a few times: layers overlap (shadows, margins...) so it converges
progressively. Requires numpy and Pillow.
"""
import os
import re
import sys

import numpy as np
from PIL import Image

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from compare_maps import load_art, load_terrain, shadow_mask, tile_mean  # noqa: E402

Image.MAX_IMAGE_PIXELS = None

# material -> reference nature used to measure it
MATERIALS = {
    "grass": "ShortGrass",
    "meadow": "ShortGrass",
    "residential": "ShortGrass",
    "crops": "MiddleGrass",
    "wheat": "HighGrass",
    "field": "HighGrass",
    "canopy": "Underbrush",
    "scrub": "LightUnderbrush",
    "dirt": "Dirt",
    "field_margin": "Dirt",
    "hedge": "Hedge",
    "trench": "Trench",
}
MIN_TILES = 200


def set_tint(text, material, tint):
    """Set `tint = [...]` in the `[materials.<material>]` section."""
    header = f"[materials.{material}]"
    start = text.find(header + "\n")
    if start < 0:
        return text, False
    end = text.find("\n[", start + len(header))
    end = len(text) if end < 0 else end + 1
    section = text[start:end]
    line = "tint = [" + ", ".join(f"{v:.3f}" for v in tint) + "]"
    if re.search(r"^tint = \[.*\]$", section, re.M):
        section = re.sub(r"^tint = \[.*\]$", line, section, flags=re.M)
    else:
        section = section.rstrip("\n") + "\n" + line + "\n"
    return text[:start] + section + text[end:], True


def get_tint(text, material):
    header = f"[materials.{material}]"
    start = text.find(header + "\n")
    if start < 0:
        return None
    end = text.find("\n[", start + len(header))
    section = text[start:] if end < 0 else text[start:end]
    m = re.search(r"^tint = \[([^\]]*)\]$", section, re.M)
    return [float(v) for v in m.group(1).split(",")] if m else [1.0, 1.0, 1.0]


def main():
    ref_dir, gen_dir, climate = sys.argv[1:4]
    strength = float(sys.argv[4]) if len(sys.argv) > 4 else 0.8
    ref_t, (w, h) = load_terrain(ref_dir)
    rt = tile_mean(load_art(ref_dir), w, h)
    gt = tile_mean(load_art(gen_dir), w, h)
    # Shadows painted in the reference are not in vector data: not used to calibrate
    lit = ~shadow_mask(ref_t, rt)
    text = open(climate).read()
    for material, nature in MATERIALS.items():
        tint = get_tint(text, material)
        if tint is None:
            continue
        sel = (ref_t == nature) & lit
        if sel.sum() < MIN_TILES:
            continue
        ratio = rt[sel].mean(0) / np.maximum(gt[sel].mean(0), 1.0)
        factor = np.clip(ratio ** strength, 0.7, 1.4)
        new = np.clip(np.array(tint) * factor, 0.2, 3.0)
        text, _ = set_tint(text, material, new)
        print(f"{material:<14} ({nature:<15}) ratio {np.round(ratio, 3)} tint {np.round(tint, 3)} -> {np.round(new, 3)}")
    open(climate, "w").write(text)


if __name__ == "__main__":
    main()
