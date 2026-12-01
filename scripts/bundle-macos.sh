#!/bin/sh
# Build a release binary and wrap it in a macOS app bundle:
#   target/release/bundle/mdview.app
set -eu
cd "$(dirname "$0")/.."

cargo build --release

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
APP=target/release/bundle/mdview.app

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/mdview "$APP/Contents/MacOS/mdview"
cp assets/mdview.icns "$APP/Contents/Resources/mdview.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>                <string>mdview</string>
    <key>CFBundleDisplayName</key>         <string>mdview</string>
    <key>CFBundleIdentifier</key>          <string>local.mdview</string>
    <key>CFBundleExecutable</key>          <string>mdview</string>
    <key>CFBundleIconFile</key>            <string>mdview</string>
    <key>CFBundlePackageType</key>         <string>APPL</string>
    <key>CFBundleVersion</key>             <string>${VERSION}</string>
    <key>CFBundleShortVersionString</key>  <string>${VERSION}</string>
    <key>LSMinimumSystemVersion</key>      <string>11.0</string>
    <key>NSHighResolutionCapable</key>     <true/>
    <key>LSApplicationCategoryType</key>   <string>public.app-category.productivity</string>
</dict>
</plist>
PLIST

# Ad-hoc sign the bundle (required for arm64; no Apple developer account needed).
codesign --force --deep --sign - "$APP"

echo "Built $APP"
