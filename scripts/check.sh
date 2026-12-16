#!/bin/sh
# Everything a change must pass before it goes in: formatting, Clippy and every test.
set -eu
cd "$(dirname "$0")/.."
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
echo "All checks passed."
