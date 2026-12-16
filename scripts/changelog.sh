#!/bin/sh
# Runs git-cliff with cliff.toml from the repo root, passing on its arguments:
#
#   scripts/changelog.sh --current --strip all -o notes.md
#
# git-cliff reads git through libgit2, which cannot open a SHA-256 repository such as this
# one, so it reads a SHA-1 copy of HEAD's history and the release tags.
set -eu
cd "$(dirname "$0")/.."
history=$(mktemp -d)
trap 'rm -rf "$history"' EXIT
git init -q --object-format=sha1 "$history"
# fast-export exports only what a refspec names, and a detached HEAD (as in CI) names no branch.
head=$(git symbolic-ref -q HEAD || echo HEAD)
git fast-export --signed-tags=strip --tag-of-filtered-object=drop \
  --refspec="$head:refs/heads/main" "$head" --tags='v[0-9]*' |
  git -C "$history" fast-import --quiet
git -C "$history" symbolic-ref HEAD refs/heads/main
git-cliff --config cliff.toml --repository "$history" "$@"
