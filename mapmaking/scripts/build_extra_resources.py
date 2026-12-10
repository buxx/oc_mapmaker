#!/usr/bin/env python3
"""Build extra oc_mapmaker resources (fields, meadows, tracks, hedges, bushes, craters...)
from the Close Combat community modding share (see fetch_resources.py), on top of
build_resources.py.

Usage: python3 -I mapmaking/scripts/build_extra_resources.py [downloads_dir] [resources_dir]

Requires ImageMagick (`magick`), Pillow, and GIMP 3 (`gimp-console`, only to read the Paint Shop
Pro tubes `*.tub` and the layers of `objects.psd` that ImageMagick / Pillow cannot decode).
All sources are already at Close Combat map scale (5 px/m) unless a scale factor is given.
Credits: mapmaking/CREDITS.md.
"""
import importlib.util
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
from collections import deque

from PIL import Image, ImageChops, ImageFilter

HERE = os.path.dirname(os.path.abspath(__file__))
DOWNLOADS = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "downloads", "filedn")
RESOURCES = sys.argv[2] if len(sys.argv) > 2 else os.path.join(HERE, "..", "resources")

# Reuse helpers of build_resources.py (loaded by path: `python3 -I` does not add HERE to sys.path)
sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location("build_resources", os.path.join(HERE, "build_resources.py"))
base = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(base)

CC = "Textures/CC textures/"
SCHNELL = CC + "Schnellemeyer's texture collection/"
MAPTEX = SCHNELL + "map_textures/"
TUBES = SCHNELL + "map tubes/"
OBJECTS = SCHNELL + "objects/objects.psd"
MORTAR = "Tutorials/Mapmaking/MortarCrater/"

# destination (relative to resources/textures) -> (source relative to downloads, scale, crop box)
TEXTURES = {
    # Fields and gardens
    "field/wheat_b.png": (MAPTEX + "Wheat Field  Texture.tga", 1.0, None),
    "field/wheat_c.png": (MAPTEX + "drygrass SD.PSD", 1.0, None),
    "field/crops_d.png": (MAPTEX + "Plowed Green.tga", 1.0, None),
    "field/crops_e.png": (MAPTEX + "Plowed Brown.tga", 1.0, None),
    "field/crops_f.png": (MAPTEX + "curvedfield04_01.bmp", 1.0, "curved"),
    "field/crops_g.png": (MAPTEX + "curvedfield02_01.bmp", 1.0, "curved"),
    "field/crops_h.png": (MAPTEX + "curvedfield01_01.bmp", 1.0, "curved"),
    "field/plowed_c.png": (MAPTEX + "curvedfield03_01.bmp", 1.0, "curved"),
    "field/garden_a.png": (MAPTEX + "field01.TGA", 1.0, None),
    "field/garden_b.png": (MAPTEX + "field02.TGA", 1.0, None),
    "field/garden_c.png": (MAPTEX + "field03.TGA", 1.0, (3, 0, 120, 262)),
    "field/garden_d.png": (MAPTEX + "field04.TGA", 1.0, (0, 2, 140, 294)),
    # Grass, meadows
    "grass/meadow_d.png": (MAPTEX + "highgrass01.PCT", 1.0, None),
    "grass/meadow_e.png": (MAPTEX + "highgrass_lighter01.PCT", 1.0, None),
    "grass/long_d.png": (MAPTEX + "highgrass_darker01.PCT", 1.0, None),
    "grass/long_e.png": (MAPTEX + "highgrass03.PCT", 1.0, None),
    "grass/green_e.png": (MAPTEX + "shortgrass01.PCT", 1.0, None),
    "grass/green_f.png": (MAPTEX + "shortgrass02.PCT", 1.0, (0, 0, 512, 512)),
    "grass/green_g.png": (MAPTEX + "Grass Texture.tga", 1.0, None),
    "grass/rough_a.png": (MAPTEX + "GrassRough.tga", 1.0, None),
    "grass/dry_d.png": (MAPTEX + "GrassRoughDead.tga", 1.0, None),
    "grass/flowers_a.png": (CC + "Other/Grass/BOB4.JPG", 1.0, None),
    # Ground, tracks
    "ground/track_b.png": (MAPTEX + "road01_01.PCT", 1.0, None),
    "ground/track_c.png": (MAPTEX + "darkroad01_01.PCT", 1.0, None),
    "ground/dirt_d.png": (MAPTEX + "dirt01.PCT", 1.0, None),
    "ground/dirt_e.png": (MAPTEX + "packed_dirt SD.PSD", 1.0, None),
    "ground/dry_dirt_a.png": (MAPTEX + "dried_dirt01.PCT", 1.0, None),
    "ground/trench_a.png": (MAPTEX + "trenchdirt01.tga", 1.0, None),
    "ground/mud_c.png": (MAPTEX + "riverbed01_01.PCT", 1.0, None),
    # Paved: flagstones and pebbles drawn ~2x too big for 5 px/m
    "paved/flagstones_a.png": (MAPTEX + "flagstones.PCT", 0.5, None),
    "paved/pebbles_a.png": (CC + "Dodam's/Paved road/pebbles1.psd", 0.5, None),
    # Vegetation (hedge / scrub foliage)
    "vegetation/scrub_a.png": (MAPTEX + "ScrubTxtr2.tga", 1.0, None),
    "vegetation/scrub_b.png": (MAPTEX + "ScrubTxtr3.tga", 1.0, None),
    "vegetation/brush_light_a.png": (MAPTEX + "forestbrush_light01_01.PCT", 1.0, None),
    "vegetation/understory_a.png": (MAPTEX + "forest_understory01_01.PSD", 1.0, None),
    # Roofs (Dodam straw roofs, same 0.5 scale as thatch_a/b)
    "roof/thatch_c.png": (SCHNELL + "Roofs etc/dodamstrawroof1.png", 0.5, None),
    "roof/thatch_d.png": (SCHNELL + "Roofs etc/dodamstrawroof9.png", 0.5, None),
    # Rubble / rough stone (Dodam texture of the mortar crater tutorial)
    "rubble/rubble_b.png": (MORTAR + "tekstura117.psd", 1.0, None),
}

