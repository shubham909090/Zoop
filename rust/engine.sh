#!/bin/bash
# The engine that reads windows (agent-desktop), from its public source with engine.patch: with the
# limit it has, a table of 220 rows in Chrome is too long to be read. bash rust/engine.sh mac|windows
# replaces the one of the npm package in rust/bin. Built once per source, patch and compiler.
set -euo pipefail
cd "$(dirname "$0")"
# The commit that the npm package names as its source, in its signed provenance.
repo=https://github.com/vercel-labs/agent-desktop tag=v1.4.1 commit=e00ed7ab4b53e5dbbe2a01600783b33ca97fbd29
case "${1:-}" in
  mac) target=aarch64-apple-darwin file=agent-desktop-darwin-arm64 built=agent-desktop ;;
  windows) target=x86_64-pc-windows-gnullvm file=agent-desktop-win32-x64.exe built=agent-desktop.exe ;;
  *) echo "Use: engine.sh mac|windows"; exit 1 ;;
esac
here=$PWD
# Ours, not the one its source asks for.
export RUSTUP_TOOLCHAIN=${RUSTUP_TOOLCHAIN:-$(rustup show active-toolchain | cut -d' ' -f1)}
key=$( (echo "$commit $target"; rustc --version; cat engine.patch) | shasum -a 256 | cut -c1-16)
kept=${ZOOP_TOOLS:-$HOME/Library/Caches/zoop-build}/engine/$key
if [ ! -f "$kept/$file" ]; then
  work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
  git clone -q --depth 1 --branch "$tag" "$repo" "$work/src" 2>/dev/null
  cd "$work/src"
  [ "$(git rev-parse HEAD)" = "$commit" ] || { echo "Another source than expected"; exit 1; }
  git apply "$here/engine.patch"
  unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR
  cargo build --quiet --locked --release -p agent-desktop --target "$target" 2>"$work/log" || { tail -30 "$work/log"; exit 1; }
  mkdir -p "$kept"
  cp "target/$target/release/$built" "$kept/$file.new" && mv "$kept/$file.new" "$kept/$file"
  cd "$here"
fi
cp "$kept/$file" "bin/$file"
echo "Engine: $file $key"
