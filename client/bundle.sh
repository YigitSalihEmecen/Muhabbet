#!/bin/bash
# Builds Muhabbet.app (release) into dist/, ad-hoc signs it, installs it to /Applications and
# zips a copy to share. Usage: client/bundle.sh [--no-install]
set -euo pipefail
cd "$(dirname "$0")/.."
[ -f .muhabbet-server ] && export MUHABBET_SERVER="$(cat .muhabbet-server)"
cargo build --release -p muhabbet
OUT="$HOME/Library/Caches/muhabbet-target/dist"; mkdir -p "$OUT" dist
APP="$OUT/Muhabbet.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$HOME/Library/Caches/muhabbet-target/release/muhabbet" "$APP/Contents/MacOS/Muhabbet"
[ -f client/assets/Muhabbet.icns ] && cp client/assets/Muhabbet.icns "$APP/Contents/Resources/"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Muhabbet</string>
  <key>CFBundleDisplayName</key><string>Muhabbet</string>
  <key>CFBundleIdentifier</key><string>app.muhabbet.client</string>
  <key>CFBundleExecutable</key><string>Muhabbet</string>
  <key>CFBundleIconFile</key><string>Muhabbet</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Muhabbet uses your microphone in voice calls.</string>
  <key>NSCameraUsageDescription</key><string>Muhabbet uses your camera when you turn on video.</string>
  <key>NSAudioCaptureUsageDescription</key><string>Muhabbet captures one app's audio when you share music.</string>
</dict>
</plist>
PLIST
xattr -cr "$APP"
codesign --force --deep --sign - --entitlements /dev/stdin "$APP" <<'ENT'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>com.apple.security.device.audio-input</key><true/>
  <key>com.apple.security.device.camera</key><true/>
</dict>
</plist>
ENT
xattr -cr "$APP"; codesign --verify "$APP"
(cd "$OUT" && rm -f Muhabbet-mac.zip && ditto -c -k --keepParent Muhabbet.app Muhabbet-mac.zip) && cp "$OUT/Muhabbet-mac.zip" dist/
if [ "${1:-}" != "--no-install" ]; then
  rm -rf /Applications/Muhabbet.app
  cp -R "$APP" /Applications/
  echo "Installed /Applications/Muhabbet.app"
fi
ls -lh dist/Muhabbet-mac.zip "$APP/Contents/MacOS/Muhabbet"
