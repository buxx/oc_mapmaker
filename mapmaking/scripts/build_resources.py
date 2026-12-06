#!/usr/bin/env python3
"""Build oc_mapmaker resources (mapmaking/resources/textures, trees) from Close Combat modding
downloads (see fetch_resources.py).

Usage: python3 -I mapmaking/scripts/build_resources.py [downloads_dir] [resources_dir]

Requires ImageMagick (`magick`, to read PSD/PICT/TGA) and Pillow.
Climate packs (`resources/climates/*/climate.toml`) are versioned and reference these files.
"""
import os
import random
import shutil
import subprocess
import sys
import tempfile
import zipfile

from PIL import Image, ImageFilter

HERE = os.path.dirname(os.path.abspath(__file__))
DOWNLOADS = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "downloads")
RESOURCES = sys.argv[2] if len(sys.argv) > 2 else os.path.join(HERE, "..", "resources")

CC = "Textures/CC textures/"
DODAM = CC + "Dodam's/"
SCHNELL = CC + "Schnellemeyer's texture collection/"
MAPTEX = SCHNELL + "map_textures/"

# destination (relative to resources/textures) -> source (relative to downloads)
TEXTURES = {
    # Grass
    "grass/green_a.png": DODAM + "Grass/dodamgrass14.png",
    "grass/green_b.png": DODAM + "Grass/dodamgrass15.png",
    "grass/green_c.png": DODAM + "Grass/dodamgrass16.png",
    "grass/green_d.png": DODAM + "Grass/dodamgrass17.png",
    "grass/meadow_a.png": DODAM + "Grass/dodamgrass24.png",
    "grass/meadow_b.png": DODAM + "Grass/dodamgrass26.png",
    "grass/meadow_c.png": DODAM + "Grass/dodamgrass27.png",
    "grass/long_a.png": DODAM + "Grass/dodamgrass33.png",
    "grass/long_b.png": DODAM + "Grass/dodamgrass34.png",
    "grass/long_c.png": DODAM + "Grass/dodamgrass35.png",
    "grass/patchy_a.png": DODAM + "Grass/dodamgrass18.png",
    "grass/patchy_b.png": DODAM + "Grass/dodamgrass19.png",
    "grass/patchy_c.png": DODAM + "Grass/dodamgrass2.png",
    "grass/dry_a.png": DODAM + "Grass/dodamgrass12.png",
    "grass/dry_b.png": DODAM + "Grass/dodamgrass13.png",
    "grass/dry_c.png": DODAM + "Grass/dodamgrass45.png",
    "grass/sandy_a.png": DODAM + "Grass/dodamgrass113.png",
    "grass/light_snow_a.png": DODAM + "Grass/dodamgrasslightsnow100.png",
    "grass/light_snow_b.png": DODAM + "Grass/dodamgrasslightsnow101.png",
    "grass/steppe_a.png": MAPTEX + "steppegrass01_01.PCT",
    "grass/steppe_b.png": MAPTEX + "steppegrass02_01.PCT",
    # Ground
    "ground/dirt_a.png": DODAM + "Ground  Earth/dodamground20.png",
    "ground/dirt_b.png": DODAM + "Ground  Earth/dodamground22.png",
    "ground/dirt_c.png": DODAM + "Ground  Earth/dodamground12.png",
    "ground/track_a.png": DODAM + "Ground  Earth/dodamground26.png",
    "ground/forest_a.png": DODAM + "Ground  Earth/dodamground29.png",
    "ground/forest_b.png": DODAM + "Ground  Earth/dodamground30.png",
    "ground/forest_c.png": DODAM + "Ground  Earth/dodamground33.png",
    "ground/forest_d.png": DODAM + "Ground  Earth/dodamground34.png",
    "ground/farmyard_a.png": DODAM + "Ground  Earth/dodamground28.png",
    "ground/farmyard_b.png": DODAM + "Ground  Earth/dodamground105.png",
    "ground/gravel_a.png": DODAM + "Ground  Earth/dodamground18.png",
    "ground/gravel_b.png": DODAM + "Ground  Earth/dodamground19.png",
    "ground/gravel_c.png": DODAM + "Ground  Earth/dodamground32.png",
    "ground/plowed_a.png": DODAM + "Ground  Earth/dodamground35.png",
    "ground/plowed_b.png": DODAM + "Ground  Earth/dodamground42.png",
    "ground/mud_a.png": DODAM + "Ground  Earth/dodamground110.png",
    "ground/mud_b.png": DODAM + "Ground  Earth/dodamground124.png",
    "ground/light_a.png": DODAM + "Ground  Earth/dodamground1.png",
    "ground/light_b.png": DODAM + "Ground  Earth/dodamground2.png",
    "ground/winter_mud_a.png": MAPTEX + "wintermud01_01.PSD",
    # Fields
    "field/crops_a.png": CC + "Other/Grass/Crops1.psd",
    "field/crops_b.png": CC + "Other/Grass/Crops2.psd",
    "field/crops_c.png": CC + "Other/Grass/Crops3.psd",
    "field/wheat_a.png": CC + "Other/Grass/Crops4.psd",
    "field/plowed_a.png": MAPTEX + "Field A SD.PSD",
    "field/plowed_b.png": MAPTEX + "Field Ploughed SD.PSD",
    # Vegetation
    "vegetation/leaves_a.png": MAPTEX + "forest_leaves01.PCT",
    "vegetation/brush_a.png": MAPTEX + "forestbrush01_02.PCT",
    "vegetation/brush_dark_a.png": MAPTEX + "forestbrush_dark01_01.PCT",
    # Paved
    "paved/asphalt_a.png": DODAM + "Paved road/dodampavedroad22.png",
    "paved/asphalt_b.png": DODAM + "Paved road/dodampavedroad27.png",
    "paved/asphalt_c.png": DODAM + "Paved road/dodampavedroad3.png",
    "paved/asphalt_d.png": DODAM + "Paved road/dodampavedroad31.png",
    "paved/cobblestone_a.png": DODAM + "Paved road/dodamstoneroad1.png",
    "paved/cobblestone_b.png": DODAM + "Paved road/dodamstoneroad2.png",
    "paved/cobblestone_c.png": DODAM + "Paved road/dodamstoneroad3.png",
    "paved/square_a.png": DODAM + "Paved road/dodampavedroad25.png",
    "paved/square_b.png": DODAM + "Paved road/dodampavedroad18.png",
    "paved/sandy_a.png": DODAM + "Paved road/dodampavedroad4.png",
    # Sand and stone
    "sand/sand_a.png": DODAM + "Stone Sand/dodamsand1.png",
    "sand/sand_b.png": DODAM + "Stone Sand/dodamsand12.png",
    "sand/sand_c.png": DODAM + "Stone Sand/dodamsand2.png",
    "sand/sand_d.png": DODAM + "Stone Sand/dodamsand20.png",
    "sand/bush_a.png": CC + "Other/Sand, Stone/desertsandwithbush.jpg",
    "sand/cracked_a.png": CC + "Other/Sand, Stone/cracked sand.jpg",
    "stone/stone_a.png": DODAM + "Stone Sand/dodamstone1.png",
    "stone/stone_b.png": DODAM + "Stone Sand/dodamstone2.png",
    "stone/stone_c.png": DODAM + "Stone Sand/dodamstone8.png",
    # Water and winter
    "water/green_a.png": DODAM + "Snow Ice Water Rubble/Water/dodamwater4.png",
    "water/green_b.png": DODAM + "Snow Ice Water Rubble/Water/dodamwater6.png",
    "water/green_c.png": DODAM + "Snow Ice Water Rubble/Water/dodamwater7.png",
    "water/blue_a.png": DODAM + "Snow Ice Water Rubble/Water/dodamwater3.png",
    "water/blue_b.png": DODAM + "Snow Ice Water Rubble/Water/dodamwater5.png",
    "water/ice_a.png": DODAM + "Snow Ice Water Rubble/Snow and Ice/dodamice1.png",
    "water/ice_b.png": DODAM + "Snow Ice Water Rubble/Snow and Ice/dodamice3.png",
    "snow/snow_a.png": DODAM + "Snow Ice Water Rubble/Snow and Ice/dodamsnow1.png",
    "snow/snow_b.png": DODAM + "Snow Ice Water Rubble/Snow and Ice/dodamsnow3.png",
    "snow/snow_c.png": DODAM + "Snow Ice Water Rubble/Snow and Ice/dodamsnow4.png",
    "snow/snow_d.png": DODAM + "Snow Ice Water Rubble/Snow and Ice/dodamsnow6.png",
    "snow/dirty_a.png": MAPTEX + "snowy_tree_understory01_01.PCT",
    "snow/dirty_b.png": MAPTEX + "snowy_tree_understory01_02.PCT",
    "snow/dark_a.png": MAPTEX + "dark_snow01_01.PCT",
    "snow/brush_a.png": MAPTEX + "dark_snowy_brush01_01.PCT",
    "rubble/rubble_a.png": DODAM + "Snow Ice Water Rubble/Rubble/dodamrubble5.png",
    # Roofs and floors
    "roof/slate_a.png": SCHNELL + "Roofs etc/01_noires.jpg",
    "roof/slate_b.png": SCHNELL + "Roofs etc/23_gris_f.jpg",
    "roof/slate_c.png": SCHNELL + "Roofs etc/37_melange.jpg",
    "roof/thatch_a.png": SCHNELL + "Roofs etc/dodamstrawroof3.png",
    "roof/thatch_b.png": SCHNELL + "Roofs etc/dodamstrawroof7.png",
    "roof/flat_a.png": SCHNELL + "Roofs etc/Roof black.bmp",
    "floor/planks_a.png": CC + "Other/PavedRoads/woodplanks.jpg",
    "floor/planks_b.png": CC + "Other/PavedRoads/texture18.jpg",
    "floor/parquet_a.png": CC + "Other/PavedRoads/wood5.jpg",
    "floor/tiles_a.png": CC + "Other/PavedRoads/Floor.psd",
    "floor/stone_a.png": CC + "Other/PavedRoads/TEXTURE3.JPG",
}

