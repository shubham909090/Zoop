# Zoop verification

## Zoop Lab 0.7.0-dev.9 preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/zoop-lab-v0.7.0-dev.9) · [Windows install and self-update test](https://github.com/shubham909090/Zoop/actions/runs/50822514882) · [Small reads and looks](https://github.com/shubham909090/Zoop/blob/zoop/rust-release-candidate/docs/fast-workflows.md#keep-reads-small-zoop-lab-070-dev9)

Reads print one line per control. `--limit` keeps them short, and `--changes` is a look that lists only what changed. A look issues no references and leaves existing ones working. `wait-for` reads until text appears, for up to five minutes. On a Mac, the window list shows Chrome profiles, and a Chrome window behind others is refreshed before it is read. On Windows, a frozen app or an administrator window is refused at once. Electron 0.6.8 connects to Lab dev.9 as before. A look sent to an Electron host becomes an ordinary read and says so.

- Lab passed client contracts against 0.6.3, plus the transfer, artifact and Mac package checks. It also passed 391 app tests and 75 Rust tests, and Mac and Windows lint. Read-only live checks ran on a Mac.
- On a hosted Windows runner, Lab installed, started hidden, reopened, quit and uninstalled. An installed dev.8 then updated itself to dev.9 from the live feed while hidden. On one rerun, Lab missed the 20-second agent endpoint limit at its first start. The next rerun passed.
- All uploaded digests matched. Both public feed manifests verified against the pinned key.

## Zoop 0.6.8 Electron preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.6.8) · [Windows verification](https://github.com/shubham909090/Zoop/actions/runs/50528622627) · [Rust Lab dev.8](https://github.com/shubham909090/Zoop/releases/tag/zoop-lab-v0.7.0-dev.8) · [Lab Windows install and self-update test](https://github.com/shubham909090/Zoop/actions/runs/50539014049) · [Cross-machine saved-device test](https://github.com/shubham909090/Zoop/actions/runs/50537982154)

Settings shows Accessibility, Screen Recording and Microphone with live status and one Turn on button each. A refused microphone or computer sound turns off only that switch instead of stopping screen sharing. On Windows, an agent cold start runs hidden with a tray icon, and closing the window hides it to the tray.

- Electron passed 380 tests, the typecheck, the session rehearsal and the Windows runner checks, including a new hidden-start check.
- Lab dev.6 passed contracts against 0.6.3, transfer, artifact and Mac package checks, Rust and renderer tests, Mac and Windows lint, and the first hosted Windows install test for Lab (install, hidden start, second launch reopens the window, close to tray, quit, uninstall).
- All uploaded digests matched, and the public manifest matched the signed file. On the owner's Mac, dev.6 kept its Accessibility and Screen Recording grants across the update and read Chrome with no prompts.

## Zoop 0.6.7 Electron preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.6.7) · [Windows verification](https://github.com/shubham909090/Zoop/actions/runs/50525383063) · [Rust Lab dev.5](https://github.com/shubham909090/Zoop/releases/tag/zoop-lab-v0.7.0-dev.5)

The local approval is one prompt, **Allow** or **Not now**, and Allow is remembered. The first local start asks macOS for Accessibility and Screen Recording together. Lab dev.5 also fixes window reads that always failed with `PERM_DENIED`: Lab created the helper's state folder readable by other users, and the error was misreported as missing Accessibility.

- Electron passed 380 tests, the typecheck and the session rehearsal. On Windows, a packaged-terminal timeout and a recording-resume check failed once, then passed on rerun with no code change.
- Lab dev.5 passed client contracts against 0.6.3, transfer, artifact and Mac package checks, Rust tests and Mac and Windows lint. On a Mac, a local agent found a Chrome profile and read a LinkedIn settings page with no prompts.
- All uploaded digests matched, and the public manifest matched the signed file.

## Zoop 0.6.6 Electron preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.6.6) · [Windows verification](https://github.com/shubham909090/Zoop/actions/runs/50521396131) · [Rust Lab dev.4](https://github.com/shubham909090/Zoop/releases/tag/zoop-lab-v0.7.0-dev.4)