# Crater decals (opaque sources on grass): radial alpha fade -> resources/decals
DECALS_RADIAL = {
    "crater_a.png": CC + "Other/Bomb1.psd",
    "crater_b.png": CC + "Other/Bomb2.psd",
    "crater_big_a.png": MORTAR + "Big crater.psd",
}

# objects.psd layers (transparent sprites) -> resources/decals
OBJECT_DECALS = {
    "trees": None,  # handled by extract_object_trees
    "trench": "trench_a.png",
    "weaponpit": "weapon_pit_a.png",
    "big shell hole": "shell_hole_a.png",
    "small shell hole": "shell_hole_b.png",
}

TUBE_FILES = ["Hedges.tub"]

GIMP_SCRIPT = r"""
import json, os
from gi.repository import Gimp, Gio
job = json.loads(os.environ["OC_GIMP_JOB"])
def load(path):
    return Gimp.file_load(Gimp.RunMode.NONINTERACTIVE, Gio.File.new_for_path(path))
def save(img, path):
    Gimp.file_save(Gimp.RunMode.NONINTERACTIVE, img, Gio.File.new_for_path(path), None)
for src, dst in job["merge"]:
    img = load(src)
    img.merge_visible_layers(Gimp.MergeType.CLIP_TO_IMAGE)
    save(img, dst)
for src, layers in job["layers"]:
    img = load(src)
    for layer in img.get_layers():
        name = layer.get_name().strip()
        if name not in layers:
            continue
        out = Gimp.Image.new(layer.get_width(), layer.get_height(), Gimp.ImageBaseType.RGB)
        copy = Gimp.Layer.new_from_drawable(layer, out)
        out.insert_layer(copy, None, 0)
        copy.set_offsets(0, 0)
        copy.set_visible(True)
        save(out, layers[name])
"""


