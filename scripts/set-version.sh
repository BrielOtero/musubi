#!/bin/sh
# Sets the version every crate inherits, in Cargo.toml and in Cargo.lock, which builds with
# --locked would otherwise refuse:
#
#   scripts/set-version.sh 0.2.0-dev.57
set -eu
cd "$(dirname "$0")/.."
[ $# -eq 1 ] || { echo "usage: scripts/set-version.sh <version>" >&2; exit 2; }
version=$1
if ! printf '%s\n' "$version" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?'; then
  echo "not a version: $version" >&2
  exit 1
fi

# Line endings are dropped to LF first: a Windows checkout may have converted them to CRLF.
members=$(awk '
  { sub(/\r$/, "") }
  FNR == 1 { name = "" }
  /^name = "/ && name == "" { name = substr($0, 9, length($0) - 9) }
  /^version\.workspace = true/ { print name }
' crates/*/Cargo.toml | tr '\n' ' ')

awk -v version="$version" '
  { sub(/\r$/, "") }
  /^\[/ { section = $0 }
  section == "[workspace.package]" && /^version = / { $0 = "version = \"" version "\"" }
  { print }
' Cargo.toml > Cargo.toml.new
mv Cargo.toml.new Cargo.toml

awk -v version="$version" -v members="$members" '
  BEGIN { split(members, list, " "); for (i in list) member[list[i]] = 1 }
  { sub(/\r$/, "") }
  /^\[\[package\]\]/ { name = "" }
  /^name = "/ { name = substr($0, 9, length($0) - 9) }
  /^version = / && (name in member) { $0 = "version = \"" version "\"" }
  { print }
' Cargo.lock > Cargo.lock.new
mv Cargo.lock.new Cargo.lock

echo "Set $version for $members"
