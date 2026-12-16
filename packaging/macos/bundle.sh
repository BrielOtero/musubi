#!/bin/sh
# Builds Musubi.app from the release binary and installs it to /Applications, where the
# permission list's Choose App… looks first.
#
#   packaging/macos/bundle.sh [signing identity]
#
# MUSUBI_UNIVERSAL=1 builds one app for Apple silicon and Intel; MUSUBI_INSTALL=0 leaves it
# in target/ without installing, as the release workflow does; MUSUBI_OPEN=1 quits the running
# Musubi and opens the one installed.
#
# macOS ties the permissions Musubi needs (posting key presses, reading the mouse) to the
# app's signature, so builds signed with one identity keep them. With none given, a self-signed
# "Musubi Local Signing" certificate from the keychain is used if there is one (trusted on this
# Mac only); failing that, the build is signed ad hoc and has to be allowed again.
set -eu

root=$(cd "$(dirname "$0")/../.." && pwd)
local_identity="Musubi Local Signing"
if [ $# -gt 0 ]; then
  identity=$1
elif security find-identity -p codesigning 2>/dev/null | grep -q "\"$local_identity\""; then
  identity=$local_identity
else
  identity=-
fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)
# macOS takes up to three numbers in an app's versions, so a dev build such as 0.2.1-dev.57 is
# 0.2.1 to it; Musubi itself reads its full version from the build.
short_version=${version%%-*}
app="$root/target/Musubi.app"
# What's new reads the release notes built in: CI names its own, a local build makes them.
MUSUBI_NOTES=${MUSUBI_NOTES:-$("$root/scripts/notes.sh")}
export MUSUBI_NOTES

if [ "${MUSUBI_UNIVERSAL:-0}" = 1 ]; then
  for target in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build --release --locked -p musubi-desktop --target "$target" --manifest-path "$root/Cargo.toml"
  done
  bin="$root/target/universal"
  mkdir -p "$bin"
  lipo -create -output "$bin/musubi" \
    "$root/target/aarch64-apple-darwin/release/musubi" \
    "$root/target/x86_64-apple-darwin/release/musubi"
  host=$(uname -m | sed 's/arm64/aarch64/')
  icon_tool="$root/target/$host-apple-darwin/release/musubi-icon"
else
  cargo build --release -p musubi-desktop --manifest-path "$root/Cargo.toml"
  bin="$root/target/release"
  icon_tool="$bin/musubi-icon"
fi

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/Licences"
cp "$bin/musubi" "$app/Contents/MacOS/musubi"
cp "$root/LICENSE" "$root/ACKNOWLEDGEMENTS.md" "$app/Contents/Resources/Licences/"
"$root/scripts/third-party.py" aarch64-apple-darwin "$app/Contents/Resources/Licences/THIRD-PARTY-LICENSES.txt"

# Vendor renders are not in git; scripts/sync-assets.sh fetches them.
renders="$root/crates/musubi-desktop/assets/vendor/devices"
if [ -d "$renders" ]; then
  cp -R "$renders" "$app/Contents/Resources/devices"
else
  echo "warning: no device renders; run scripts/sync-assets.sh first" >&2
fi

# The app icon, drawn by the same code as the menu-bar icon. Each size is drawn on its own,
# not scaled down: the face's eyes grow as the icon shrinks (DESIGN.md, The mark).
iconset="$root/target/Musubi.iconset"
rm -rf "$iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  "$icon_tool" "$iconset/icon_${size}x${size}.png" "$size" "$size"
  "$icon_tool" "$iconset/icon_${size}x${size}@2x.png" "$((size * 2))" "$size"
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/Musubi.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>io.github.musubi-industries.Musubi</string>
  <key>CFBundleName</key><string>Musubi</string>
  <key>CFBundleDisplayName</key><string>Musubi</string>
  <key>CFBundleExecutable</key><string>musubi</string>
  <key>CFBundleIconFile</key><string>Musubi</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$short_version</string>
  <key>CFBundleVersion</key><string>$short_version</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSBluetoothAlwaysUsageDescription</key><string>Musubi reads and changes your mouse's settings when it is connected over Bluetooth.</string>
</dict>
</plist>
PLIST

codesign --force --sign "$identity" "$app"
codesign --verify --strict "$app"

if [ "${MUSUBI_INSTALL:-1}" = 0 ]; then
  echo "Built $app (signed with: $identity)"
  exit 0
fi
# /Applications where this account may write there, its own Applications folder otherwise.
target=/Applications
[ -w "$target" ] || target="$HOME/Applications"
mkdir -p "$target"
rm -rf "$target/Musubi.app"
cp -R "$app" "$target/Musubi.app"
# A build left in the other folder would still open from Spotlight, with its own permissions.
if [ "$target" = /Applications ]; then
  rm -rf "$HOME/Applications/Musubi.app"
fi
echo "Installed $target/Musubi.app (signed with: $identity)"
if [ "${MUSUBI_OPEN:-0}" = 1 ]; then
  pkill -x musubi || true
  # It hands the mice back before it exits; opened sooner, macOS would only bring it forward.
  for _ in $(seq 50); do
    pgrep -x musubi >/dev/null || break
    sleep 0.1
  done
  open "$target/Musubi.app"
fi
