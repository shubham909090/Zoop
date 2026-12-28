# Zoop Lab release rehearsal

Run the [Watch live and Mac host checks](WATCH.md) alongside this rehearsal.

**Release hold, 17 December 2026.** These are isolated internal builds. Keep installed 0.6.3 and its profile intact. The [matrix](MATRIX.md) separates implemented behavior from pending OS tests. [Checks](evidence/checks.txt) and [digests](evidence/SHA256SUMS) identify the local run. There is no authorization to sign, publish or install on a personal machine.

## Reproduce the additional checks

Use the [build environment](README.md) from the repository root. The mixed tests need the original Git object 3d3e76cb95b8e17ef6a9677dbb15405a9e6af3e3. The direct and relay runs require the pinned development Electron runtime. The relay run needs a local coturn executable. Both peers use disposable data. The relay binds only to 127.0.0.1, uses a private configuration, fresh credentials and database, and exits with the harness.

```sh
node rust/qa-mixed.mjs
ZOOP_062=1 node rust/qa-mixed.mjs
cargo test --locked --release --manifest-path rust/Cargo.toml --bin zoop mixed_peer -- --ignored
ZOOP_062=1 cargo test --locked --release --manifest-path rust/Cargo.toml --bin zoop mixed_peer -- --ignored
ZOOP_BOTH_RUST=1 node rust/qa-rtc.mjs
ZOOP_BOTH_RUST=1 node rust/qa-rtc.mjs --relay
ZOOP_062=1 node rust/qa-rtc.mjs
node rust/qa-rtc.mjs
node rust/qa-rtc.mjs --relay
ZOOP_COST="$PWD/release/zoop-lab/frame-cost.json" cargo test --manifest-path rust/Cargo.toml --release --locked frame_cost -- --ignored
bash rust/qa-views.sh
cp release/zoop-lab/views.json release/zoop-lab/idle.json
bash rust/qa-movie.sh & movie=$!
sleep 6
bash rust/qa-views.sh
cp release/zoop-lab/views.json release/zoop-lab/views-recording.json
mv release/zoop-lab/idle.json release/zoop-lab/views.json
wait "$movie"
# After both local packages have been built
node_modules/.bin/tsx rust/qa-bridge.ts
```

The two WebRTC roles run the baseline protocol and recovery logic in Chromium and the current sources in a nonpersistent WKWebView. File exchange replaces signaling in the test. The test compares actual SDP fingerprints and exchanges fixture HMAC proofs over the resulting transcript. Separate native tests check production proof generation and denial. The WebRTC test sends a counted request without a reply, forces reconnection state, narrows grants and checks 200 kB of Unicode content. Relay mode asserts every candidate is a relay and suspends only the test TURN server for two seconds. Resync begins during the outage. The test fails if the exchange finishes while suspended, if the action count exceeds one or if either peer fails to pause. A separate Rust loopback test changes the QUIC endpoint address with pinned identities and requires a fresh payload. Full app pairing, automatic route changes, WAN loss, iroh relay and credential rotation still need two isolated hosts.

## Migration and rollback

