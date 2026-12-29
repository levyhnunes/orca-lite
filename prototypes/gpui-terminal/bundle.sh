#!/bin/bash
# Builds "Orca Lite GPUI.app" and its .dmg in target/bundle, signed ad hoc like a local
# `tauri build`. Notifications only work from the bundle: macOS ties them to its identifier.
set -euo pipefail
cd "$(dirname "$0")"

name="Orca Lite GPUI"
version=$(sed -n 's/.*"version": "\(.*\)".*/\1/p' ../../src-tauri/tauri.conf.json | head -1)
out=target/bundle
app="$out/$name.app"

cargo build --release
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/orca-lite-gpui-proto "$app/Contents/MacOS/orca-lite-gpui"
cp ../../src-tauri/icons/icon.icns "$app/Contents/Resources/icon.icns"
# Its own identifier, so it can be installed beside the Tauri app.
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>dev.arcadesunlabs.orca-lite.gpui</string>
  <key>CFBundleName</key><string>$name</string>
  <key>CFBundleDisplayName</key><string>$name</string>
  <key>CFBundleExecutable</key><string>orca-lite-gpui</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint -s "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -quiet -volname "$name" -srcfolder "$stage" -format UDZO "$out/$name $version.dmg"
du -sh "$app" "$out/$name $version.dmg"