def gimp_export(tmp):
    """Convert PSP tubes and objects.psd layers to PNG with GIMP. Returns {key: png path}."""
    outputs = {}
    merge = []
    for tube in TUBE_FILES:
        src = os.path.join(tmp, tube.replace(" ", "_").replace(".tub", ".psp"))
        shutil.copy(os.path.join(DOWNLOADS, TUBES, tube), src)  # GIMP picks the loader by extension
        dst = src[:-4] + ".png"
        merge.append((src, dst))
        outputs[tube] = dst
    layers = {}
    for name in OBJECT_DECALS:
        layers[name] = os.path.join(tmp, "objects_" + name.replace(" ", "_") + ".png")
        outputs[name] = layers[name]
    job = {"merge": merge, "layers": [(os.path.join(DOWNLOADS, OBJECTS), layers)]}
    script = os.path.join(tmp, "gimp_job.py")
    with open(script, "w") as f:
        f.write(GIMP_SCRIPT)
    env = dict(os.environ, OC_GIMP_JOB=json.dumps(job))
    subprocess.run(
        ["gimp-console", "-i", "--quit", "--batch-interpreter", "python-fu-eval",
         "-b", f"exec(open({script!r}).read())"],
        check=True, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=600)
    missing = [k for k, v in outputs.items() if not os.path.isfile(v)]
    if missing:
        raise RuntimeError(f"GIMP export failed for {missing}")
    return outputs


def curved_crop(image):
    """curvedfield*.bmp: a curved field strip on black: keep a rectangle inside the strip."""
    w, h = image.size
    px = image.load()
    best = None
    for margin in (0.1, 0.2, 0.3):
        lefts, rights = [], []
        for y in range(int(h * margin), int(h * (1 - margin))):
            inside = [x for x in range(w) if sum(px[x, y][:3]) > 40]
            if inside:
                lefts.append(inside[0])
                rights.append(inside[-1])
        left, right = max(lefts) + 6, min(rights) - 6
        box = (left, int(h * margin) + 6, right, int(h * (1 - margin)) - 6)
        if right - left >= 64:
            best = box
            break
    if best is None:
        raise RuntimeError("no field rectangle found")
    return image.crop(best)


def to_png(src, dst):
    """Like build_resources.magick_to_png, but TGA alpha is ignored (often an empty channel)."""
    if src.lower().endswith(".tga"):
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        subprocess.run(["magick", src, "-alpha", "off", dst], check=True)
    else:
        base.magick_to_png(src, dst)


def build_textures():
    textures = os.path.join(RESOURCES, "textures")
    for dst, (src, scale, crop) in TEXTURES.items():
        path = os.path.join(textures, dst)
        to_png(os.path.join(DOWNLOADS, src), path)
        if crop:
            image = Image.open(path).convert("RGB")
            image = curved_crop(image) if crop == "curved" else image.crop(crop)
            image.save(path)
        if scale != 1.0:
            base.rescale(path, scale)
        base.tileable(path, force="dodamstraw" not in src)
        print(f"{dst} <- {src}")


def radial_decal(src, dst, inner=0.55):
    """Opaque crater picture -> decal with a soft round alpha (opaque center, transparent rim)."""
    tmp = dst + ".tmp.png"
    base.magick_to_png(src, tmp)
    image = Image.open(tmp).convert("RGBA")
    os.remove(tmp)
    w, h = image.size
    alpha = Image.new("L", (w, h))
    px = alpha.load()
    cx, cy, r = (w - 1) / 2, (h - 1) / 2, min(w, h) / 2
    for y in range(h):
        for x in range(w):
            d = (((x - cx) ** 2 + (y - cy) ** 2) ** 0.5) / r
            t = 1.0 if d <= inner else max(0.0, 1.0 - (d - inner) / (1.0 - inner))
            px[x, y] = int(255 * t * t * (3 - 2 * t))
    image.putalpha(alpha)
    image.save(dst)


def components(mask):
    """4-connected components of a binary L image -> list of bounding boxes and pixel lists."""
    w, h = mask.size
    m = mask.load()
    seen = set()
    result = []
    for y in range(h):
        for x in range(w):
            if not m[x, y] or (x, y) in seen:
                continue
            queue = deque([(x, y)])
            seen.add((x, y))
            pixels = []
            while queue:
                px, py = queue.popleft()
                pixels.append((px, py))
                for nx, ny in ((px + 1, py), (px - 1, py), (px, py + 1), (px, py - 1)):
                    if 0 <= nx < w and 0 <= ny < h and m[nx, ny] and (nx, ny) not in seen:
                        seen.add((nx, ny))
                        queue.append((nx, ny))
            xs = [p[0] for p in pixels]
            ys = [p[1] for p in pixels]
            result.append(((min(xs), min(ys), max(xs) + 1, max(ys) + 1), pixels))
    return result


