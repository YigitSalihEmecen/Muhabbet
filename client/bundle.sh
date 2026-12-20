#!/bin/bash
# Builds Muhabbet.app (release) into dist/, signs it with a stable self-signed identity (so
# macOS privacy grants survive rebuilds), installs it to /Applications and
# zips a copy to share. Usage: [PUBLIC=1] client/bundle.sh [--no-install]
set -euo pipefail
cd "$(dirname "$0")/.."
# PUBLIC=1 leaves the default server out, for a build anyone can point at their own.
[ -z "${PUBLIC:-}" ] && [ -f .muhabbet-server ] && export MUHABBET_SERVER="$(cat .muhabbet-server)"
cargo build --release -p muhabbet
OUT="$HOME/Library/Caches/muhabbet-target/dist"; mkdir -p "$OUT" dist
APP="$OUT/Muhabbet.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$HOME/Library/Caches/muhabbet-target/release/muhabbet" "$APP/Contents/MacOS/Muhabbet"
swiftc -O -parse-as-library -target arm64-apple-macos14.2 bridge/Bridge.swift -o "$APP/Contents/MacOS/ClaudeBridge"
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
  <key>CFBundleShortVersionString</key><string>0.2.1</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Muhabbet uses your microphone in voice calls.</string>
  <key>NSCameraReactionEffectGesturesEnabledDefault</key><false/>
  <key>NSCameraUsageDescription</key><string>Muhabbet uses your camera when you turn on video.</string>
  <key>NSAudioCaptureUsageDescription</key><string>Muhabbet captures one app's audio when you share music or bring Claude into a call.</string>
</dict>
</plist>
PLIST
xattr -cr "$APP"
SIGN="$HOME/.muhabbet-signing"; KC="$SIGN/signing.keychain-db"; ID="Muhabbet Self-Signed"
if [ ! -f "$KC" ]; then
  mkdir -p "$SIGN"; chmod 700 "$SIGN"
  openssl rand -hex 24 > "$SIGN/pass"
  openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=$ID" \
    -addext "keyUsage=critical,digitalSignature" -addext "extendedKeyUsage=critical,codeSigning" \
    -keyout "$SIGN/key.pem" -out "$SIGN/cert.pem" 2>/dev/null
  openssl pkcs12 -export -inkey "$SIGN/key.pem" -in "$SIGN/cert.pem" -name "$ID" -passout "pass:$(cat "$SIGN/pass")" -out "$SIGN/id.p12"
  security create-keychain -p "$(cat "$SIGN/pass")" "$KC"
  security set-keychain-settings "$KC"
  security import "$SIGN/id.p12" -k "$KC" -P "$(cat "$SIGN/pass")" -T /usr/bin/codesign >/dev/null
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$(cat "$SIGN/pass")" "$KC" >/dev/null
  rm -f "$SIGN/key.pem" "$SIGN/id.p12"
fi
security unlock-keychain -p "$(cat "$SIGN/pass")" "$KC"
HASH=$(openssl x509 -in "$SIGN/cert.pem" -noout -fingerprint -sha1 | sed 's/.*=//; s/://g')
KEYCHAINS=$(security list-keychains -d user | tr -d '"' | xargs)
security list-keychains -d user -s $KEYCHAINS "$KC"
trap 'security list-keychains -d user -s $KEYCHAINS' EXIT
codesign --force --deep --keychain "$KC" --sign "$HASH" --entitlements /dev/stdin "$APP" <<'ENT'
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
