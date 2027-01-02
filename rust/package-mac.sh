#!/bin/bash
# From the repository root. Builds only the separate internal application.
set -euo pipefail
[[ "$(uname -m)" = arm64 && "$(uname)" = Darwin ]]
name="Zoop"
binary=zoop
id=com.pairkite.zoop.lab
args=()
if [[ "${1:-}" = --distribution ]]; then
  name=Pairkite
  binary=Pairkite
  id=app.windowharbor.desktop
  export TAURI_CONFIG='{"identifier":"app.windowharbor.desktop","productName":"Pairkite"}'
  args=(--features distribution)
fi
node rust/frontend.mjs
bash rust/engine.sh mac
short=$(sed -n 's/^version="\([0-9.]*\).*/\1/p' rust/Cargo.toml)
python3 rust/notices.py
# A file that was put back while a build ran would stay in the program as it was.
touch rust/*.m rust/*.c
cargo build --manifest-path rust/Cargo.toml --release --locked ${args[@]+"${args[@]}"}
out="$PWD/release/zoop-lab"
mkdir -p "$out"
work=$(mktemp -d "$out/.build.XXXXXX")
trap 'rm -rf "$work"' EXIT
app="$work/image/$name.app"
bin="$app/Contents/MacOS"
res="$app/Contents/Resources"
mkdir -p "$bin" "$res"
cp rust/target/release/zoop "$bin/$binary"
cp rust/target/release/zoop-cli "$bin/"
cp rust/bin/*darwin-arm64 "$bin/"
# As old as Info.plist promises. Else it runs only on the macOS of the build computer.
xcrun swiftc -O -target arm64-apple-macos13 native/Point.swift -o "$bin/PairkitePoint"
cp rust/bin/RUST-NOTICES.txt build/icon.icns skills/zoop/SKILL.md LICENSE THIRD_PARTY_NOTICES.md "$res/"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>$binary</string>
<key>CFBundleIdentifier</key><string>$id</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>icon.icns</string>
<key>CFBundleShortVersionString</key><string>$short</string>
<key>CFBundleVersion</key><string>2</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>LSUIElement</key><true/>
<key>NSHighResolutionCapable</key><true/>
<key>NSAccessibilityUsageDescription</key><string>Read and interact with windows during an approved session.</string>
<key>NSLocalNetworkUsageDescription</key><string>Your own computers reach each other directly on the same network. Without it they still connect, over the internet.</string>
<key>NSMicrophoneUsageDescription</key><string>Share your microphone only when you enable it for live viewing and approved recordings.</string>
<key>NSAudioCaptureUsageDescription</key><string>Include computer sound only in recordings you allow.</string>
<key>NSScreenCaptureUsageDescription</key><string>Share displays only after you approve screen sharing.</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
# ZOOP_SIGN_IDENTITY (a codesigning identity) keeps the same code identity across builds, so
# macOS keeps the Accessibility and Screen Recording grants. Ad hoc signing changes it every build.
sign="${ZOOP_SIGN_IDENTITY:--}"
for f in "$bin"/*; do
 lipo -verify_arch arm64 "$f"
 [[ "$binary" = Pairkite ]] && continue
 helper=()
 [[ "$(basename "$f")" != "$binary" ]] && helper=(--identifier "$id.$(basename "$f")")
 codesign --force --sign "$sign" ${helper[@]+"${helper[@]}"} --options runtime --timestamp=none "$f"
done
if [[ "$binary" = Pairkite ]]; then
  # Hand off only to the owner-controlled signing stage.
  stage="${ZOOP_UNSIGNED_DIR:-release/unsigned}"
  mkdir -p "$stage"
  mkdir "$stage/darwin-arm64"
  mv "$app" "$stage/darwin-arm64/"
  exit
fi
codesign --force --sign "$sign" --options runtime --timestamp=none "$app"
codesign --verify --deep --strict "$app"
"$bin/zoop" --version
archive="$out/Zoop-arm64.zip"
ditto -c -k --keepParent "$app" "$work/app.zip"
mv "$work/app.zip" "$archive"
ln -s /Applications "$work/image/Applications"
hdiutil create -quiet -srcfolder "$work/image" -volname "Zoop" -format UDZO "$work/lab.dmg"
hdiutil verify "$work/lab.dmg" >/dev/null
mv "$work/lab.dmg" "$out/Zoop-arm64.dmg"
(cd "$out"; shasum -a 256 Zoop-arm64.* > mac.sha256)
