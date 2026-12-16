#!/bin/sh
# Builds rpm, deb and tar (all by default) into target/linux/ from the repo root; package
# metadata is in crates/musubi-desktop/Cargo.toml, and arch/PKGBUILD installs from the tarball.
set -eu
cd "$(dirname "$0")/../.."
kinds=${*:-rpm deb tar}
# What's new reads the release notes built in: CI names its own, a local build makes them.
MUSUBI_NOTES=${MUSUBI_NOTES:-$(scripts/notes.sh)}
export MUSUBI_NOTES
cargo build --release --locked -p musubi-desktop --bins
strip -s target/release/musubi
for size in 64 128 256 512; do
  mkdir -p "target/linux/icons/$size"
  target/release/musubi-icon "target/linux/icons/$size/io.github.musubi-industries.Musubi.png" "$size"
done
scripts/third-party.py "$(rustc -vV | sed -n 's/^host: //p')" target/linux/THIRD-PARTY-LICENSES.txt
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
# RPM refuses a "-" in a version, and Debian reads one as a revision: a dev build's
# 0.2.1-dev.57 is packaged as 0.2.1~dev.57, which both sort before 0.2.1.
rpm_version=
deb_version=
case $version in
  *-*)
    package_version=$(printf '%s' "$version" | tr '-' '~')
    rpm_version="version = \"$package_version\""
    deb_version=$package_version
    ;;
esac
deb="target/linux/musubi_${version}_$(dpkg --print-architecture 2>/dev/null || uname -m).deb"
# The tar is unpacked from this run's deb: one left by an earlier build holds an older binary.
deb_made=
for kind in $kinds; do
  case $kind in
    rpm)
      cargo generate-rpm -p crates/musubi-desktop -o target/linux/ ${rpm_version:+--set-metadata "$rpm_version"}
      # GitHub serves a file with "~" in its name under another one, which no checksum lists.
      for file in target/linux/*~*.rpm; do
        [ ! -e "$file" ] || mv "$file" "$(printf '%s' "$file" | tr '~' '.')"
      done
      ;;
    deb)
      cargo deb -p musubi-desktop --no-build --no-strip ${deb_version:+--deb-version "$deb_version"} -o "$deb"
      deb_made=1
      ;;
    tar)
      [ -n "$deb_made" ] || cargo deb -p musubi-desktop --no-build --no-strip ${deb_version:+--deb-version "$deb_version"} -o "$deb"
      stage=target/linux/stage-$(uname -m)
      rm -rf "$stage"
      mkdir -p "$stage"
      dpkg-deb -x "$deb" "$stage"
      tar --zstd -cf "target/linux/musubi-$version-$(uname -m).tar.zst" -C "$stage" usr
      ;;
    *) echo "unknown kind: $kind (rpm, deb or tar)" >&2; exit 1 ;;
  esac
done
# Only the kinds asked for exist, so a missing one is no failure.
ls target/linux/*.rpm target/linux/*.deb target/linux/*.tar.zst 2>/dev/null || true
