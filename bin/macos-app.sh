#!/bin/sh
# Builds AIDE.app, the macOS application bundle, around a built binary.
# The Dock keeps a bundle pinned whichever window is open or closed; a
# bare program loses its place there when its process ends.
#
#   bin/macos-app.sh target/release/aide v0.4.1 dist    -> dist/AIDE.app
#
# Runs on macOS only: it uses sips, iconutil and codesign.
set -eu

BINARY="$1"
VERSION="${2#v}"
OUT="$3"
ROOT=$(cd "$(dirname "$0")/.." && pwd)
APP="$OUT/AIDE.app"
ICONS="$OUT/aide.iconset"

rm -rf "$APP" "$ICONS"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$ICONS"
cp "$BINARY" "$APP/Contents/MacOS/aide"
chmod +x "$APP/Contents/MacOS/aide"

# The icon in the sizes the Dock, Finder and the app switcher ask for.
for size in 16 32 128 256; do
    sips -z "$size" "$size" "$ROOT/assets/aide.png" --out "$ICONS/icon_${size}x${size}.png" > /dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$ROOT/assets/aide.png" --out "$ICONS/icon_${size}x${size}@2x.png" > /dev/null
done

iconutil -c icns "$ICONS" -o "$APP/Contents/Resources/aide.icns"
rm -rf "$ICONS"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>AIDE</string>
    <key>CFBundleDisplayName</key><string>AIDE</string>
    <key>CFBundleIdentifier</key><string>io.github.comfortablynumb.aide</string>
    <key>CFBundleExecutable</key><string>aide</string>
    <key>CFBundleIconFile</key><string>aide</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

plutil -lint "$APP/Contents/Info.plist" > /dev/null
# Signed for this machine only ("ad hoc"): Apple silicon runs nothing unsigned.
codesign --force --deep --sign - "$APP"
echo "Built $APP"
