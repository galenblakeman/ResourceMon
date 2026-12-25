#!/bin/bash
# Makes ResourceMon.app from the programs of a release build, signs it, and packs it.
#   packaging/macos/build.sh 7.1.0 x64|arm64
# SIGN_AS names a "Developer ID Application" certificate. Without it the signature is only good for this Mac.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=${1:?version}
processor=${2:?x64 or arm64}
output=target/packages
app="$output/ResourceMon.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/{resourcemon-desktop,resourcemon,resourcemon-mcp} "$app/Contents/MacOS/"
cp LICENSE THIRD-PARTY.html "$app/Contents/Resources/"

icons=$(mktemp -d)
trap 'rm -rf "$icons"' EXIT
mkdir "$icons/icon.iconset"
for size in 16 32 128 256; do
    sips -z $size $size crates/resourcemon-desktop/assets/icon.png --out "$icons/icon.iconset/icon_${size}x$size.png" > /dev/null
done
iconutil -c icns "$icons/icon.iconset" -o "$app/Contents/Resources/icon.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>ResourceMon</string>
    <key>CFBundleIdentifier</key><string>com.galenblakeman.resourcemon</string>
    <key>CFBundleExecutable</key><string>resourcemon-desktop</string>
    <key>CFBundleIconFile</key><string>icon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"

identity=${SIGN_AS:--}
options=(--force --sign "$identity")
if [[ $identity != - ]]; then
    options+=(--options runtime --timestamp)
fi
# The inner programs first: the signature of the app covers them.
codesign "${options[@]}" "$app/Contents/MacOS/resourcemon" "$app/Contents/MacOS/resourcemon-mcp"
codesign "${options[@]}" "$app"
codesign --verify --strict --deep "$app"
ditto -c -k --keepParent "$app" "$output/ResourceMon-$version-macos-$processor.zip"
