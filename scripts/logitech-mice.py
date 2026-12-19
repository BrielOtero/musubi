#!/usr/bin/env python3
"""Makes the list of Logitech mice Musubi has a picture of, from the public mirror of
Logitech's device depots that assets/renders.txt already downloads from.

    scripts/logitech-mice.py

Writes crates/musubi-desktop/assets/logitech-mice.txt, one mouse a line, and the mice's
section of assets/renders.txt, the files the app may download with their sha256. Each
depot's manifest says which picture its button markers are drawn on, so it is fetched too.
"""

import json
import sys
import urllib.request
from pathlib import Path

MIRROR = "https://assets.openlogi.org"
ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "crates/musubi-desktop/assets"
MICE = ASSETS / "logitech-mice.txt"
RENDERS = ASSETS / "renders.txt"
BEGIN = "# Logitech mice: made by scripts/logitech-mice.py, not by hand."


def fetch(path: str, first: int | None = None) -> bytes:
    headers = {"User-Agent": "musubi"}
    if first:
        headers["Range"] = f"bytes=0-{first - 1}"
    request = urllib.request.Request(f"{MIRROR}/{path}", headers=headers)
    with urllib.request.urlopen(request, timeout=60) as answer:
        return answer.read()


def resource(manifest: dict, key: str) -> str | None:
    """The primary model's file for `key`; the others are the same mouse in other colours."""
    for device in manifest.get("devices", [])[:1]:
        for item in device.get("resources", []):
            if item.get("key") == key:
                return item.get("src")
    return None


def png(entry: dict, name: str) -> bool:
    return fetch(f"{entry['asset_path']}{name}", first=8)[:8] == b"\x89PNG\r\n\x1a\n"


def mouse(folder: str, entry: dict) -> tuple[str, list[tuple[str, str, str]]] | None:
    files = {item["name"]: item["sha256"] for item in entry["files"]}
    if "manifest.json" not in files:
        return None
    manifest = json.loads(fetch(f"{entry['asset_path']}manifest.json"))
    # Where the manifest names none, the depot's own markers file, in this order of preference.
    markers = resource(manifest, "image_metadata") or next(
        (name for name in ("core_metadata.json", "metadata_full.json", "metadata.json") if name in files),
        None,
    )
    # Options+ marks its buttons picture by slot name; G HUB its device picture by slot id.
    buttons = resource(manifest, "device_buttons_image")
    kind, render = ("options", buttons) if buttons else ("gaming", resource(manifest, "device_image"))
    if not render or not markers or markers not in files:
        return None
    # Some depots keep their pictures under names with no extension, or as WebP, which Musubi
    # does not read: the signature tells, and a G HUB depot's front.png is the same view.
    candidates = [render] + (["front.png"] if kind == "gaming" else [])
    render = next((name for name in candidates if name in files and png(entry, name)), None)
    if render is None:
        return None
    view = "angled" if Path(render).name.startswith("side") else "top"
    # Kept under one name per folder: the app finds the picture by its folder alone.
    pins = [
        ("render.png", render, files[render]),
        ("markers.json", markers, files[markers]),
    ]
    models = ",".join(sorted({model.lower()[-4:] for model in entry.get("modelIds") or [entry["modelId"]]}))
    names = "|".join(dict.fromkeys(n for n in (entry.get("displayName"), entry.get("extendedDisplayName")) if n))
    line = f"{folder} {kind} {view} {models} {names}"
    return line, [(f"{folder} {name}", f"{MIRROR}/{entry['asset_path']}{src}", sha) for name, src, sha in pins]


def main() -> int:
    index = json.loads(fetch("index.json"))["devices"]
    lines, pins = [], []
    for folder, entry in sorted(index.items()):
        if entry.get("type") != "MOUSE":
            continue
        made = mouse(folder, entry)
        if made is None:
            print(f"skipped {folder}: no picture with markers", file=sys.stderr)
            continue
        lines.append(made[0])
        pins.extend(made[1])
    MICE.write_text(
        "# Logitech mice with a picture: folder, kind (options or gaming), view, the last four\n"
        "# hex digits of each product id, then the names, split by |. Made by\n"
        "# scripts/logitech-mice.py from the mirror's index.json; not by hand.\n"
        + "\n".join(lines)
        + "\n"
    )
    kept = RENDERS.read_text().split(BEGIN)[0].rstrip("\n")
    RENDERS.write_text(
        kept + "\n\n" + BEGIN + "\n" + "\n".join(f"{name} {url} {sha}" for name, url, sha in pins) + "\n"
    )
    print(f"{len(lines)} mice")
    return 0


if __name__ == "__main__":
    sys.exit(main())
