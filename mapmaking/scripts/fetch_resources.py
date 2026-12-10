#!/usr/bin/env python3
"""Download Close Combat modmaking resources (textures, trees) used to build oc_mapmaker
texture packs. Files are written in mapmaking/downloads/filedn (not versioned).

Usage: python3 -I mapmaking/scripts/fetch_resources.py [downloads_dir] [listing.json]

`listing.json` (optional) is a cached listing: list of [relative path, size, url].
"""
import json
import os
import re
import sys
import time
import urllib.parse
import urllib.request

BASE = "https://filedn.com/lgfBH2TMCHxYbUlxpDB37c4/Close%20Combat%20Series%20Downloads/Modmaking/"
UA = {"User-Agent": "OpenCombat-mapmaker"}

# Folders (or files) to download, relative to BASE
INCLUDE = [
    "Textures/CC textures/Dodam's/",
    "Textures/CC textures/Schnellemeyer's texture collection/",
    "Textures/CC textures/Other/",
    "Textures/CC textures/Brushes/",
    "Textures/TREES.zip",
    "Textures/TreePackage.zip",
    "Textures/Building Brushes.zip",
    "Tutorials/Mapmaking/Trees Mini Tut..pdf",
    "Tutorials/Mapmaking/Stream/Textures/",
    "Tutorials/Mapmaking/Big crater tutorial/Textures/",
    "Tutorials/Mapmaking/MortarCrater/",  # Dodam's crater textures (build_extra_resources.py)
]
EXCLUDE = ["/ICONS/", "/CC vehicles/", "map_textures.zip", "desktop.ini"]


def get(url, timeout=120):
    for attempt in range(8):
        try:
            return urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=timeout).read()
        except Exception as error:  # noqa: BLE001
            print(f"retry {url}: {error}", file=sys.stderr, flush=True)
            time.sleep(5 * (attempt + 1))
    raise RuntimeError(f"failed {url}")


def listing(rel_dir):
    html = get(BASE + urllib.parse.quote(rel_dir)).decode("utf-8", "replace")
    data = json.loads(re.search(r"var directLinkData=(\{.*?\});", html, re.S).group(1))
    for entry in data["content"]:
        if "size" in entry:
            yield rel_dir + entry["name"], int(entry["size"])
        else:
            yield from listing(rel_dir + entry["name"] + "/")


def main():
    root = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "..", "downloads", "filedn")
    files = []
    if len(sys.argv) > 2:
        with open(sys.argv[2]) as f:
            cached = json.load(f)
        files = [(rel, int(size)) for rel, size, _ in cached
                 if any(rel == i or (i.endswith("/") and rel.startswith(i)) for i in INCLUDE)]
    for include in INCLUDE if not files else []:
        if include.endswith("/"):
            files.extend(listing(include))
        else:
            parent = include.rsplit("/", 1)[0] + "/"
            files.extend(f for f in listing(parent) if f[0] == include)
    files = [f for f in files if not any(e in f[0] for e in EXCLUDE)]
    print(f"{len(files)} files, {sum(s for _, s in files) / 1e6:.1f} MB", flush=True)
    for rel, size in files:
        path = os.path.join(root, rel)
        if os.path.isfile(path) and os.path.getsize(path) == size:
            continue
        os.makedirs(os.path.dirname(path), exist_ok=True)
        data = get(BASE + urllib.parse.quote(rel), timeout=600)
        with open(path + ".part", "wb") as f:
            f.write(data)
        os.replace(path + ".part", path)
        print(f"{size:>10} {rel}", flush=True)


if __name__ == "__main__":
    main()
