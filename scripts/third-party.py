#!/usr/bin/env python3
"""Writes the licences of every crate built into Musubi for one target, as their terms ask of
whoever hands out a build:

    scripts/third-party.py aarch64-apple-darwin THIRD-PARTY-LICENSES.txt

Run it after the build, which has downloaded the crates it reads.
"""

import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
NAMES = ("licen", "copying", "copyright", "unlicense", "notice")
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT
OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""


def built_in(target):
    """The packages linked into the app: not those that only build or test it."""
    command = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target]
    metadata = json.loads(subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE).stdout)
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    waiting = [key for key, package in packages.items() if package["name"] == "musubi-desktop"]
    seen = set()
    while waiting:
        key = waiting.pop()
        if key in seen:
            continue
        seen.add(key)
        waiting += [
            dependency["pkg"]
            for dependency in nodes[key]["deps"]
            if any(kind["kind"] is None for kind in dependency["dep_kinds"])
        ]
    found = (packages[key] for key in seen)
    return sorted((p for p in found if p["source"]), key=lambda p: (p["name"], p["version"]))


def files(package):
    folder = pathlib.Path(package["manifest_path"]).parent
    found = sorted(f for f in folder.iterdir() if f.is_file() and f.name.lower().startswith(NAMES))
    return [f.read_text(encoding="utf-8", errors="replace").strip() for f in found]


def texts(package, apache):
    found = files(package)
    if found:
        return found
    # A crate published without its licence file: its terms are the ones its manifest names.
    if package["license"] == "CC0-1.0":
        return ["CC0-1.0, in the public domain: https://creativecommons.org/publicdomain/zero/1.0/"]
    if package["license"] == "Apache-2.0":
        return [apache]
    if "MIT" not in (package["license"] or ""):
        sys.exit(f"{package['name']} {package['version']} has no licence file: {package['license']}")
    authors = ", ".join(a.split(" <")[0] for a in package["authors"]) or f"the {package['name']} authors"
    return [f"MIT License\n\nCopyright (c) {authors}\n\n{MIT}"]


def main():
    if len(sys.argv) != 3:
        sys.exit("usage: scripts/third-party.py <target> <output>")
    target, output = sys.argv[1:]
    packages = built_in(target)
    # The same for every crate under it: the Apache licence has no copyright line of its own.
    apache = next(
        text for package in packages for text in files(package) if text.startswith("Apache License")
    )
    uses = {}
    for package in packages:
        name = f"{package['name']} {package['version']}"
        for text in texts(package, apache):
            uses.setdefault(text, []).append(name)
    icons = (ROOT / "crates/musubi-desktop/assets/icons/LICENSE-lucide").read_text(encoding="utf-8")
    uses.setdefault(icons.strip(), []).append("Lucide icons")
    standard = f"MIT License\n\nCopyright (c) The Rust Project Contributors\n\n{MIT}"
    uses.setdefault(standard, []).append("The Rust standard library")

    parts = ["Musubi includes the work below, each part under its own licence.\n"]
    parts += [f"{p['name']} {p['version']}: {p['license']}, {p['repository'] or 'crates.io'}" for p in packages]
    for text, names in sorted(uses.items(), key=lambda use: use[1][0].lower()):
        parts.append(f"\n{'=' * 80}\n{', '.join(names)}\n{'=' * 80}\n\n{text}")
    pathlib.Path(output).write_text("\n".join(parts) + "\n", encoding="utf-8")
    print(f"{output}: {len(packages)} crates, {len(uses)} licence texts")


if __name__ == "__main__":
    main()
