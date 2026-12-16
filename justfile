# Musubi's everyday commands. `just` lists them; CI calls the scripts underneath directly.

set shell := ["bash", "-euo", "pipefail", "-c"]

# List the commands.
default:
    @just --list --unsorted

# Formatting, Clippy and every test, as CI runs them.
check:
    scripts/check.sh

# Clippy for Windows, from a Mac (needs Homebrew's llvm).
check-windows:
    PATH=/opt/homebrew/opt/llvm/bin:$PATH cargo clippy --offline --workspace --all-targets --target x86_64-pc-windows-msvc -- -D warnings

# Clippy and the tests for Linux, in a Docker image you build as musubi-linux-build: Rust and the libraries ci.yml installs.
check-linux:
    docker run --rm -v "$PWD":/src -v musubi-cargo-registry:/usr/local/cargo/registry \
        -v musubi-linux-target:/target -e CARGO_TARGET_DIR=/target -w /src musubi-linux-build \
        bash -c 'cargo clippy -q --workspace --all-targets -- -D warnings && cargo test -q --workspace'

# The checks on all three systems.
check-all: check check-windows check-linux

# Run the window from source; it watches the mouse but acts on nothing.
run:
    MUSUBI_DRY_RUN=1 cargo run -p musubi-desktop --bin musubi

# Open the window in one state, such as `just scene page=buttons,control=Back`.
scene state:
    MUSUBI_DRY_RUN=1 MUSUBI_SCENE='{{ state }}' cargo run -p musubi-desktop --bin musubi

# Open Musubi as on its first day, with nothing of yours touched: the opening, then the first steps.
first-run:
    scripts/first-run.sh

# Its settings are its own, in target/simulated: delete that folder to start over.
# Open the window with every supported mouse simulated; add a scene if wanted: `just hardware theme=light`.
hardware scene="":
    cargo build -p musubi-desktop --bin musubi
    mkdir -p target/simulated
    HOME="$PWD/target/simulated" XDG_CONFIG_HOME= XDG_CACHE_HOME= MUSUBI_SIMULATE=1 \
        {{ if scene == "" { "" } else { "MUSUBI_SCENE='" + scene + "'" } }} target/debug/musubi

# Build, sign and install Musubi.app, then open it.
install:
    MUSUBI_OPEN=1 packaging/macos/bundle.sh

# Build Linux packages: rpm, deb, tar, or all of them.
package-linux *kinds:
    packaging/linux/build.sh {{ kinds }}

# Set the version in Cargo.toml and Cargo.lock.
version number:
    scripts/set-version.sh {{ number }}

# Show the release notes the next release will have, from the commits since the last one.
notes:
    scripts/changelog.sh --unreleased --strip all

# Prepare a release on dev: the version and the release commit.
release-prep number:
    scripts/set-version.sh {{ number }}
    git commit -am "chore(release): {{ number }}"

# Build every system on GitHub from dev and publish it to the Dev channel.
dev-build:
    gh workflow run release.yml --ref dev
    @echo "Started. Follow it with: gh run watch"

# Play an update without touching the installed app: install (a real one), updated, available, uptodate or offline.
try-update scenario:
    scripts/try-update.sh {{ scenario }}

# Fetch the vendors' mouse pictures.
sync-assets:
    scripts/sync-assets.sh

# Close and open the window over and over, failing if memory keeps growing: `just memory-test 20`.
memory-test cycles="10" binary="":
    scripts/memory-test.sh {{ cycles }} {{ binary }}