# Scale factors to bring textures to map scale (5 px/m)
SCALES = {
    "floor/planks_a.png": 0.15,
    "floor/planks_b.png": 0.3,
    "floor/parquet_a.png": 0.3,
    "floor/tiles_a.png": 0.3,
    "floor/stone_a.png": 0.3,
    "roof/slate_a.png": 0.12,
    "roof/slate_b.png": 0.2,
    "roof/slate_c.png": 0.15,
    "roof/thatch_a.png": 0.5,
    "roof/thatch_b.png": 0.5,
    "field/plowed_a.png": 0.6,
    "field/plowed_b.png": 0.6,
}

# OpenCombat demo2 decor sprites (rpgmapshare, CC BY) reused as trees: index -> name
OC_DECOR_TREES = {
    1: "oc_deciduous_01", 2: "oc_deciduous_02", 3: "oc_deciduous_03", 4: "oc_deciduous_04",
    6: "oc_deciduous_05", 7: "oc_deciduous_06", 8: "oc_deciduous_07",
    11: "oc_bush_01", 14: "oc_bush_02", 16: "oc_bush_03", 17: "oc_bush_04",
    13: "oc_dry_bush_01", 12: "oc_dry_bush_02", 5: "oc_barren_01",
}


def rescale(path, factor):
    image = Image.open(path).convert("RGB")
    w, h = image.size
    size = (max(16, round(w * factor)), max(16, round(h * factor)))
    image.resize(size, Image.LANCZOS).save(path)


