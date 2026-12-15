#!/bin/sh
# Makes dist/LiteCord-<version>-macos-<universal|arm64>.dmg (LiteCord.app,
# next to a link to Applications) and its .sha256.
# Run on a Mac from the repository root, after
#   cargo build --release -p litecord --target aarch64-apple-darwin
#   cargo build --release -p litecord --target x86_64-apple-darwin   (optional)
# or give the programs: package.sh <arm64 litecord> [<x86_64 litecord>].
# Without an Intel program the app is for Apple Silicon only.
set -eu

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
arm=${1:-target/aarch64-apple-darwin/release/litecord}
intel=${2-target/x86_64-apple-darwin/release/litecord}
if [ -n "$intel" ] && [ -f "$intel" ]; then kind=universal; else kind=arm64; intel=; fi
name="LiteCord-$version-macos-$kind"
stage="dist/macos"
app="$stage/LiteCord.app"

rm -rf "$stage"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/litecord" "$arm" ${intel:+"$intel"}
chmod 755 "$app/Contents/MacOS/litecord"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
cp LICENSE THIRD_PARTY_NOTICES.md "$app/Contents/Resources/"

# The icon in every size the Finder and the Dock ask for, from the 1024 px logo.
icon=branding/litecord-icon.png
iconset="$stage/LiteCord.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$icon" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$((size * 2))" "$((size * 2))" "$icon" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/LiteCord.icns"
rm -rf "$iconset"

# Signed ad hoc (Apple Silicon runs nothing unsigned), not with a Developer
# ID: the first start needs "Open Anyway", see the README.
codesign --force --sign - "$app"

ln -s /Applications "$stage/Applications"
rm -f "dist/$name.dmg"
# hdiutil now and then finds the disk image busy on GitHub's Macs: try again.
for attempt in 1 2 3; do
    hdiutil create -volname LiteCord -srcfolder "$stage" -fs HFS+ -format UDZO "dist/$name.dmg" >/dev/null && break
    echo "hdiutil failed (attempt $attempt), trying again"
    sleep 10
done
[ -f "dist/$name.dmg" ]
(cd dist && shasum -a 256 "$name.dmg" > "$name.dmg.sha256")
rm -rf "$stage"
echo "dist/$name.dmg"
