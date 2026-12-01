#!/bin/sh
# Regenerate app icons from assets/icon.svg (macOS only; uses built-in tools).
#   assets/mdview.icns   macOS app bundle icon
#   assets/icon-256.png  window/taskbar icon embedded in the binary (all OSes)
# The generated files are committed, so this only needs re-running after editing icon.svg.
set -eu
cd "$(dirname "$0")/.."

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# QuickLook renders SVG to an opaque PNG (white corners); make-icons.py restores transparency.
qlmanage -t -s 1024 -o "$TMP" assets/icon.svg >/dev/null 2>&1
python3 -I scripts/make-icons.py "$TMP/icon.svg.png" "$TMP/icon-1024.png"

ICONSET="$TMP/mdview.iconset"
mkdir "$ICONSET"
for s in 16 32 128 256 512; do
    sips -z $s $s "$TMP/icon-1024.png" --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
    d=$((s * 2))
    sips -z $d $d "$TMP/icon-1024.png" --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o assets/mdview.icns
sips -z 256 256 "$TMP/icon-1024.png" --out assets/icon-256.png >/dev/null

echo "Wrote assets/mdview.icns and assets/icon-256.png"
