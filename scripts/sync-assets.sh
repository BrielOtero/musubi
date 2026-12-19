#!/usr/bin/env bash
# Fetches the vendor renders Musubi shows, which are not ours to commit, into a git-ignored
# folder the macOS bundle copies from: the ProArt's only, as the Logitech mice's come to
# 95 MB and the app downloads each when its mouse appears. What to fetch, from where and
# each file's sha256 are in crates/musubi-desktop/assets/renders.txt, which the app
# downloads from as well.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/crates/musubi-desktop/assets/vendor/devices"
manifest="$root/crates/musubi-desktop/assets/renders.txt"
sha() { shasum -a 256 "$1" | cut -d' ' -f1; }

while read -r folder name url want; do
  [[ -z "$folder" || "$folder" == \#* ]] && continue
  target="$out/$folder/$name"
  if [[ -f "$target" && $(sha "$target") == "$want" ]]; then
    continue
  fi
  mkdir -p "$out/$folder"
  curl -fsS --max-time 60 "$url" -o "$target.part"
  if [[ $(sha "$target.part") != "$want" ]]; then
    echo "$folder/$name changed upstream; check its dots, then pin the new sha256 in $manifest" >&2
    rm -f "$target.part"
    exit 1
  fi
  mv "$target.part" "$target"
  echo "fetched $folder/$name"
done < <(sed '/^# Logitech mice: made by/q' "$manifest")

echo "renders in $out"