Local agents are approved once with **Always allow**. After that they start in the background with no window, bar, prompt or expiry, and owner input does not pause them. The first local start asks macOS for Accessibility. A Codex review of the trust changes found 12 issues; 9 were fixed. Dropped: a same-user process writing the profile (accepted policy) and two rare two-agent timing cases.

- The Windows runner passed install, MCP, multi-app control, admin elevation, packet loss and disconnect checks. Electron passed 380 tests and the typecheck.
- The Lab dev.4 Mac app is signed with a stable Apple Development identity. It passed client contracts against 0.6.3, transfer, artifact and Mac package checks. A cold `zoop local session` started it as a background-only app (no Dock icon, no window) in about 1.3 s.
- All six uploaded digests matched, and the public manifest matched the signed file. The Always-allow click and the macOS Accessibility grant still need the owner's first run.

## Zoop 0.6.5 Electron preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.6.5) · [Review guide](docs/review.md)

Adds on-device flows (`remote_flow`), incremental screen reads, adaptive screenshot pacing and owner-approved exact admin commands. Admin commands need 0.6.5 or Zoop Lab 0.7.0-dev.3 on the shared computer. Older hosts refuse them.

[Windows verification](https://github.com/shubham909090/Zoop/actions/runs/50353790707) · [Release source](https://github.com/shubham909090/Zoop/tree/v0.6.5) · [Rust Lab dev.3](https://github.com/shubham909090/Zoop/releases/tag/zoop-lab-v0.7.0-dev.3) · [Benchmarks](docs/performance.md)

- Windows x64 passed install, MCP (21 tools), uninstall, multi-app control, packet loss and disconnect checks. Admin commands ran through real UAC elevation at high integrity: exit codes 7, 0, 1 and 124 (300 s limit, tested at 3 s with the process tree stopped), Unicode and quoted output, and plain-text errors.
- On Apple silicon, 379 app tests passed. The macOS command wrapper was tested without the password prompt: exit codes, quoting, process-group timeout and long UTF-8 output. The elevated macOS prompt itself was not exercised.
- In local benchmarks, six tasks went from 19 tool calls to 6. Repeated screen reads fell from 19 KB to 1.63 KB. The slowest 5% of screenshots fell from 1.29 s to 0.50 s, while the median rose from 54 to 113 ms when pacing was active. These measurements exclude model time and internet latency.
- All six uploaded file digests matched. The public manifest verified both update packages with the pinned key. The public Node package installed and reported 0.6.5. A physical Mac and Windows pair remains unverified.

## Zoop 0.6.4 Electron preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.6.4) · [Review guide](docs/review.md)

Includes standalone Node CLI sessions, Watch live with optional sound, recording audio, per-video deletion, worker assignments, separate shells, Mac project selection and quit controls. Use a fresh invite with Zoop Lab 0.7.0-dev.2. Each app updates separately. Hardware permissions and app controls depend on the host OS.

[Windows verification](https://github.com/shubham909090/Zoop/actions/runs/50135406031) · [Release source](https://github.com/shubham909090/Zoop/tree/v0.6.4) · [Rust Lab dev.2](https://github.com/shubham909090/Zoop/releases/tag/zoop-lab-v0.7.0-dev.2)

- Windows x64 passed install, MCP, uninstall, multi-app control, background recording, history playback, permission withdrawal, packet loss and disconnect checks. Two four-action Chrome batches took 246 and 247 ms on the hosted test desktop. These are local test timings.
- On Apple silicon, the DMG and ZIP passed bundle verification. The two desktop clients and both Node packages matched on 40 command requests and 17 MCP schemas. Each client reached both desktop apps in isolated profiles and refused remote work while disconnected.
- Chromium and WebKit fixtures passed in both directions over direct WebRTC and local TURN with a two-second outage, including muted and audible sample frames. The 0.6.3 fallback connected without Watch live. A physical Mac and Windows pair with real sound and microphone input remains unverified.
- All six uploaded file digests matched. The 0.6.3 updater found the public release and verified both downloads through a simulated installer handoff. The public Node package installed and reported 0.6.4.

## Zoop 0.6.3 preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.6.3) · [Windows x64 verification](https://github.com/shubham909090/Zoop/actions/runs/50040367994) · [Source](https://github.com/shubham909090/Zoop/commit/3d3e76cb95b8e17ef6a9677dbb15405a9e6af3e3)

With recording enabled, a helper can save separate videos during the same screen share. Turn off **Allow recording** to revoke it. In **History**, select an action timestamp to play from just before that step. Both computers should update for [recording and playback](docs/guide.md#record-while-you-work) and [faster verified actions](docs/fast-workflows.md#recover-a-missing-control).

The Windows runner installed and removed the app, checked CLI and MCP, and exercised desktop controls in Chrome, Explorer and Notepad. The two-instance rehearsal recorded two videos under one grant, checked that revocation blocked another recording and verified playback in History. Separate runs tested packet loss, reconnection and unexpected disconnects.

On this runner, a four-action Chrome batch took 189 ms and 183 ms. A combined read of Chrome, Explorer and Notepad took 1,736 ms. The two apps used a loopback connection. These timings exclude internet latency and model reasoning.

On Apple silicon, 305 app tests and 22 packaging and relay checks passed. The local session rehearsal covered handoff and saved reconnects. A synthetic video test verified MP4 seeking, WebM compatibility and exclusion of paused frames. The Mac updater replaced a disposable 0.6.2 bundle and restored it on simulated relaunch failure. The DMG and ZIP contained the same application archive.

The preview updater found 0.6.3 from 0.6.2, verified the signed manifest and downloaded both public packages. This check stopped at the installer handoff. Apple notarization and Windows publisher signing remain pending.

## Zoop 0.6.2 preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.6.2) · [Windows x64 verification](https://github.com/shubham909090/Zoop/actions/runs/50015341687) · [Source](https://github.com/shubham909090/Zoop/commit/8c8881de5cfc96e967741d87ed20ac88b0eb8b4d)

History, Agent setup and Settings are in the top right. Use the gear for manual updates. The Windows installer is 108.8 MB, down from 119.5 MB in 0.6.0. Full-package compression reduces the download by 8.9%. The installation still includes the desktop runtime and works offline.

Choose **Allow recording** during approval for videos of all displays. Computer sound and microphone are separate opt-ins. **Take control** pauses sharing and recording. **Give back** resumes them in the same session unless the owner turned them off. Running commands stop, the shell closes and the agent must inspect the new state before acting. [Recording and privacy](docs/guide.md#record-while-you-work)

The disposable Windows runner installed the package, opened it, checked the CLI and MCP bridge and uninstalled it. A two-instance rehearsal on the runner checked screen capture, visible typing, pausing for the owner, recording after handback, playback and revocation. Separate sessions tested packet loss and disconnects. The Mac package was built and checked locally. The Mac and Windows packages contain matching renderer HTML, JavaScript and CSS.

On this Windows runner, a batch of four Chrome actions took 220 and 232 ms in two trials. Separate calls took 2,095 and 456 ms. A combined read of Chrome, Explorer and Notepad took 1,778 ms. These are individual measurements on a loopback connection. Internet latency and model reasoning are outside the measurement.

The project signs its update manifest. The Windows publisher remains unverified and macOS notarization is pending.

## Zoop 0.6.0 preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.6.0) · [Desktop checks](https://github.com/shubham909090/Zoop/actions/runs/49941432283) · [Source](https://github.com/shubham909090/Zoop/commit/55f0ac2e6989a3c83c1ee523e7ebfd5ebbcad597)

The [internet check](https://github.com/shubham909090/Zoop/actions/runs/49941435663) connected a Mac helper to a disposable hosted Windows computer. The helper observed an iroh relay during the encrypted handshake. Both comparison codes matched. View-only approval allowed native status, withdrawal blocked a second request and ending disconnected both sides. No custom TURN file was supplied. The check used the source build and test accounts. It did not exercise full desktop input over the public network.

The [local CLI](docs/fast-workflows.md#local-testing) uses a separate, explicitly approved target in the running desktop app. Permissions start at view or app control. Screen sharing and commands require separate grants. The Node tarball installed offline in a temporary profile, both aliases ran, and the optional skill installed in each supported location. Existing skill changes are preserved.

On the [Windows x64 runner](https://github.com/shubham909090/Zoop/actions/runs/49941432283/job/153930372443), three disposable native windows were read together in 440 ms. Three separate CLI processes clicked their own controls and verified all changes in 1,529 ms total. Each app reported exactly one click. Local approval was simulated. The controls, IPC, input and receipts were real. A separate two-instance WebRTC check read Chrome, Explorer and Notepad in 1,725 ms with a loopback relay. These individual measurements exclude internet latency and model reasoning.

The [published Windows upgrade](https://github.com/shubham909090/Zoop/actions/runs/49942848581) took an installed 0.4.0 client through its own update UI and verified 0.6.0, a new window and a responding CLI. The multi-app rehearsal also passed. On Mac the updater replaced a temporary 0.5.1 copy and the public feed delivered the verified 0.6.0 archive. The Mac relaunch was simulated.

Existing installations and updates keep the Pairkite name. The project signs the in-app update manifest. The OS publishers remain unverified and the Mac app is not notarized. Community relays have no uptime commitment. Physical input takeover on the owner's laptop remains an attended check.

## Pairkite 0.5.1 preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.5.1) · [Desktop checks](https://github.com/shubham909090/Zoop/actions/runs/49922253994) · [Build source](https://github.com/shubham909090/Zoop/commit/68f565a24ea20149b974db082b6d148ab0fc2dc7)

The approval button fits **Allow session commands**. The floating bar keeps control and End visible, with a screen tint during remote control and the last-used time beside a saved computer. **Share screens** covers all displays for this connection only. The helper can review earlier sessions and clear one at a time.

The [Windows x64 job](https://github.com/shubham909090/Zoop/actions/runs/49921268422/job/153860275615) exercised the installer, launch and uninstall. Two local apps connected on a disposable Windows desktop. The agent read controls across apps, used Start and Notepad, minimized, restored and focused Notepad, captured a screenshot and transferred a WebM clip. Changing focus blocked visible input. The same job checked handoff, packet loss, revocation, lock and saved-device reconnection. A small Electron fixture took 1,380 ms on first read and 157 ms on the next read. These are observations from one run.

The initial Mac test mistook a new window for a command review after two commands had completed. The [follow-up checks](https://github.com/shubham909090/Zoop/actions/runs/49922253994) distinguish the control tint and live strip from permission prompts and check that approved media can be retrieved after restart and deleted. Both Apple silicon and Windows x64 passed. Only the rehearsal script changed between the two runs.

The [Windows upgrade test](https://github.com/shubham909090/Zoop/actions/runs/49923360977) installed the public 0.4.0 build, updated through the installed UI and verified version 0.5.1, a new window and a responding CLI. On Mac the downloaded archive was checked against the build before release. The active support session was left running on 0.5.0.

These tests use disposable local sessions. Full capture on a physical Mac and multiple physical displays remain unverified. The preview has a signed update manifest. Trusted publisher signing, Apple notarization and a managed relay remain outstanding.

## Pairkite 0.5.0 preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.5.0) · [Desktop checks](https://github.com/shubham909090/Zoop/actions/runs/49912616789) · [Build source](https://github.com/shubham909090/Zoop/commit/1924c1e1553f4fe89748a9c96452dcebd2053855)

Install on both computers. The person sharing can take control from the live bar, work privately, then give access back. Taking control closes the interactive terminal, stops capture and clears pending requests. The helper needs fresh window references. The [guide](docs/guide.md#taking-control) explains the controls.

The [Windows rehearsal](https://github.com/shubham909090/Zoop/actions/runs/49912454573) exercised a real desktop fixture, visual input, a window switch, video retrieval, shell continuity and handoff. On Apple silicon, local fixture checks covered background controls and the native click helper, including Unicode typing and refusal after a focus change. Full Mac window recording and transfer still need an attended test with Screen Recording permission.

The [Windows update test](https://github.com/shubham909090/Zoop/actions/runs/49914468348) installed the public 0.4.0 release in a clean VM. It checked for updates in the app, selected **Restart to update v0.5.0**, verified the new process and version, and checked the CLI while disconnected.

The Mac replacement routine installed 0.5.0 over 0.4.2. The installed application archive matched the build, and the bridge responded after launch. The Node client installed from its public release tarball in a clean project. Its JavaScript API and CLI read the same session, and its offline guide included the new tools. Both desktop apps remain responsible for the connection and approval.

The updater verifies a signed preview manifest. The packages lack trusted OS publisher signatures and Apple notarization. No hosted relay is bundled.

## Pairkite 0.4.2 preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.4.2) · [Desktop checks](https://github.com/shubham909090/Zoop/actions/runs/49898887902) · [Build source](https://github.com/shubham909090/Zoop/commit/6c02364279d2143bbc221d205e1e5670145b1792)

The [published Windows update test](https://github.com/shubham909090/Zoop/actions/runs/49901260505) installed the public 0.4.0 release, selected **Check for updates** and **Restart to update v0.4.2**, and verified a new 0.4.2 process and a working CLI. A separate session test in the same job opened Notepad and read its controls. On Apple silicon, the installed 0.4.1 app updated in place and reopened with an application archive identical to the 0.4.2 build. macOS prompted for Keychain access when loading the saved pairing.

The helper in 0.4.0 and 0.4.1 misread the app name in a launch request as a window filter. Version 0.4.2 routes it to the host. The Windows rehearsal uses MCP to open a new Notepad, reads its controls after the launch call returns, and checks that withdrawing app access blocks another launch. The host can open an explicitly requested system panel in the foreground. Running Pairkite as an administrator is unnecessary.

The Mac native fixture reported one unconfirmed edit when tested against 0.4.1. A fresh run against 0.4.2 verified the field, a single button action and unchanged focus. A Windows rehearsal once exited without diagnostics on a session lookup. The harness now records exit information on that error without printing command arguments. Always recheck the state after an uncertain action.

## Pairkite 0.4.1 preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.4.1) · [Windows and Mac checks](https://github.com/shubham909090/Zoop/actions/runs/49896685082) · [Build source](https://github.com/shubham909090/Zoop/commit/84581381761eeb2eedc0a224595ebd8d9247b7a3)

A small Windows Electron window could take eight seconds to publish its controls on every read. After a successful fallback Pairkite remembers which method worked for that window and process. It reads the controls again every time. A blank document triggers the original activation and retry path. The Mac client cleans up staged ZIPs and passes its profile through restart. A local session lookup now times out after five seconds if a system prompt blocks the app.

### Windows host timing

The [comparison run](https://github.com/shubham909090/Zoop/actions/runs/49897131470) alternated builds on a single disposable Windows machine. These are median times after warm-up, measured inside the host. The three small Electron fixtures specifically exercise the slow accessibility fallback. Network delay, CLI startup and approval time are excluded. Other apps can behave differently.

| Task | Samples per build | 0.3.1 | 0.4.1 |
| --- | ---: | ---: | ---: |
| Read three windows concurrently, per request | 18 | 16,221 ms | 215 ms |
| Same reads while a shell command runs | 9 | 17,262 ms | 228 ms |
| PowerShell arithmetic | 6 | 257 ms | 224 ms |

### Upgrade test

A [disposable Windows test](https://github.com/shubham909090/Zoop/actions/runs/49894478117) selected **Check for updates** in a lower-version test build, selected **Restart to update**, and verified a new 0.4.0 process and working CLI. On Mac, the 0.4.0 archive downloaded inside the app and replaced the test copy. Reading a saved pairing after restart can require local Keychain approval. Keep the installed app in Applications.

## Pairkite 0.4.0 preview

[Downloads and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.4.0) · [Windows and Mac checks](https://github.com/shubham909090/Zoop/actions/runs/49892742092) · [Build source](https://github.com/shubham909090/Zoop/commit/4fabfaa235646175e88ee42e29c45c6cac3aa60b)

Both hosted jobs passed. Windows verified installation, the running application, MCP, uninstall and native controls. The Apple silicon app also passed a local multi-window rehearsal. Agent clients can read separate windows concurrently. Input actions remain ordered. [The guide](docs/guide.md#agent-interface) describes the new launch, shortcut and navigation tools.

Install 0.4.0 manually on both computers. Subsequent [preview updates](docs/preview-updates.md) use a signed manifest and require a restart you initiate. Operating system publisher certificates, Mac notarization and independent external review remain outstanding.

## Pairkite 0.3.1 preview

[Download 0.3.1](https://github.com/shubham909090/Zoop/releases/tag/v0.3.1) · [Windows verification](https://github.com/shubham909090/Zoop/actions/runs/49884079377/job/153727179950) · [Mac verification](https://github.com/shubham909090/Zoop/actions/runs/49882345724/job/153721046161) · [Build source](https://github.com/shubham909090/Zoop/commit/cd8bf56)

The first public Pairkite preview has its own version so all development builds labeled 0.3.0 can discover it. The version change preserves the application code tested at [9f59165](https://github.com/shubham909090/Zoop/actions/runs/49878807039). This includes multi-window reads, action verification and pausing on connection loss. Preview updates open GitHub Releases for manual installation.

The Mac DMG and ZIP contain the same application archive. The installer for Windows x64 comes from the verification run. Both platforms lack trusted publisher signatures. Mac notarization and external security review remain open.

### Testing notes

The hosted Mac job passed. One additional local Mac run reported an unconfirmed field edit in the background test. A fresh run passed with diagnostic logging and the same app. Two [Windows attempts](https://github.com/shubham909090/Zoop/actions/runs/49882345724) passed installation and packet-loss recovery, then reported a session change during the multi-app test. Pairkite discarded the in-flight result. The separate Windows tests passed for uninterrupted native actions and for a fresh window list after network recovery. Only the workflow and test harness changed between the Mac and Windows verification runs. In a longer local test the WebRTC connection returned after the simulated outage, then both peers reported a second disconnect. The cause is still unconfirmed. If the session closes, reconnect using Saved and approve again.

If a control change returns an unknown outcome, inspect the window again before taking another action. A failed verification does not establish whether the action took effect.

## Earlier 0.3.0 development builds

WindowHarbor is now **Pairkite**. This source build adds compact invites, remembered devices, retry, session command approval and a movable, collapsible sharing bar. The public 0.2.1 downloads predate these features. The repository is now [shubham909090/Zoop](https://github.com/shubham909090/Zoop). New MCP registrations use `pairkite`. Existing `windowharbor` entries are preserved.

### Pairkite test builds

[Source 214e7fa](https://github.com/shubham909090/Zoop/commit/214e7fa) was packaged for Windows x64 and Apple silicon Macs. These are unsigned test builds.

- **Windows x64** — The [Windows job](https://github.com/shubham909090/Zoop/actions/runs/49844717039/job/153587444627) passed 189 app tests and 16 packaging checks. Two file-permission tests were skipped. The job installed the app, checked CLI and MCP, uninstalled it and verified cleanup. The test removed the cached installer left behind by the Windows uninstaller. The downloaded workflow archive matched GitHub’s SHA-256 digest.
- **Apple silicon** — Local checks passed 200 app tests, 16 packaging checks, a DMG and ZIP build, the offline guide check and a native test with the packaged engine. A paired test initially stopped because its foreground test window could not get focus. Minimizing the two test workspaces resolved that setup issue. The live bar stayed visible.
- **On both systems** — Two local app instances paired over a loopback relay. The test ran two commands under one grant, switched to individual review, checked refusal and revocation, collapsed and expanded the live bar, restarted both apps and retried a saved connection. The host still had to approve. Through MCP the test filled a background field and clicked once without moving focus to the target, then verified that revoking access blocked the next click. A separate simulated screen lock ended the session.
- **Separate internet networks** — The [direct Mac-to-Windows test](https://github.com/shubham909090/Zoop/actions/runs/49846230432) used a short invite and the default settings. Windows received the Mac’s offer. The secure data channel did not open before timeout, so neither side reached the comparison code and the host granted no access. The cause is unresolved. [Relay configuration](docs/guide.md#networking) is optional and was not used in this test.
- **Internet retry with TURN** — A Mac helper with temporary rstream credentials connected to a disposable Windows host over separate networks. Both the [forced relay test](https://github.com/shubham909090/Zoop/actions/runs/49866951015) and the [automatic selection test](https://github.com/shubham909090/Zoop/actions/runs/49867356224) passed. Chromium on the Mac reported a selected UDP relay candidate in both runs. The Windows host had no custom settings. The two sides compared codes, approved view only, checked native status, withdrew permission, confirmed refusal and disconnected. Neither internet test exercised desktop input or commands.
- **Local route checks** — With Coturn 4.19.2, two temporary Mac profiles completed the session and saved reconnect through forced UDP and TCP relay paths. With relay configuration present and ordinary selection, Chromium chose the direct route. One initial UDP rehearsal stopped at the command review window. Its full rerun passed.
- **Still open** — A permanent hosted relay for default installations, signing, notarization and an independent external security audit.

### Earlier checks on this development branch

[Source 1642584](https://github.com/shubham909090/Zoop/commit/1642584) adds preview update checks, session and consent safeguards, pinned native binaries and a separate [Mac-to-Windows test](qa/session/README.md#cross-machine-read-only-check). The [verification workflow](https://github.com/shubham909090/Zoop/actions/runs/49826497248) builds unsigned test packages. These 0.3.0 builds were used for testing only.

- A local Apple silicon run passed 141 app tests and 16 packaging tests. A paired MCP run used a loopback TURN relay and real Mac Accessibility. It filled a background field and invoked a button once, preserved foreground focus and rejected another click after revocation.
- Local rehearsals ended access through the UI, CLI and MCP on simulated lock or suspend, loss or reload of the sharing banner and reload of the main window. One run stopped early when the command window closed during a Playwright click. The complete rerun passed.
- On the [Windows x64 runner](https://github.com/shubham909090/Zoop/actions/runs/49826497248/job/153522806268), 130 app tests passed and two were skipped. The 16 packaging tests, installer lifecycle, native controls, paired MCP interaction, command approvals and simulated lock passed.
- The local Mac DMG and ZIP built successfully. The package verifier checked the app archive and both native binaries. A separate temporary package started its CLI and MCP bridge and refused three remote debugging switches. Screen Recording was off.
- A separate [cross-network attempt](https://github.com/shubham909090/Zoop/actions/runs/49825540589) on the earlier preview code exchanged offers and answers with a hosted Windows runner. The data channel timed out before approval. The source now avoids retired relay addresses and explains how to retry. A successful cross-network session remains unverified.
- An Electron test using simulated preview versions and the real GitHub feed found 0.2.1 from an older version and no newer version from 0.3.0. The test intercepted the browser action. The signed installation path has only simulated tests.
- See the [internal security review](docs/security-review.md) for scope and follow-up work.

## Published 0.2.1 preview

This is a preview for **Windows x64** and **Apple silicon Macs**. The builds lack trusted publisher signatures. Use disposable accounts with sample data. There is no automatic update service.

The [Windows build and tests](https://github.com/shubham909090/Zoop/actions/runs/49819611354/job/153498093188) and local Apple silicon checks used commit `1887245`. The [preview](https://github.com/shubham909090/Zoop/releases/tag/v0.2.1) includes the Windows installer from GitHub Actions and the Mac disk image and ZIP built and tested locally. We verified the Windows workflow archive against GitHub’s SHA-256 digest. The 13 files in each packaged application’s `dist` folder matched the local build after normalizing line endings. The tag adds only docs and demo files.

## What the checks cover

| Check | Evidence and limits |
| --- | --- |
| TypeScript and tests | 102 tests on macOS and 93 on Windows. Platform-specific cases include Windows PowerShell, Unicode and child-process cleanup. Unit tests use a stand-in for GUI automation. Tests include permission changes, approval expiry, safe display names and local page checks. |
| Background controls on Windows | The [native test](qa/native/README.md) uses the packaged automation binary and a small Electron app with renderer accessibility enabled. It found the controls by name, set a field and pressed a button once while a different window kept focus. It rejected a stale reference. A second test drove the field and button through MCP over the approved WebRTC session and confirmed that another click was refused after permission withdrawal. Other apps may expose different accessibility behavior. |
| Background controls on Mac | The installed engine ran from an Accessibility-authorized test environment with Screen Recording off. It filled a field and pressed a button once without taking focus, then refused a stale reference. Two additional paired runs stopped before the first action because the test’s foreground window did not retain focus. A local run minimizing the two test clients before launching the fixture passed the same focus and revocation checks. |
| Installer on Windows | The [installer test](qa/packaged/WINDOWS-INSTALL.md) installs per user, opens the window, checks the CLI and all seven MCP tool definitions through a real stdin pipe, quits, checks endpoint removal and uninstalls. The harness removes the installer cache left by electron-builder. |
| Mac package | Mounted the DMG read-only, compared its app archive and engine files with the ZIP and checked the native binary checksums. Launched the packaged app with a temporary profile and checked the disconnected CLI, MCP handshake, tool list, session and status. |
| Mac Accessibility | The installed app opened Agent setup and returned home using named controls. In isolated test profiles, simulated off → on → off readings updated the real home screen without refocusing or prompting. The installed 0.2.1 app initially reported off while System Settings showed an enabled entry named WindowHarbor. The same running app then updated to **Accessibility is on** without another restart. If a previous preview is still listed, [select the copy in Applications](docs/guide.md#mac-accessibility). |
| [Paired session](qa/session/README.md) | Two actual Electron windows with isolated profiles use local PeerJS and a loopback TURN server. The test compares digits, accepts read-only access, calls the native status tool over CLI and MCP, then verifies denial before permission and a successful approved shell command. It exercises the actual command review window, decline, Escape, literal multiline content, a stale review decision, revocation of either view or terminal access during a review and ending via the banner. In 0.2.0 a local Mac test also confirmed that declining a connection kept both agent interfaces disconnected. |
| Interrupted session | The test host receives simulated Electron lock events. The helper loses access through the window, CLI and MCP. In 0.2.0 local tests also passed with simulated suspend, simulated loss of the banner renderer and actual reloads of the main window and the sharing bar. This does not demonstrate a physical screen lock or wake. |
| Agent setup | In 0.1.0 the development Mac registered real Codex and Claude Code executables in temporary profiles with a Finder-style search path and a simulated confirmation. It detected repeat registration. The T3 prompt and generic MCP configuration were checked without editing a user's agent configuration. |
| Public signaling | In 0.1.0 two profiles on the same Mac compared verification codes using the default public settings. Rejection kept the helper disconnected. A second run accepted read-only access, queried native status and disconnected from the helper. A malformed private configuration disabled both roles. These checks do not establish reliability between different networks. |
| Dependencies | The production-only npm audit and separate rehearsal audit reported zero findings. The full audit lists 11 moderate findings involving glob and minimatch in the build toolchain. PeerJS is bundled from devDependencies, so a production-only audit cannot certify the shipped app. |

See the [workflow and run history](https://github.com/shubham909090/Zoop/actions/workflows/verify-desktop.yml). For an approved release, manually start **verify-desktop** on the intended commit and confirm both platforms pass for that commit. Ordinary pushes and pull requests do not start builds. Jobs use disposable GitHub-hosted Windows and Mac machines. Packaging never publishes automatically.

## Before production use

- [x] Confirm the installed Mac app reports its own Accessibility grant.
- [ ] Repeat background actions with a helper on a second computer.
- [ ] Pair clean Windows and Mac installations in both directions across separate networks. Test direct and relayed sessions, refusal, expired invites, network loss, revocation during long commands, physical lock and sleep, reconnect and both stop buttons.
- [ ] Verify each coding client from its normal launch environment, including Windows paths with spaces. Check restart, removal, update and pre-existing MCP entries.
- [ ] Try the intended apps with disposable data. Include background work, native dialogs, multiple monitors and scaling. Check that an unsupported action or elevated window fails safely.
- [ ] Independently review consent, networking, dependency advisories, relay availability and release infrastructure.
- [ ] Sign Windows executables and installer. Sign the Mac app with Developer ID, notarize and staple it. Test both on clean machines with the platform's normal protections enabled.

## Verify a download

Download the installer and `SHA256SUMS` from the same release. From the folder containing the download, calculate its SHA-256 digest and compare it with the line for the exact filename. A match confirms the downloaded bytes match the published file. These checksums do not authenticate the publisher.

On Windows in PowerShell, run

```powershell
Get-FileHash .\Pairkite-Setup-0.4.2-x64.exe -Algorithm SHA256
```

On macOS, run

```sh
shasum -a 256 Pairkite-0.4.2-arm64.dmg
```

## Reproduce

Follow [Build and verify](README.md#build-and-verify). Use the target OS to create installers. If cross-building for Windows on Apple silicon, build first and pass `--win --x64 -c.toolsets.nsis=1.2.1 --publish never` to electron-builder. Native Windows builds use the default compiler.
