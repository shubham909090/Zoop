# Zoop Lab for macOS arm64 and Windows x64

**Zoop Lab 0.7.0-dev.9 is a separate test prerelease.** It uses its own profile and requires new pairing. The Mac build is ad hoc signed for Apple silicon. The Windows x64 installer is unsigned and requires WebView2. It has no production publisher signatures, verified production upgrade or complete native workflow validation. Use only disposable accounts with synthetic data. See the [compatibility and validation matrix](MATRIX.md) and [full source inventory](inventory.tsv).

See [Watch live and Mac host verification](WATCH.md) for the latest privacy rules, local results and deferred attended tests. The [older Lab checksums](evidence/watch/SHA256SUMS) describe earlier fixtures. Use the checksums attached to the [test release](https://github.com/shubham909090/Zoop/releases/tag/zoop-lab-v0.7.0-dev.9) for these builds.

## Recordings

Under **Share screens**, optionally enable **Computer sound** (all apps and notifications) and **Microphone** (voice and surroundings). Both start off. The helper can select **Listen** in Watch live or the CLI viewer. Enable **Allow recording** separately to include the selected audio in videos. If the output device also exposes an input, sound capture may be unavailable. In **Recordings**, choose **Delete recording** to keep the rest of a visit. **Clear history** removes the entire visit.

## Clients

For a developer who wants no desktop install, the [Node client](../docs/cli.md) supports independent sessions and local app testing. It shares the protocol with the desktop apps. The [native console and SDK](CLIENTS.md) use a running desktop. This build includes worker assignments and separate terminals.

## Architecture

Tauri 2.13.1 uses WKWebView on macOS and WebView2 on Windows. The Rust executable owns the local endpoint, grants, request lifetimes, pairing proofs, cancellation, window state, native capture, transfers, storage, CLI and MCP. The desktop binary starts the GUI by default. The dedicated console binary has no WebView startup path. See [client installation and rollback](CLIENTS.md). The async Rust SDK lives in [client](client/src/lib.rs).

The renderer, AgentWorkspace, WebRTC signaling and recovery, browser media encoder and tool descriptions reuse TypeScript. The build bundles assets and replaces the Electron preload dependency with a Tauri adapter. The distribution contains no Node or Electron runtime. The build needs Node. The native desktop helper is pinned by scripts/agent-desktop-checksums.json. The Swift and source-built C++ point helpers verify foreground targets. Windows also needs an installed WebView2 runtime. The measured distribution requires WebView2 to be present. An optional build takes a hash-pinned standalone runtime.

The renderer still handles trusted approval UI. A review must cover the native command boundary and all consent controls before use with private data. Share screens can expose everything visible across displays, including other apps and notifications. Take control before private input. Until physical handoff is verified, end the session before working with sensitive content.

## Rebuild and test

Run from the repository root in a disposable macOS arm64 build environment. This run used macOS 27.2.1, Node 22.22.1, npm 10.9.4, Rust 1.100.1 with Clippy and rustfmt, Swift 6.4.2, Python 3.11 or later and FFmpeg with libvpx. The first build needs dependencies available locally or through the package managers. Locked dependencies do not guarantee byte-identical signed bundles or disk images.

```sh
set -eu
npm ci --ignore-scripts --no-audit --no-fund
npm run check
node --test scripts/relay/*.test.mjs qa/packaged/native-resources.test.cjs
node_modules/.bin/tsx rust/compat.ts
node rust/frontend.mjs
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
ffmpeg -nostdin -v error -f lavfi -i testsrc2=size=960x540:rate=12 \
  -t 3 -c:v libvpx -b:v 1200k -an "$work/test.webm"
(
  cd rust
  cargo fmt --all -- --check
  cargo clippy --locked --release --all-targets -- -D warnings
  ZOOP_TEST_WEBM="$work/test.webm" cargo test --locked --release
)
bash rust/qa-views.sh
bash rust/qa-movie.sh
bash rust/package-mac.sh
```

Set ZOOP_BASELINE to an absolute directory containing the original Pairkite-0.6.3-arm64-mac.zip, Pairkite-0.6.3-arm64.dmg, Pairkite-Setup-0.6.3-x64.exe, pairkite-cli-0.6.3.tgz and pairkite-update.json. Use trusted originals matching the evidence hashes. The Windows build compiles point.cpp using the pinned LLVM-MinGW compiler. The original installer is a read-only comparison input. No executable is taken from the reference packages.

Use llvm-mingw-20261215-ucrt-macos-universal.tar.xz with SHA-256 b4351e7d29b9b0a706802a29e9006b0c617e06608d8d781d521d463c783bf46c. Set LLVM_MINGW to its extracted directory. Set MAKENSIS and SEVENZIP to the makensis and 7zz executables. This run used NSIS 3.12 and 7-Zip 24.09. Run the two packagers sequentially because they regenerate the same frontend.

```sh
rustup target add x86_64-pc-windows-gnullvm
export ZOOP_BASELINE MAKENSIS SEVENZIP
(
  export PATH="$LLVM_MINGW/bin:$PATH"
  export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
  export CC_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-clang
  export AR_x86_64_pc_windows_gnullvm=x86_64-w64-mingw32-ar
  cargo clippy --manifest-path rust/Cargo.toml --locked --release --all-targets --target x86_64-pc-windows-gnullvm -- -D warnings
  bash rust/package-windows.sh
)
bash rust/package-clients.sh
ZOOP_CLIENT="$PWD/rust/target/release/zoop-cli" cargo test --manifest-path rust/Cargo.toml --release --locked --bin zoop client_contracts -- --ignored --nocapture
node rust/qa-transfer.mjs
python3 rust/qa-artifacts.py "$ZOOP_BASELINE"
python3 rust/qa-mac.py "$ZOOP_BASELINE"
(cd release/zoop-lab && shasum -a 256 -c mac.sha256 && shasum -a 256 -c windows.sha256 && shasum -a 256 -c clients.sha256)
```

The Mac comparison extracts both ZIPs, launches each in fresh temporary profiles with temporary home and skill paths, installs the original and new Node tarballs offline and checks console aliases, SDK and MCP against disconnected endpoints. It never grants desktop control. The artifact check mounts the image read-only, copies and verifies the app, checks a synthetic backup and extracts the Windows installers. Run with Python assertions enabled.

Real apps are tested on GitHub's throwaway computers (Windows Server 2025, Windows 11 on Arm and macOS): the workflow `real-apps.yml` on `main` installs a release, also a draft, and runs [qa-real-apps.mjs](qa-real-apps.mjs), which fills in web forms, writes and saves in Notepad or TextEdit, and uses Calculator, Settings and the file manager through the twelve plain tools. `lab-windows.yml` tests installing, the self-update and uninstalling. Never run the script on a computer somebody uses.

On a clean disposable x64 Windows VM, disconnect the network and run the following after staging the installer and a separately verified digest. The script writes a Lab shortcut and per-user uninstall entry, checks readiness and access denial, then uninstalls. Add `-Attended` for the Edge and WinForms workload in the [rehearsal](REHEARSAL.md). This script has not run on Windows.

```powershell
.\rust\qa-windows.ps1 -DisposableVM -Installer .\release\zoop-lab\Zoop-Setup-x64.exe -ExpectedSHA256 $digest
```

## Internal use and recovery

- Output goes to `release/zoop-lab`. Lab has the identifier `com.pairkite.zoop.lab`. On Mac copy Zoop Lab.app to a disposable test directory. On Windows the per-user destination is `%LOCALAPPDATA%\Programs\Zoop Lab`. Respect OS publisher and permission warnings. Do not bypass them.
- Invoke the installed executable as `zoop` below. On Mac the relative path is `Zoop Lab.app/Contents/MacOS/zoop`. The first argument can be `--user-data-dir=/absolute/test/path`. Use the same profile for the test app and its clients. A real Electron profile must stay separate.
- Run `zoop --cli guide`, `zoop --cli session` or `zoop --mcp`. Agent setup checks for Codex and Claude Code. It offers native confirmation before running a detected client and also provides manual commands and JSON. The registration path has only been checked with synthetic config data. Review the resolved executable before registering anything. Skill install writes to the selected client home. Test it only with temporary home variables. The SDK accepts an explicit profile and a JSON request, for example `zoop_client::call(profile, serde_json::json!({"kind":"session"})).await?`.
- In a disposable account only, request `zoop local start` and use the on-screen approval. Initially choose View only. Check `zoop local windows`, then end with the bar or `zoop local stop`. For remote use both people must compare the six digits and the owner must approve each connection. Do not replay an ambiguous action.
- For a closed, trusted test backup use `zoop import-backup /absolute/backup /absolute/new-directory`. The destination must be absent. The import copies recognized History-v1 records, media and network.json. Treat the latter as sensitive because it can include TURN credentials. Device secrets, browser state, live endpoint, permissions and approvals stay out. Re-pair explicitly or use the separate encrypted migration bridge. Never point Lab at the live installation or reset TCC.
- `zoop verify-package MANIFEST VERSION ARCHIVE` verifies the existing product ID, signature, stable version, exact file name, size and SHA-256. It does not install anything. Settings checks offline packages first, then the channel-specific HTTPS feed. Activation requires an idle session and fresh verification. The original Electron updater still needs a transitional release for smaller installers. See the [migration, update and rollback rehearsal](REHEARSAL.md). Neither Lab package has production naming or a signed update manifest.
- To return to 0.6.3, end access and quit Lab. Remove only the copied Lab bundle or use its own uninstaller. Keep all profile directories intact. Use the original Electron app with its original profile. An unhealthy staged Lab startup falls back to the previous executable. Data stays separate across the two products. Lab credentials and exported media require separate owner-managed removal.

## Earlier Lab observations before Watch live

Use the [additional test and recovery procedures](REHEARSAL.md). See the [Windows demonstration follow-up](DEMO.md) for the new consent, capture, focus, and batch contracts, timing evidence and outstanding native checks.

[Raw measurements](evidence/measurements.json), [package evidence](evidence/artifacts.json), [checksums](evidence/SHA256SUMS) and [test record](evidence/checks.txt) cover the builds from 17 December 2026. Sizes are regular file bytes. Mac totals exclude symlinks. Windows payload totals exclude generated uninstallers and independently provided OS components.

| Observed quantity | Electron 0.6.3 | Rust Lab |
|---|---:|---:|
| Mac DMG bytes | 115,166,428 | 12,493,196 |
| Mac ZIP bytes | 121,234,593 | 11,269,579 |
| Mac extracted app bytes | 278,918,729 | 33,411,562 |
| Windows setup bytes | 108,835,816 | 7,228,057 |
| Windows archive payload bytes | 348,216,837 | 25,313,886 |
| Mac median launch to first authenticated status, 3 runs | 191.14 ms | 181.33 ms |
| Mac median fresh CLI session query, 15 runs | 144.98 ms | 5.57 ms |

The Mac trials alternated order on the same machine. They used fresh profiles and normal filesystem caches. First status can precede a responsive UI. Process-tree samples at three seconds omit system-managed WebKit services and include a different number of processes. They cannot establish comparable total memory or CPU. No physical cold-start, production desktop workload latency, recording overhead, Windows installed footprint or Windows runtime measurements are available.

## RC decision checklist

See [distribution preparation](DISTRIBUTION.md) for unsigned staging, signing gates, update channels and continuity with the 0.6.3 launcher.

- [x] Preserve baseline, isolate Lab, lock dependencies, verify helper hashes, compile both targets and inspect packages.
- [x] Run local Rust, TypeScript, relay and resource tests, synthetic media decode, cross-client status and negative authorization checks.
- [x] Run mixed Chromium and WKWebView direct and relay-only test channels in both roles, including a two-second TURN outage. Verify a corrupt pending tree falls back during packaged Mac startup.
- [ ] Close every remaining native gate in [MATRIX.md](MATRIX.md). Include actual physical handoff, private input, lock, lost connections and failure under load.
- [ ] Complete installed-client setup, browser coverage, trusted consent review, offline WebView2 provisioning, storage transition and permission continuity. Audit dependencies, licenses and bundled notices.
- [ ] Establish a signed upgrade path accepted by 0.6.3. Verify staged artifacts, retain the previous app and data, check startup and restore on failure. Rehearse missing disk space, bad signatures, interrupted installation, relaunch failure and uninstall on both platforms.
- [ ] Verify production app IDs and entitlements. Sign nested code and app with Developer ID, notarize and staple Mac distribution. Authenticode-sign and timestamp Windows binaries and setup. Validate offline on fresh systems.
- [ ] Repeat performance trials including the browser processes, full UI and capture. Obtain a fresh release review of the final signed hashes. No release, repository push or hosted workflow was initiated here.
