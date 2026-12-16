#!/bin/sh
# Opens Musubi as on its first day, in a throwaway home folder: the opening, with sound and over
# the whole screen, then the first steps. Your settings and the Musubi you use stay as they are.
#
#   scripts/first-run.sh [path to Musubi.app on macOS, or to musubi]
#
# It only reports what the buttons would do, so it can run beside the Musubi that does it.
set -eu
cd "$(dirname "$0")/.."
home=$(mktemp -d "${TMPDIR:-/tmp}/musubi-first-run.XXXXXX")
trap 'rm -rf "$home"' EXIT INT TERM
if [ "$(uname -s)" != Darwin ]; then
  binary=${1:-}
  if [ -z "$binary" ]; then
    cargo build --release -p musubi-desktop --bin musubi
    binary=target/release/musubi
  fi
  HOME="$home" XDG_CONFIG_HOME="$home/.config" MUSUBI_DRY_RUN=1 "$binary"
  exit
fi
app=${1:-}
if [ -z "$app" ]; then
  MUSUBI_INSTALL=0 packaging/macos/bundle.sh
  app=target/Musubi.app
fi
mkdir "$home/Applications"
cp -R "$app" "$home/Applications/Musubi.app"
open -n --env HOME="$home" --env MUSUBI_DRY_RUN=1 "$home/Applications/Musubi.app"
# Allowed to press keys, Musubi quits and opens again: over once it has been gone for a while.
gone=0
while [ "$gone" -lt 8 ]; do
  sleep 1
  if pgrep -f "$(basename "$home")/Applications/Musubi.app/Contents/MacOS/musubi" >/dev/null; then
    gone=0
  else
    gone=$((gone + 1))
  fi
done
