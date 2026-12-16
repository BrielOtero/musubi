#!/bin/sh
# Prints the update feed the app reads, stable.json or dev.json, for the files of one build:
#
#   scripts/release-feed.sh 0.2.0 stable dist musubi-industries/musubi notes.md > stable.json
#
# notes.md is this version's section from scripts/changelog.sh; its New lines are the
# highlights. The app parses this JSON (`update::Release`): change its fields only together with it.
set -eu
if [ $# -ne 5 ]; then
  echo "usage: scripts/release-feed.sh <version> <stable|dev> <dist folder> <owner/repo> <notes.md>" >&2
  exit 2
fi
version=$1 channel=$2 dist=$3 repo=$4 notes=$5
fail() { echo "release-feed: $*" >&2; exit 1; }

# The Dev channel's files live in one pre-release whose tag moves with each build.
case $channel in
  stable) tag=v$version format='[0-9]+\.[0-9]+\.[0-9]+' ;;
  dev) tag=dev-build format='[0-9]+\.[0-9]+\.[0-9]+-dev\.[0-9]+' ;;
  *) fail "the channel is stable or dev, not $channel" ;;
esac
printf '%s\n' "$version" | grep -Eqx "$format" || fail "$version is not a $channel version"
printf '%s\n' "$repo" | grep -Eqx '[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+' || fail "not owner/repo: $repo"
[ -f "$notes" ] || fail "no notes at $notes"

sha256() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

# Platform keys as `update::platform_key` names them, and the files release.yml builds for each.
assets='{}'
for asset in \
  "macos-arm64 Musubi-$version-macos-arm64.dmg" \
  "windows-x64 Musubi-$version-windows-x64.zip" \
  "windows-arm64 Musubi-$version-windows-arm64.zip" \
  "linux-x86_64 musubi-$version-x86_64.tar.zst" \
  "linux-aarch64 musubi-$version-aarch64.tar.zst"; do
  key=${asset%% *} file=${asset#* }
  [ -f "$dist/$file" ] || fail "$dist/$file is missing"
  assets=$(printf '%s' "$assets" | jq -c --arg key "$key" \
    --arg url "https://github.com/$repo/releases/download/$tag/$file" \
    --arg sha256 "$(sha256 "$dist/$file")" \
    '.[$key] = {url: $url, sha256: $sha256}')
done

# The top-level items under "### New", without their sub-bullets.
highlights=$(awk '
  /^## / { inside = 0 }
  /^### / { inside = ($0 == "### New"); next }
  inside && /^- / { print substr($0, 3) }
' "$notes" | head -n 6 | jq -R . | jq -sc .)

jq -n \
  --arg version "$version" \
  --arg channel "$channel" \
  --arg published "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  --arg notes_url "https://github.com/$repo/releases/tag/$tag" \
  --argjson highlights "$highlights" \
  --argjson assets "$assets" \
  '{version: $version, channel: $channel, published: $published, notes_url: $notes_url,
    highlights: $highlights, assets: $assets}'
