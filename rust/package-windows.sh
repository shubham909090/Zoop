#!/bin/bash
# Cross-build only from the pinned native source and checked dependencies.
set -euo pipefail
: "${MAKENSIS:=makensis}" "${SEVENZIP:=7zz}"
node rust/frontend.mjs
bash rust/engine.sh windows
python3 rust/notices.py
mkdir -p release/zoop-lab
bash rust/build-point.sh
check(){ echo "$1  $2" | shasum -a 256 -c -; }
if [[ "${1:-}" = --distribution ]]; then
  export TAURI_CONFIG='{"identifier":"app.windowharbor.desktop","productName":"Zoop"}'
  cargo build --features distribution --locked --release --manifest-path rust/Cargo.toml --target x86_64-pc-windows-gnullvm
  stage="${ZOOP_UNSIGNED_DIR:-release/unsigned}"
  dir="$stage/win32-x64"
  mkdir -p "$stage"
  mkdir "$dir"
  mkdir "$dir/cli"
  src=rust/target/x86_64-pc-windows-gnullvm/release
  cp "$src/zoop.exe" "$src/WebView2Loader.dll" rust/bin/agent-desktop-win32-x64.exe rust/bin/PairkitePoint.exe rust/bin/RUST-NOTICES.txt skills/pairkite/SKILL.md LICENSE THIRD_PARTY_NOTICES.md "$dir/"
  cp "$src/zoop-cli.exe" "$dir/cli/zoop.exe"
  exit
fi
cargo build --locked --release --manifest-path rust/Cargo.toml --target x86_64-pc-windows-gnullvm
if [[ -n "${ZOOP_WEBVIEW2:-}" ]]; then
  [[ "$ZOOP_WEBVIEW2" = /* && -f "$ZOOP_WEBVIEW2" && ! -L "$ZOOP_WEBVIEW2" ]]
  [[ "${ZOOP_WEBVIEW2_SHA256:-}" =~ ^[a-f0-9]{64}$ ]]
  check "$ZOOP_WEBVIEW2_SHA256" "$ZOOP_WEBVIEW2"
  "$MAKENSIS" -V2 "-DZOOP_WEBVIEW2=$ZOOP_WEBVIEW2" rust/installer.nsi
else
  "$MAKENSIS" -V2 rust/installer.nsi
fi
# The same files the installer writes, for the signed update feed (rust/lab-feed.sh).
tree=release/zoop-lab/win32-x64
rm -rf "$tree"
mkdir -p "$tree/cli"
src=rust/target/x86_64-pc-windows-gnullvm/release
cp "$src/zoop.exe" "$src/WebView2Loader.dll" rust/bin/agent-desktop-win32-x64.exe rust/bin/PairkitePoint.exe rust/bin/RUST-NOTICES.txt skills/pairkite/SKILL.md LICENSE THIRD_PARTY_NOTICES.md "$tree/"
cp "$src/zoop-cli.exe" "$tree/cli/zoop.exe"
cd release/zoop-lab
"$SEVENZIP" t Zoop-Setup-x64.exe
"$SEVENZIP" l Zoop-Setup-x64.exe
shasum -a 256 Zoop-Setup-x64.exe > windows.sha256
