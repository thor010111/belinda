#!/bin/sh
# Builds dist/Belinda.app. Run on a Mac.
set -eu
cd "$(dirname "$0")/.."
cargo build --release
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=dist/Belinda.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp target/release/belinda "$app/Contents/MacOS/belinda"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>belinda</string>
  <key>CFBundleIdentifier</key><string>io.github.belinda-wm.belinda</string>
  <key>CFBundleName</key><string>Belinda</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSUIElement</key><true/>
</dict>
</plist>
PLIST
# Set BELINDA_SIGN_ID to a certificate name to keep the Accessibility permission across rebuilds.
# The hardened runtime keeps other programs from loading code into Belinda and using its permission.
codesign --force --options runtime --sign "${BELINDA_SIGN_ID:--}" "$app"
echo "Built $app"
