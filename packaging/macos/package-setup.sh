#!/bin/sh
# A small, reusable universal installer, separate from the signed app image.
set -eu
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app="$stage/LiteCord Setup.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist
binary="$app/Contents/MacOS/litecord-web"
lipo -create -output "$binary" target/aarch64-apple-darwin/release/litecord-web target/x86_64-apple-darwin/release/litecord-web
lipo "$binary" -verify_arch arm64 x86_64
chmod 755 "$binary"
sed -e "s/@VERSION@/$version/g" -e 's/dev.LiteCord.LiteCord/dev.LiteCord.Setup/' \
    -e 's|<string>litecord</string>|<string>litecord-web</string>|' \
    -e 's|<string>LiteCord</string>|<string>LiteCord Setup</string>|g' \
    -e '/<key>CFBundleIconFile<\/key>/ { N; d; }' \
    -e '/<key>NSMicrophoneUsageDescription<\/key>/ { N; d; }' \
    -e '/<key>NSCameraUsageDescription<\/key>/ { N; d; }' \
    packaging/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
cp LICENSE THIRD_PARTY_NOTICES.md "$app/Contents/Resources/"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
image=LiteCordSetup-macOS.dmg
hdiutil create -ov -volname "LiteCord Setup" -srcfolder "$stage" -fs HFS+ -format UDZO "dist/$image"
hdiutil verify "dist/$image"
(cd dist && shasum -a 256 "$image" > "$image.sha256")