def strip_shadow(sprite):
    """Remove the baked semi transparent black shadow (and trunk line) of a CC sprite."""
    sprite = sprite.convert("RGBA")
    px = sprite.load()
    w, h = sprite.size
    for y in range(h):
        for x in range(w):
            r, g, b, a = px[x, y]
            if a < 200 and max(r, g, b) < 60:
                px[x, y] = (0, 0, 0, 0)
    return sprite


def crown_sprites(image, min_size):
    """Split a sprite sheet (shadows removed) into sprites: opened opaque mask -> components."""
    opaque = image.getchannel("A").point(lambda a: 255 if a >= 200 else 0)
    # Opening removes thin trunk lines between crown and shadow
    opened = opaque.filter(ImageFilter.MinFilter(3)).filter(ImageFilter.MaxFilter(3))
    sprites = []
    for (x0, y0, x1, y1), pixels in components(opened):
        if x1 - x0 < min_size or y1 - y0 < min_size:
            continue
        box = (max(0, x0 - 1), max(0, y0 - 1), min(image.size[0], x1 + 1), min(image.size[1], y1 + 1))
        sprite = image.crop(box)
        # keep only pixels near this component (drop parts of neighbours)
        keep = Image.new("L", sprite.size)
        kp = keep.load()
        for px_, py_ in pixels:
            kp[px_ - box[0], py_ - box[1]] = 255
        keep = keep.filter(ImageFilter.MaxFilter(3))
        alpha = Image.composite(sprite.getchannel("A"), Image.new("L", sprite.size), keep)
        sprite.putalpha(alpha)
        sprites.append((box, sprite))
    return sprites


def save_sprite(sprite, path):
    bbox = sprite.getchannel("A").point(lambda a: 255 if a > 20 else 0).getbbox()
    if bbox:
        sprite.crop(bbox).save(path)


def is_duplicate(sprite, others, tolerance=6.0):
    """Whether `sprite` matches one of `others` (same size +-4 px, shifted by up to 2 px)."""
    sprite = sprite.convert("RGBA")
    w, h = sprite.size
    for other in others:
        if abs(other.size[0] - w) > 4 or abs(other.size[1] - h) > 4:
            continue
        for dx in range(-2, 3):
            for dy in range(-2, 3):
                shifted = Image.new("RGBA", (w, h))
                shifted.paste(other, (dx, dy))
                diff = ImageChops.difference(sprite, shifted).convert("L")
                if sum(diff.getdata()) / (w * h) < tolerance:
                    return True
    return False


def existing_trees():
    """Tree sprites made by build_resources.py (to skip duplicates found in other packs)."""
    trees = os.path.join(RESOURCES, "trees")
    return [Image.open(os.path.join(trees, f)).convert("RGBA") for f in sorted(os.listdir(trees))
            if f.endswith(".png") and not f.startswith(("objects_", "hedge_row_"))]


