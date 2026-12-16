#!/bin/sh
# Closes and opens Musubi's window over and over, and fails if its memory keeps growing:
#
#   scripts/memory-test.sh [cycles] [path to musubi]
#
# Musubi runs in a throwaway home folder with copies of your settings and acts on nothing.
set -eu
usage="usage: scripts/memory-test.sh [cycles, 10 by default] [path to musubi, by default an optimised build]"
[ $# -le 2 ] || { echo "$usage" >&2; exit 2; }
cycles=${1:-10}
case $cycles in
  '' | *[!0-9]*) echo "$usage" >&2; exit 2 ;;
esac
[ "$cycles" -ge 2 ] || { echo "at least 2 cycles: the last is compared with the second" >&2; exit 2; }
binary=${2:-}
# A path given is from where the script was run; the default, from the repository.
if [ -n "$binary" ] && [ "${binary#/}" = "$binary" ]; then
  binary="$(pwd)/$binary"
fi
cd "$(dirname "$0")/.."
if [ -z "$binary" ]; then
  cargo build --release -p musubi-desktop --bin musubi
  binary="$(pwd)/target/release/musubi"
fi
[ -x "$binary" ] || { echo "no Musubi at $binary: build it first (cargo build --release)" >&2; exit 1; }
# Growth allowed from the second close to the last: the first still holds what loading once
# leaves behind.
allowed_kb=$((8 * 1024))
# The first close waits for start-up as well, and for any picture still downloading.
first_wait=60
wait_each=20

home=$(mktemp -d "${TMPDIR:-/tmp}/musubi-memory-test.XXXXXX")
pid=
cleanup() {
  if [ -n "$pid" ]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  rm -rf "$home"
}
trap cleanup EXIT
trap 'exit 130' INT TERM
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
# Without a terminal Musubi logs beside its settings; the output is kept for a failed start.
log="$copies/musubi.log"
output="$home/output.log"

memory_kb() {
  case $(uname -s) in
    Darwin)
      footprint -f bytes --noCategories -p "$pid" 2>/dev/null |
        sed -n 's/^ *phys_footprint: \([0-9]*\) B$/\1/p' | awk '{ print int($1 / 1024) }'
      ;;
    *) sed -n 's/^VmRSS: *\([0-9]*\) kB$/\1/p' "/proc/$pid/status" ;;
  esac
}

megabytes() {
  awk -v kb="$1" 'BEGIN { printf "%.1f MB", kb / 1024 }'
}

HOME="$home" XDG_CONFIG_HOME="$home/.config" XDG_CACHE_HOME="$home/.cache" \
  MUSUBI_DRY_RUN=1 MUSUBI_SCENE="cycle=$cycles" "$binary" </dev/null >"$output" 2>&1 &
pid=$!
echo "Musubi $pid: $cycles cycles of closing and opening its window, about 6 s each."

printf '%5s  %12s\n' cycle "after close"
second=
last=
cycle=1
while [ "$cycle" -le "$cycles" ]; do
  limit=$wait_each
  [ "$cycle" -eq 1 ] && limit=$first_wait
  waited=0
  until grep -qh "memory cycle $cycle: closed" "$log" "$output" 2>/dev/null; do
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "Musubi stopped before cycle $cycle; its output:" >&2
      tail -n 20 "$output" "$log" 2>/dev/null >&2
      exit 1
    fi
    if [ "$waited" -ge $((limit * 5)) ]; then
      echo "no close for cycle $cycle within $limit s; the log:" >&2
      tail -n 20 "$log" "$output" 2>/dev/null >&2
      exit 1
    fi
    sleep 0.2
    waited=$((waited + 1))
  done
  sleep 1
  kb=$(memory_kb)
  [ -n "$kb" ] || { echo "could not read the memory of $pid" >&2; exit 1; }
  printf '%5s  %12s\n' "$cycle" "$(megabytes "$kb")"
  [ "$cycle" -eq 2 ] && second=$kb
  last=$kb
  cycle=$((cycle + 1))
done

growth=$((last - second))
echo "From the second close to the last: $(megabytes "$growth") (at most $(megabytes "$allowed_kb"))"
if [ "$growth" -gt "$allowed_kb" ]; then
  echo "Memory keeps growing as the window closes and opens." >&2
  exit 1
fi
echo "Memory settles."
