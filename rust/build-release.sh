#!/bin/bash
# Builds the Mac app, the Windows installer and the command line package on a Mac: bash rust/build-release.sh OUT
# Tools live in ZOOP_TOOLS (Rust with the x86_64-pc-windows-gnullvm target, and llvm-mingw);
# makensis and 7zz come from Homebrew. ZOOP_SIGN_IDENTITY is the signing identity: keep the
# same one, or macOS asks every user for permissions again.
set -euo pipefail
[ $# = 1 ] || { echo "Use: build-release.sh OUT"; exit 1; }
: "${ZOOP_SIGN_IDENTITY:?Set ZOOP_SIGN_IDENTITY}"
mkdir -p "$1"; out=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
T=${ZOOP_TOOLS:-$HOME/Library/Caches/zoop-build}
[ -d "$T/rustup" ] && export RUSTUP_HOME=$T/rustup CARGO_HOME=$T/cargo PATH=$T/cargo/bin:$PATH
unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR # the packaging scripts read rust/target
export NODE_OPTIONS=${NODE_OPTIONS:---max-old-space-size=2560}
rm -f release/zoop-lab/Zoop-arm64.* release/zoop-lab/Zoop-Setup-x64.exe
bash rust/package-mac.sh
want=$(sed -n 's/^version="\(.*\)"/\1/p' rust/Cargo.toml | head -1)
got=$(rust/target/release/zoop-cli --version)
[ "$got" = "$want" ] || { echo "Built $got, expected $want"; exit 1; }
M=${LLVM_MINGW:-$(ls -d "$T"/llvm-mingw-* | tail -1)}
export PATH=$M/bin:$PATH LLVM_MINGW=$M
export MAKENSIS=${MAKENSIS:-/opt/homebrew/bin/makensis} SEVENZIP=${SEVENZIP:-/opt/homebrew/bin/7zz}
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
export CC_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-clang AR_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-ar
bash rust/package-windows.sh > /dev/null
rm -rf "$out/win32-x64"
cp -R release/zoop-lab/{Zoop-arm64.zip,Zoop-arm64.dmg,Zoop-Setup-x64.exe,win32-x64} "$out/"
# The command line as npm would have it, to install from the release: npm i -g .../zoop-cli.tgz
cli=$(mktemp -d); trap 'rm -rf "$cli"' EXIT
ZOOP_CLI_OUT=$cli node scripts/build-cli.mjs
(cd "$cli" && npm pack --silent > /dev/null && mv zoophq-cli-*.tgz "$out/zoop-cli.tgz")
(cd "$out" && shasum -a 256 Zoop-arm64.dmg Zoop-arm64.zip Zoop-Setup-x64.exe zoop-cli.tgz > SHA256SUMS)
echo BUILD-OK