def extract_oc_decor():
    decor = Image.open(os.path.join(HERE, "..", "..", "maps", "demo2", "decor.png")).convert("RGBA")
    out_dir = os.path.join(RESOURCES, "trees")
    os.makedirs(out_dir, exist_ok=True)
    for index, name in OC_DECOR_TREES.items():
        x, y = index % 10 * 64, index // 10 * 64
        sprite = decor.crop((x, y, x + 64, y + 64))
        bbox = sprite.getchannel("A").point(lambda a: 255 if a > 20 else 0).getbbox()
        if bbox:
            sprite.crop(bbox).save(os.path.join(out_dir, name + ".png"))


def magick_to_png(src, dst):
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    source = src + "[0]" if src.lower().endswith(".psd") else src
    subprocess.run(["magick", source, "-flatten", "-alpha", "off", dst], check=True)


def tileable(path, blend=0.18, force=False):
    """Make a texture seamless by cross fading its borders with the opposite side."""
    image = Image.open(path).convert("RGB")
    w, h = image.size
    if not force and not has_seams(image):
        return
    # Swap quarters: seams go to the middle, borders become continuous
    quarters = Image.new("RGB", (w, h))
    quarters.paste(image.crop((w // 2, h // 2, w, h)), (0, 0))
    quarters.paste(image.crop((0, h // 2, w // 2, h)), (w - w // 2, 0))
    quarters.paste(image.crop((w // 2, 0, w, h // 2)), (0, h - h // 2))
    quarters.paste(image.crop((0, 0, w // 2, h // 2)), (w - w // 2, h - h // 2))
    # Mask: 1 near borders of original (use shifted there), 0 in middle
    mask = Image.new("L", (w, h))
    bw, bh = max(1, int(w * blend)), max(1, int(h * blend))
    px = mask.load()
    for y in range(h):
        dy = min(y, h - 1 - y)
        for x in range(w):
            dx = min(x, w - 1 - x)
            t = min(1.0, min(dx / bw, dy / bh))
            px[x, y] = int(255 * (1.0 - t))
    out = Image.composite(quarters, image, mask)
    out.save(path)


def has_seams(image):
    """Whether opposite borders differ much more than adjacent pixels."""
    w, h = image.size
    px = image.load()

    def diff(a, b):
        return sum(abs(x - y) for x, y in zip(a, b))

    border = inner = 0
    for y in range(0, h, 2):
        border += diff(px[0, y], px[w - 1, y])
        inner += diff(px[w // 2, y], px[w // 2 + 1, y])
    for x in range(0, w, 2):
        border += diff(px[x, 0], px[x, h - 1])
        inner += diff(px[x, h // 2], px[x, h // 2 + 1])
    return border > 1.6 * max(inner, 1)


def procedural_roof(path, base, seed, size=128, course=2, tile=2):
    """Clay tiles / slates seen from far: courses of small tiles with color jitter."""
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size))
    px = image.load()
    for row in range(0, size, course):
        offset = rng.randrange(tile) if row % (2 * course) else 0
        for col in range(-tile, size, tile):
            jitter = rng.uniform(-0.12, 0.12)
            moss = rng.random() < 0.04
            for dy in range(course):
                for dx in range(tile):
                    x = (col + offset + dx) % size
                    y = row + dy
                    if y >= size:
                        continue
                    # Lower part of each course is in the shade of the upper course
                    shade = 0.78 if dy == course - 1 else 1.0
                    r, g, b = base
                    if moss:
                        r, g, b = r * 0.8, g * 0.95, b * 0.7
                    f = (1.0 + jitter) * shade
                    px[x, y] = (min(255, int(r * f)), min(255, int(g * f)), min(255, int(b * f)))
    image = image.filter(ImageFilter.GaussianBlur(0.3))
    image.save(path)


def extract_trees(tmp):
    """Cut gs_marcks CC3 tree chart (TREES.zip) into tree sprites (5 px/m scale)."""
    with zipfile.ZipFile(os.path.join(DOWNLOADS, "Textures/TREES.zip")) as z:
        z.extractall(tmp)
    with zipfile.ZipFile(os.path.join(tmp, "trees-chart.zip")) as z:
        z.extractall(tmp)
    psd = os.path.join(tmp, "trees-chart.psd")
    layer = os.path.join(tmp, "trees_layer.png")
    # Layer 4 is "trees" (transparent background), placed on full canvas
    subprocess.run(
        ["magick", psd + "[0]", "-alpha", "transparent", psd + "[4]", "-background", "none",
         "-layers", "merge", "+repage", layer], check=True)
    trees_image = Image.open(layer).convert("RGBA")
    ox = trees_image.size[0] - 656
    oy = trees_image.size[1] - 555
    columns = [147, 193, 247, 296, 346, 395, 445, 495, 545, 595]
    sizes = ["small", "small", "normal", "normal", "normal", "big", "big", "big", "big", "big"]
    rows = [("deciduous", 138), ("autumn", 218), ("conifer", 297), ("barren", 377), ("snowy_conifer", 458)]
    out_dir = os.path.join(RESOURCES, "trees")
    os.makedirs(out_dir, exist_ok=True)
    count = 0
    for kind, y in rows:
        for index, (x, size) in enumerate(zip(columns, sizes)):
            if size == "small":
                continue
            box = (x - 30 - ox, y - 30 - oy, x + 30 - ox, y + 30 - oy)
            sprite = trees_image.crop(box)
            bbox = sprite.getchannel("A").point(lambda a: 255 if a > 20 else 0).getbbox()
            if not bbox:
                continue
            sprite = sprite.crop(bbox)
            if sprite.size[0] < 6:
                continue
            name = f"{kind}_{size}_{index + 1:02}.png"
            sprite.save(os.path.join(out_dir, name))
            count += 1
    print(f"{count} tree sprites")


def main():
    textures = os.path.join(RESOURCES, "textures")
    for dst, src in TEXTURES.items():
        path = os.path.join(textures, dst)
        magick_to_png(os.path.join(DOWNLOADS, src), path)
        if dst in SCALES:
            rescale(path, SCALES[dst])
        # Dodam's PNG textures are seamless, others are not always
        tileable(path, force="Dodam's" not in src)
        print(f"{dst} <- {src}")

    # Procedural clay tile and slate roofs (CC textures are not at map scale)
    roofs = {
        "roof/clay_a.png": (150, 72, 48),
        "roof/clay_b.png": (128, 60, 42),
        "roof/clay_c.png": (165, 95, 62),
        "roof/clay_d.png": (112, 70, 55),
        "roof/slate_gen_a.png": (72, 76, 84),
        "roof/slate_gen_b.png": (92, 92, 98),
        "roof/slate_gen_c.png": (58, 62, 68),
        "roof/terracotta_a.png": (182, 102, 62),
        "roof/terracotta_b.png": (168, 88, 56),
    }
    for i, (dst, color) in enumerate(roofs.items()):
        path = os.path.join(textures, dst)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        procedural_roof(path, color, seed=i)
        print(f"{dst} <- procedural")

    with tempfile.TemporaryDirectory() as tmp:
        extract_trees(tmp)
    extract_oc_decor()

    shutil.copy(os.path.join(HERE, "..", "..", "crates", "oc_mapmaker", "CREDITS.md"),
                os.path.join(RESOURCES, "CREDITS.md"))


if __name__ == "__main__":
    main()
