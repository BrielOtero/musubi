#!/bin/sh
# Writes the What's new notes for a local build to target/notes.md and prints the path, or
# prints nothing when they cannot be made (no git-cliff, no history), so the build goes on
# without them. Unreleased commits go under Cargo.toml's version, as they will once it is tagged.
set -eu
cd "$(dirname "$0")/.."
command -v git-cliff >/dev/null || exit 0
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
mkdir -p target
if scripts/changelog.sh --tag "v$version" --strip all -o target/notes.md; then
  echo "$(pwd)/target/notes.md"
else
  echo "notes.sh: no release notes for this build; What's new will be empty" >&2
fi
