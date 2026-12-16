#!/bin/sh
# Plays Musubi's update moments on this machine, with no release behind them but for `install`:
#
#   scripts/try-update.sh updated     the first start after an update: the light, the card, What's new
#   scripts/try-update.sh install     an app that downloads the newest Dev build from GitHub,
#                                     offers it and turns into it (macOS)
#   scripts/try-update.sh available   a newer version on offer, to download by hand
#   scripts/try-update.sh uptodate    the feed offers the version running
#   scripts/try-update.sh offline     the feed cannot be read
#
# A second argument runs another build: scripts/try-update.sh available target/release/musubi
# Musubi runs in a throwaway home folder with copies of your settings; it never writes yours.
set -eu
usage="usage: scripts/try-update.sh <updated|install|available|uptodate|offline> [path to musubi, by default an optimised build]"
[ $# -ge 1 ] && [ $# -le 2 ] || { echo "$usage" >&2; exit 2; }
mode=$1
binary=${2:-}
# A path given is from where the script was run; the default, from the repository.
if [ $# -eq 2 ] && [ "${binary#/}" = "$binary" ]; then
  binary="$(pwd)/$binary"
fi
cd "$(dirname "$0")/.."
if [ "$mode" = install ]; then
  [ "$(uname -s)" = Darwin ] || { echo "install is for macOS" >&2; exit 2; }
  # A path given is to an app here; by default one is built, and not installed.
  if [ -z "$binary" ]; then
    MUSUBI_INSTALL=0 packaging/macos/bundle.sh
    binary="$(pwd)/target/Musubi.app"
  fi
  app=$binary
  binary="$app/Contents/MacOS/musubi"
fi
# By default an optimised build: a debug build draws too slowly to judge the animations.
if [ -z "$binary" ]; then
  # What's new reads the release notes built in: CI names its own, a local build makes them.
  MUSUBI_NOTES=${MUSUBI_NOTES:-$(scripts/notes.sh)}
  export MUSUBI_NOTES
  cargo build --release -p musubi-desktop --bin musubi
  binary="$(pwd)/target/release/musubi"
fi
[ -x "$binary" ] || { echo "no Musubi at $binary: build it first (cargo build)" >&2; exit 1; }

# The version this checkout builds. Musubi is told it runs this one, so the feed below compares
# the same whatever version the binary was built as.
version=$(sed -n 's/^version = "\([0-9]*\.[0-9]*\.[0-9]*\)".*/\1/p' Cargo.toml | head -n 1)
major=${version%%.*}
rest=${version#*.}
minor=${rest%%.*}
patch=${rest#*.}
newer="$major.$((minor + 1)).0"
if [ "$patch" -gt 0 ]; then
  older="$major.$minor.$((patch - 1))"
elif [ "$minor" -gt 0 ]; then
  older="$major.$((minor - 1)).0"
elif [ "$major" -gt 0 ]; then
  older="$((major - 1)).0.0"
else
  echo "nothing comes before $version" >&2
  exit 1
fi

case $mode in
  updated | uptodate) offered=$version ;;
  available) offered=$newer ;;
  install | offline) offered= ;;
  *) echo "$usage" >&2; exit 2 ;;
esac

home=$(mktemp -d "${TMPDIR:-/tmp}/musubi-try-update.XXXXXX")
trap 'rm -rf "$home"' EXIT INT TERM
case $(uname -s) in
  Darwin)
    mine="$HOME/Library/Application Support/Musubi"
    copies="$home/Library/Application Support/Musubi"
    ;;
  *)
    mine="${XDG_CONFIG_HOME:-$HOME/.config}/Musubi"
    copies="$home/.config/Musubi"
    ;;
esac
mkdir -p "$copies"
for file in config.json appearance.json; do
  if [ -f "$mine/$file" ]; then
    cp "$mine/$file" "$copies/$file"
  fi
done

# `offline` points at a file that is never written.
feed="$home/feed.json"
if [ -n "$offered" ]; then
  # Addresses that lead nowhere: Download and the notes only open them in the browser.
  site="https://example.invalid/musubi"
  cat > "$feed" <<EOF
{
  "version": "$offered",
  "channel": "stable",
  "published": "2030-01-02T10:00:00Z",
  "notes_url": "$site/releases/tag/v$offered",
  "highlights": [
    "A change to try What's new with",
    "A second one, long enough to see how a highlight wraps onto another line",
    "A third"
  ],
  "assets": {
    "macos-arm64": { "url": "$site/Musubi-$offered-macos-arm64.dmg", "sha256": "0000000000000000000000000000000000000000000000000000000000000000" },
    "windows-x64": { "url": "$site/Musubi-$offered-windows-x64.zip", "sha256": "0000000000000000000000000000000000000000000000000000000000000000" },
    "linux-x86_64": { "url": "$site/musubi-$offered-x86_64.tar.zst", "sha256": "0000000000000000000000000000000000000000000000000000000000000000" }
  }
}
EOF
fi

if [ "$mode" = install ]; then
  # A copy, so the update replaces it and not the one built.
  mkdir "$home/Applications"
  cp -R "$app" "$home/Applications/Musubi.app"
  echo "Musubi, as if $older. In about 20 s the sidebar offers the newest Dev build."
  open -n --env HOME="$home" --env MUSUBI_DRY_RUN=1 --env MUSUBI_VERSION="$older" \
    --env MUSUBI_UPDATE_FEED=https://github.com/BrielOtero/musubi/releases/download/dev-build/dev.json \
    "$home/Applications/Musubi.app"
  # Musubi quits and opens again as it installs: over once it has been gone for a while.
  gone=0
  while [ "$gone" -lt 8 ]; do
    sleep 1
    if pgrep -f "$(basename "$home")/Applications/Musubi.app/Contents/MacOS/musubi" >/dev/null; then gone=0; else gone=$((gone + 1)); fi
  done
  exit 0
fi

export HOME="$home" XDG_CONFIG_HOME="$home/.config" MUSUBI_DRY_RUN=1
export MUSUBI_VERSION="$version" MUSUBI_UPDATE_FEED="$feed"
if [ "$mode" = updated ]; then
  export MUSUBI_UPDATED_FROM="$older"
  echo "Musubi $version, opening as if updated from $older."
else
  echo "Musubi $version, offered $mode. Settings checks 10 s after start, or at Check now."
fi
"$binary"