def extract_object_trees(exports):
    """objects.psd "trees" layer: CC trees and a hedge row with baked shadows (some repeated)."""
    trees = os.path.join(RESOURCES, "trees")
    layer = strip_shadow(Image.open(exports["trees"]))
    sprites = sorted(crown_sprites(layer, 8), key=lambda s: (s[0][1] // 40, s[0][0]))
    count = {}
    known = existing_trees()
    for box, sprite in sprites:
        bbox = sprite.getchannel("A").point(lambda a: 255 if a > 20 else 0).getbbox()
        sprite = sprite.crop(bbox)
        if is_duplicate(sprite, known):
            continue
        known.append(sprite)
        w, h = sprite.size
        opaque = [p for p in sprite.getdata() if p[3] > 200]
        r, g, b = (sum(p[i] for p in opaque) / len(opaque) for i in range(3))
        if w > 3 * h:
            kind = "objects_hedge"
        elif max(r, g) < 60:
            kind = "objects_conifer"
        elif g >= 0.9 * r:
            kind = "objects_green"
        else:
            kind = "objects_brown"
        count[kind] = count.get(kind, 0) + 1
        save_sprite(sprite, os.path.join(trees, f"{kind}_{count[kind]:02}.png"))
    print(f"objects.psd trees: {count}")


def build_decals(exports):
    decals = os.path.join(RESOURCES, "decals")
    os.makedirs(decals, exist_ok=True)
    for dst, src in DECALS_RADIAL.items():
        radial_decal(os.path.join(DOWNLOADS, src), os.path.join(decals, dst))
        print(f"decals/{dst} <- {src}")
    for name, dst in OBJECT_DECALS.items():
        if dst:
            save_sprite(Image.open(exports[name]).convert("RGBA"), os.path.join(decals, dst))
            print(f"decals/{dst} <- objects.psd layer '{name}'")


def hedge_row_sprite():
    """Crops5.psd: identical hedge (or vine) row strips on a transparent layer: keep one."""
    trees = os.path.join(RESOURCES, "trees")
    with tempfile.TemporaryDirectory() as tmp:
        layer = os.path.join(tmp, "crops5.png")
        subprocess.run(["magick", os.path.join(DOWNLOADS, CC + "Other/Grass/Crops5.psd") + "[1]",
                        "+repage", layer], check=True)
        image = Image.open(layer).convert("RGBA")
    sprites = crown_sprites(image, 10)
    sprites = [s for s in sprites if s[1].size[0] > 3 * s[1].size[1]]
    sprites.sort(key=lambda s: (s[0][1], s[0][0]))
    for index, (_, sprite) in enumerate(sprites[:1]):
        save_sprite(sprite, os.path.join(trees, f"hedge_row_{index + 1:02}.png"))
    print(f"{min(1, len(sprites))} hedge row sprite")


def splat_texture(sprites, path, ground, size=192, count=320, seed=0):
    """Tileable foliage texture: sprites stamped at random with wrap around on a dark ground."""
    rng = random.Random(seed)
    image = Image.new("RGBA", (size, size), ground + (255,))
    for _ in range(count):
        sprite = rng.choice(sprites)
        if rng.random() < 0.5:
            sprite = sprite.transpose(Image.Transpose.FLIP_LEFT_RIGHT)
        sprite = sprite.rotate(rng.choice([0, 90, 180, 270]), expand=True)
        x, y = rng.randrange(size), rng.randrange(size)
        for dx in (-size, 0, size):
            for dy in (-size, 0, size):
                _paste_clipped(image, sprite, x + dx, y + dy)
    image.convert("RGB").save(path)


def _paste_clipped(image, sprite, x, y):
    w, h = sprite.size
    size = image.size[0]
    if x + w <= 0 or y + h <= 0 or x >= size or y >= size:
        return
    box = (max(0, -x), max(0, -y), min(w, size - x), min(h, size - y))
    image.alpha_composite(sprite.crop(box), (max(0, x), max(0, y)))


def build_hedge_textures(hedges):
    """Hedge foliage textures made of Hedges.tub bushes (for [materials.hedge])."""
    out = os.path.join(RESOURCES, "textures", "vegetation")
    rows = {"hedge_a.png": (0, (40, 52, 24)), "hedge_autumn_a.png": (1, (52, 42, 26)),
            "hedge_bare_a.png": (2, (58, 50, 40))}
    for name, (row, ground) in rows.items():
        sprites = []
        for col in range(4, 10):
            cell = hedges.crop((col * 50, row * 50, col * 50 + 50, row * 50 + 50))
            bbox = cell.getchannel("A").getbbox()
            if bbox:
                sprites.append(cell.crop(bbox))
        splat_texture(sprites, os.path.join(out, name), ground, seed=row)
        print(f"vegetation/{name} <- Hedges.tub row {row + 1} (splatted)")


def main():
    os.makedirs(os.path.join(RESOURCES, "trees"), exist_ok=True)
    build_textures()
    with tempfile.TemporaryDirectory() as tmp:
        exports = gimp_export(tmp)
        # Hedges.tub cells are the gs_marcks CC3 tree chart sprites (already in trees/):
        # only used to paint hedge foliage textures
        hedges = Image.open(exports["Hedges.tub"]).convert("RGBA")
        build_hedge_textures(hedges)
        extract_object_trees(exports)
        build_decals(exports)
    hedge_row_sprite()


if __name__ == "__main__":
    main()
