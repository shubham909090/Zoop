#!/bin/bash
set -euo pipefail
out="$PWD/release/zoop-lab"
version=$(sed -n 's/^version="\([^"]*\)"/\1/p' rust/Cargo.toml)
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
ZOOP_CLI_OUT="$work/node" node scripts/build-cli.mjs
npm pack "$work/node" --ignore-scripts --offline --pack-destination "$out" --silent
cp -R rust/client "$work/zoop-client"
cp LICENSE "$work/zoop-client/"
cp rust/Cargo.lock "$work/zoop-client/"
CARGO_TARGET_DIR="$work/sdk-check" cargo check --offline --manifest-path "$work/zoop-client/Cargo.toml"
CARGO_TARGET_DIR="$work/sdk-check" cargo check --offline --locked --manifest-path "$work/zoop-client/Cargo.toml"
tar -czf "$out/zoop-client-rust.tar.gz" -C "$work" zoop-client
for target in darwin-arm64 win32-x64; do
    dir="$work/$target"
    mkdir -p "$dir"
    cp LICENSE THIRD_PARTY_NOTICES.md skills/pairkite/SKILL.md rust/CLIENTS.md "$dir/"
    cp rust/bin/RUST-NOTICES.txt "$dir/"
    if [[ "$target" = darwin-arm64 ]]; then
        ditto -x -k "$out/Zoop-arm64.zip" "$work/mac"
        cp "$work/mac/Zoop.app/Contents/MacOS/zoop-cli" "$dir/zoop"
        cp "$dir/zoop" "$dir/pairkite"
        cp "$dir/zoop" "$dir/windowharbor"
    else
        "${SEVENZIP:-7zz}" x -o"$work/installer" "$out/Zoop-Setup-x64.exe" cli/zoop.exe >/dev/null
        for name in zoop pairkite windowharbor; do
            cp "$work/installer/cli/zoop.exe" "$dir/$name.exe"
        done
    fi
    (cd "$dir"; zip -Xq "$work/$target.zip" ./*)
    mv "$work/$target.zip" "$out/zoop-cli-$target.zip"
done
(cd "$out"; shasum -a 256 zoop-cli-*.zip "zoophq-cli-$version.tgz" zoop-client-rust.tar.gz >clients.sha256)
