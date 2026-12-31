# Preview updates

Zoop 0.4.0 and later (called Pairkite then) download previews directly. You choose when to restart. Version 0.3.1 opens the releases page and needs one installer download.

## Trust and delivery

The preview client discovers version tags from the public Zoop GitHub repository. It accepts only a newer release with a numeric vX.Y.Z tag and a manifest signed by the Ed25519 key pinned in the app. A manifest cannot choose a URL. The app constructs the expected file name and release URL for the current system. A wrong product, version, size, digest or signature stops the update. The installer is checked again at restart.

The Windows x64 path opens the normal one-click NSIS installer. On Apple silicon, the ZIP is staged next to the installed application, then checked for the expected bundle ID, version and macOS code signature before replacement. A failed replacement or immediate relaunch error restores the previous app. This does not detect every later startup failure. Save work in other applications before updating.

Update signatures and OS publisher identities are separate. These previews use project signatures for updates and ad-hoc signing on Apple silicon. Apple notarization and Windows publisher signing are still outstanding. The native stable-channel path requires matching packaged release metadata. For background, see [Sparkle archive signatures](https://sparkle-project.org/documentation/), [Tauri updater signing](https://tauri.app/plugin/updater/) and [Electron native updates](https://www.electronjs.org/docs/latest/api/auto-updater).

## Publishing a preview

1. Verify both packages at the same commit. Place the Windows installer and Apple silicon ZIP in a clean release directory alongside the DMG.
2. On the release machine, run `node scripts/updates/sign.mjs X.Y.Z release/X.Y.Z`. The key lives outside the checkout. Set `PAIRKITE_SIGNING_FILE` to a protected file if using another location. Keep an encrypted backup offline. Never attach this file to a release or send it through chat.
3. Attach `pairkite-update.json` alongside the packages and checksums in a draft. Publish only when every file is present.
4. Test from a disposable copy of a lower version. Verify download progress, restart, the new version and saved device continuity. Test the installed Windows and Mac clients independently.

The initialization option is for a new project only. Replacing the public key without a migration would prevent existing apps from accepting new updates. Losing the private key would require a manual installer upgrade.

## Optional move to native Zoop

Keep the existing app and the new runtime on separate update channels. An installed 0.6.3 client can only receive a regular Electron update first. Ship the bridge as a normal numeric version tag with its usual installer sizes. Keep that bridge available for returning users. Never publish a native replacement with a numeric v tag on the Electron feed.

When separately authorized, package a higher stable version under the tag `zoop-transition-X.Y.Z` with the same two platform file names used above. Run `node scripts/updates/sign.mjs X.Y.Z DIRECTORY --zoop-transition` on the verified publisher-signed inputs. This signs the channel marker for both platforms and the compact installer class on Windows. Keep a numeric Electron bridge and the transition among the 20 most recent releases. The preview bridge checks both tags, requires a matching signed channel and excludes explicitly selected Chromium profiles from the switch. Stock 0.6.3 ignores the transition tag.

Selecting **Restart to update** offers an encrypted backup or a new profile. Cancel leaves the package ready. Export requires a new file and an unlocked vault. Keep the recovery code separate. Restoring saved devices still requires manual import on the same computer. No active access carries over. History remains in the original profile.

Windows leaves the Electron installation available. Apple silicon checks platform trust, then archives the previous app in `Electron-Recovery-*/Pairkite.app.zip` in the existing Electron profile before replacing the app. A failure to create or test the ZIP stops replacement. If the first native startup fails after Electron has already quit, close the new app and restore that archive to the original location. Subsequent native updates use their own signed runtime inventory and startup health check.
