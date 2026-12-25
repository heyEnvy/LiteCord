#!/bin/sh
# Invoked by the universal installer only after it verifies the signed DMG.
set -eu
image=$1
mount=$2
dest=/Applications
if [ ! -w "$dest" ] && [ ! -e "$dest/LiteCord.app" ]; then
    dest="$HOME/Applications"
    mkdir -p "$dest"
fi
app="$dest/LiteCord.app"
if [ -L "$app" ] || { [ -e "$app" ] && [ ! -f "$app/Contents/MacOS/litecord" ]; }; then
    echo "An unrelated file or link already exists at $app" >&2
    exit 1
fi

stage=$(mktemp -d "$dest/.litecord-setup.XXXXXXXX")
attached=no
cleanup() {
    if [ "$attached" = yes ]; then
        /usr/bin/hdiutil detach "$mount" -quiet || echo "Please eject the LiteCord disk image." >&2
    fi
    if [ -e "$stage/previous.app" ] && [ ! -e "$app" ]; then
        mv "$stage/previous.app" "$app" || { echo "Recover the previous app from $stage" >&2; return; }
    fi
    if [ ! -e "$stage/previous.app" ]; then rm -rf "$stage"; fi
}
trap cleanup EXIT
mkdir "$mount"
/usr/bin/hdiutil attach "$image" -readonly -nobrowse -noautoopen -mountpoint "$mount" >/dev/null
attached=yes
/usr/bin/ditto "$mount/LiteCord.app" "$stage/LiteCord.app"
/usr/bin/codesign --verify --strict "$stage/LiteCord.app"
test -x "$stage/LiteCord.app/Contents/MacOS/litecord"
if [ -e "$app" ]; then mv "$app" "$stage/previous.app"; fi
mv "$stage/LiteCord.app" "$app"
rm -rf "$stage/previous.app"
echo "$app"