1. Use synthetic test accounts. The bridge requires a new owner-authorized Electron build. With the [separate transition tag](../docs/preview-updates.md#optional-move-to-native-zoop), test cancelling at both dialogs, exporting and continuing, and choosing a fresh profile. The standalone export remains available. Stock 0.6.3 has no export switch. Preserve a closed 0.6.3 backup. Launch the **bridge build** of Electron with `--prepare-zoop-migration` against an isolated test profile. Cancel and check nothing is written. Repeat with explicit confirmation, choose a new file and keep the recovery code private. The bridge reads saved devices through Electron safeStorage. It transfers sound and remember preferences and encrypts the export with ChaCha20-Poly1305. The two factors must stay separate. The stock 0.6.3 executable lacks this action.
2. Quit both apps. Run `zoop import-backup /absolute/test-backup /absolute/new-lab` for recognized History and network settings. Use a fresh empty Lab directory if no portable files exist. Then run `zoop --user-data-dir=/absolute/new-lab import-pairings /absolute/export.enc`. Enter the code privately in a terminal. Wrong keys, malformed records and destination collisions must fail. Verify the original backup, never copy the Electron credential blob into Lab and never reset TCC. Retain only the encrypted backup needed for recovery.
3. Launch Lab with that same explicit directory. Verify sound and remember choices, unlock and compare paired IDs. The owner must approve each new session. Screen sharing, recording, control, commands and shell all require new approval. After revocation, reconnect and confirm the narrower choices. Two unrelated devices with the same name must remain separate. Test selective deletion, playback markers and agent access to a selected completed session after disconnect, then revoke and check denial. Previously unpaired sessions retain their individual IDs.
4. End all access, quit Lab and use the unchanged Electron backup to rehearse recovery. There is no reverse synchronization. The synthetic migration vector covers the format and refusal tests. Native vault access, identity continuity, actual OS prompts and profile retention still require attended validation.

## Updates

See [distribution preparation](DISTRIBUTION.md). The Lab feed, the future stable Rust feed and the Electron installer bridge use separate assets.

- Lab checks a prepositioned, extracted tree at `PROFILE/Updates/incoming`. Generate exact signing bytes **outside** the tree with `node rust/release-inventory.mjs TREE darwin-arm64 X.Y.Z > payload.json` or use `win32-x64`. Use a stable higher version matching the executable. The tree contains the signed app bundle or the installed Windows runtime files. The detached envelope at its root is `zoop-release.json` with string fields `payload` and `signature`. The latter is base64 Ed25519 over the exact payload bytes. Key custody belongs to the release owner. The generator never reads a signing key.
- Check in Settings. Each file, size, hash, product, platform and signature must validate, including native app trust. Apply rechecks the staged version while idle. Startup consumes the pending pointer, checks the tree again and requires the exact spawned PID, authenticated endpoint, version, main and bar readiness. A failed trial falls back to the last active version or the original installation. The launcher preserves original files. Test interruption before restart, unavailable vault, disk full and a broken UI against production-signed fixtures. Rehearse recovery from backup before any incompatible data change.
- The local tests cover inventory determinism on both packages, tampering, key mismatch, simulated launch failure and an actual corrupt pending package on macOS. No package was signed with a production key. The Lab builds cannot satisfy production trust checks.
- For the legacy updater, `--zoop-transition` (formerly `--zoop-nsis-x64`) opts the signing tool into a distinct authenticated Windows installer format after PE and NSIS checks. The signed Windows entry allows a 5,000,000 byte floor. Unmarked entries retain 10,000,000. The exact file, version, key, declared size and SHA-256 remain mandatory. A fixture key signed the actual package bytes in a temporary directory. Stock 0.6.3 still requires a separately authorized transitional build satisfying its old floor. Do not point its update channel at these artifacts. The loopback update service exercises real HTTP downloads with disposable signing keys, session cancellation, damage repair and progress. The launcher test starts a child test process with real authenticated IPC and simulated UI readiness. It rejects the wrong version and waits for both readiness flags. The multi-update rehearsal checks that a second update preserves its predecessor and refuses an immediate retry of a failed release. Production endpoint deployment, identity continuity and signed activation remain open.

## Windows x64

Use a fresh snapshot, x64 PowerShell and synthetic fixtures with no account signed into Edge. Stage both scripts and the installer offline. Supply the digest from a separately trusted copy of the checksums. No input is sent to a machine outside this disposable test.

```powershell
.\rust\qa-windows.ps1 -DisposableVM -Attended -Installer .\release\zoop-lab\Zoop-Setup-x64.exe -ExpectedSHA256 $digest
```

Without `-Attended`, the harness checks install, denied access, startup, installed bytes and uninstall. The attended run additionally starts two private Edge windows and a WinForms process, verifies PID and title, times six three-window reads and batches, requires a single counted click, rejects stale refs, checks Take control and Give back, then ends access. Leave the pointer idle between prompts. Any ambiguous outcome ends the run. Preserve failures and timings and restore the disposable VM snapshot. This script has not run on Windows.

Repeat without WebView2. The standard installer must refuse before writing app files. The optional offline build requires an approved Microsoft standalone x64 runtime at an absolute `ZOOP_WEBVIEW2` path and an independently pinned lowercase `ZOOP_WEBVIEW2_SHA256`. The script verifies that digest before embedding. Validate the publisher and redistribution terms before building. Recheck detection after installation using [Microsoft's WebView2 deployment guidance](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution). The measured EXE excludes that runtime.

Also test Explorer, Office and third-party exact shortcut names, conflicting shortcuts, argument-bearing links, system surfaces, duplicate tabs, secure fields, UAC, a foreground switch during input and complete lock. Use the [native sequence](MATRIX.md#native-rehearsal-sequence) for attended remote workflows, physical handoff, display changes and real two-machine transfers. Repeat the Sol workload on both releases, including failures and operation counts. Rehearse offline installation, failed updates and uninstall from clean snapshots. Record signatures, OS builds, WebView versions and per-run timings. Keep the hold until all open gates have evidence and a fresh release review.
