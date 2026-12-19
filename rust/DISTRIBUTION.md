# Distribution and update handoff

**Hold at 0.7.0-dev.1.** Only the separate Lab packages are for isolated evaluation. The unsigned identity layouts under release/unsigned are signing inputs for inspection. Never run or install them over Electron. Keep the existing 0.6.3 release, feed, publisher identities and key unchanged.

## Inputs and identity

Build in a clean checkout using the versions, cross compiler digest and commands in [README](README.md). Use locked npm and Cargo inputs. The renderer builder validates both target helpers against scripts/agent-desktop-checksums.json. The Windows point helper is compiled from point.cpp with static linking and the PE timestamp disabled. The repeat check compared its bytes and inspected imported DLLs. Rust notices are generated from the resolved target dependency graphs. Review all license obligations, source offers and upstream advisories before redistribution. Check the separate Microsoft WebView2 and codec redistribution terms. A deterministic inventory does not imply identical DMGs, timestamps, signatures or archives.

Default scripts build only com.pairkite.zoop.lab and the Zoop Lab installation. Use a fresh output directory and run these commands sequentially in the cross-build environment for the release layout rehearsal.

```sh
# Optional. Set a new destination to preserve previous unsigned layouts.
export ZOOP_UNSIGNED_DIR="$PWD/release/unsigned-watch"
bash rust/package-mac.sh --distribution
bash rust/package-windows.sh --distribution
node_modules/.bin/tsx rust/qa-transition.ts
```

The distribution feature selects the stable Rust channel and a separate Zoop profile. Mac retains app.windowharbor.desktop, Pairkite.app and Contents/MacOS/Pairkite for the 0.6.3 launcher. An existing registered path will therefore resolve to the replacement after an approved upgrade. Check any explicit profile arguments first. Rust refuses a Chromium profile. Windows stages a side-by-side per-user Zoop folder. Existing Pairkite.exe registrations continue to address the fallback until the owner switches. Preserve the Electron installation and its data throughout the trial.

## Owner-controlled signing stages

1. After release approval, set the actual stable version consistently in the Cargo packages and locks, Node build, macOS metadata, installer assets and test expectations. Rebuild both layouts. No dev version is eligible for activation. Verify dependency provenance and each unsigned input against a separate repeat build.
2. On macOS, the owner signs nested code, then the app, using the existing Developer ID team, trusted timestamp and reviewed hardened runtime entitlements. Notarize, staple and place only the reviewed bundle under release/signed/darwin-arm64. Set ZOOP_TEAM_ID to the trusted team identifier and run `bash rust/finish-mac.sh`. The script checks the app, embedded executables, team, system assessment, staple and version agreement before making containers. Sign, notarize and staple the final DMG. Verify both the extracted ZIP and mounted DMG under Gatekeeper.
3. On Windows, place the reviewed, timestamped runtime tree in release/signed/win32-x64. Keep Microsoft's signed loader. Use an owner-approved, offline x64 Evergreen runtime. Run `rust/finish-windows.ps1` with OfflineRuntime, RuntimeSHA256, PublisherCertificateSHA256 MakeNSIS, UninstallerFinalizer and FinalizerSHA256. It checks signed inputs and resources before building setup. The owner-supplied, hash-pinned finalizer receives only the generated uninstaller path. It must sign and verify the timestamp and publisher before returning success. Sign and timestamp setup separately. Inspect both on a clean VM. The isolated compiler rehearsal used an inert file check and a placeholder runtime. Neither was distributed. The PowerShell signing preflight and real prerequisite installation require Windows.
4. Compare the final signed flat clients to those inside the apps. Package the approved CLI and SDK with the guide, notices and checksums. The local package-clients script is for Lab only. Check aliases, agent configurations and offline installation with [CLIENTS](CLIENTS.md). Confirm permission continuity through real OS prompts. Never reset permissions to make a test pass.

## Transition from Electron

Use the [migration rehearsal](REHEARSAL.md) and [bridge release order](../docs/preview-updates.md#optional-move-to-native-zoop) before replacement. The native tag must be `zoop-transition-X.Y.Z`. A numeric tag could bypass the required bridge on older Macs. The owner-approved transitional Electron build must itself be accepted by the installed updater. Its opt-in export runs inside Electron with safeStorage. Transfer encrypted data only to a fresh, closed profile. With no approved bridge, keep Electron intact and re-pair explicitly. Neither path restores live grants. The original installer size floor remains for all stock clients. The smaller authenticated NSIS class only works after deploying a compatible bridge. Keep the legacy channel available until migration, installed agent paths and fallback have been proven. Never publish Lab manifests or binaries there.

## Rust update channels

The built-in origins use the repository's GitHub releases/download path with separate zoop-lab and zoop-stable tags. These are configured destinations, with no deployment in this rehearsal. A custom network profile requires offline staging. The normal Settings check first validates incoming or previously staged files. Otherwise it fetches zoop-darwin-arm64.json or zoop-win32-x64.json via HTTPS with bounded reads and restricted redirects. It verifies the signed inventory before requesting any content-addressed blob.

For a future authorized release, build from a **signed, trusted runtime tree** outside the output directory. The first command produces inventory.payload and the blobs. An authorized owner signs the exact bytes offline. The second command recomputes the inventory in a fresh location and verifies the detached base64 Ed25519 signature against the existing pinned key before it emits a channel manifest.

```sh
node rust/prepare-feed.mjs TREE darwin-arm64 X.Y.Z FIRST --distribution
node rust/prepare-feed.mjs TREE darwin-arm64 X.Y.Z SECOND --distribution --signature-file=SIGNATURE
```

Repeat for win32-x64. Omit the distribution flag only for the isolated Lab identity. Keep inventory.payload private to the build. Stage immutable zoop-SHA256.bin objects before the manifest. For an offline check, copy the verified envelope as zoop-release.json alongside the runtime files in Updates/incoming. Never extract unexpected installer extras into the update tree.

Lab and distribution builds check after 30 seconds and every six hours while idle. A busy session or failed check defers the next attempt for ten minutes. Download progress stays below 100% until verification finishes. An interrupted transfer drops its temporary files. A damaged inactive stage with the same signed manifest can be replaced on retry. The damaged copy is retained separately. A verified download installs right away when no Zoop window is open (agents start Zoop hidden). Otherwise Settings shows Restart to update. An already staged download is checked again on startup.

On Mac an update must satisfy the running app's own designated requirement, so it keeps the same code identity and macOS permissions. Distribution builds also pass Gatekeeper assessment. On Windows an update is never less trusted than the running app: Authenticode is required whenever the running app has it.

Publish the Lab feed after package-mac.sh and package-windows.sh with `bash rust/lab-feed.sh X.Y.Z-dev.N OUT --publish`. It signs both inventories with the key in ~/.config/pairkite-release (never copied into OUT), uploads new blobs, then both manifests, then removes blobs no manifest uses. To prove the whole path, run the lab-windows workflow with update_from set to a release holding an older installer: rust/qa-windows-update.ps1 installs it, starts it hidden and waits for it to switch to the new version.

Apply re-verifies the files, platform trust and idle state. The launcher consumes pending state once and checks the child's PID, exact version, authenticated status, bar and main readiness. A failed trial selects the known working tree, then the packaged launcher. A later broken active build can fall back to the previous healthy tree. Abandoned download directories are removed under the startup lock. Retain prior versions and backups until rollback has been independently rehearsed. Verify disk-full behavior, concurrent launches, clock skew, signing trust, actual release redirects and service availability with signed fixtures before authorizing any channel.
