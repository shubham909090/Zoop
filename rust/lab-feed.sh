#!/bin/bash
# Lab update feed: sign the Mac and Windows trees and publish them to the rolling
# zoop-lab release, which installed Lab apps check every six hours.
#   bash rust/lab-feed.sh VERSION OUT [--publish]
# Run from the repository root after package-mac.sh and package-windows.sh.
# The signing key never leaves this machine and is never written to OUT.
set -euo pipefail
version=$1 out=$2
key="${ZOOP_UPDATE_KEY:-$HOME/.config/pairkite-release/updates.pem}"
[[ -f "$key" && ! -e "$out" ]]
mkdir -m 700 "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/darwin-arm64"
ditto -x -k release/zoop-lab/Zoop-arm64.zip "$work/darwin-arm64"
cp -R release/zoop-lab/win32-x64 "$work/win32-x64"
"$work/darwin-arm64/Zoop.app/Contents/MacOS/zoop" --version | grep -qxF "$version"
for target in darwin-arm64 win32-x64; do
  node rust/prepare-feed.mjs "$work/$target" "$target" "$version" "$work/first-$target"
  node -e 'const c=require("crypto"),fs=require("fs");const[k,p]=process.argv.slice(1);
    process.stdout.write(c.sign(null,fs.readFileSync(p),c.createPrivateKey(fs.readFileSync(k))).toString("base64"))' \
    "$key" "$work/first-$target/inventory.payload" > "$work/sig-$target"
  # Recomputes the inventory and checks the signature against the pinned public key.
  node rust/prepare-feed.mjs "$work/$target" "$target" "$version" "$work/second-$target" --signature-file="$work/sig-$target"
  # Both targets share some files (notices, skill). macOS cp -n fails on a skip.
  for f in "$work/second-$target"/zoop-*.bin; do [[ -e "$out/$(basename "$f")" ]] || cp "$f" "$out/"; done
  cp "$work/second-$target/zoop-$target.json" "$out/"
done
ls "$out" | wc -l
[[ "${3:-}" = --publish ]] || exit 0
repo=shubham909090/Zoop
gh release view zoop-lab -R "$repo" >/dev/null 2>&1 ||
  gh release create zoop-lab -R "$repo" --prerelease --latest=false --target "$(git rev-parse HEAD)" \
    --title "Zoop Lab update feed" --notes "Installed Zoop Lab apps update from here automatically. To install Lab, use the newest zoop-lab-v* release."
have=$(gh release view zoop-lab -R "$repo" --json assets -q '.assets[].name')
# Content-addressed blobs first, manifests last, so a checking app never sees a missing file.
# An upload may time out: a few tries each, and nothing is switched over until all are there.
upload() { for _ in 1 2 3; do gh release upload zoop-lab -R "$repo" --clobber "$@" && return; sleep 3; done; return 1; }
for f in "$out"/zoop-*.bin; do grep -qx "$(basename "$f")" <<<"$have" || upload "$f"; done
upload "$out"/zoop-darwin-arm64.json "$out"/zoop-win32-x64.json
for name in $have; do
  [[ "$name" = zoop-*.bin && ! -e "$out/$name" ]] && gh release delete-asset zoop-lab -R "$repo" "$name" -y
done
echo "Published Lab feed $version"
