# Zoop — AnyDesk for agents

Your AI agent runs on your computer and connects peer-to-peer to another Mac or Windows PC. It can click through apps, type and run terminal commands. The owner chooses what to allow and can take back control at any time.

Debug a failed build on a teammate’s laptop, reproduce a bug on a customer’s PC or help a friend fix an app. They don’t need their own AI subscription.

**Review branch · 0.7.0-dev.9.** [Build and verify the native app](rust/README.md) · [Native clients](rust/CLIENTS.md) · [Validation matrix](rust/MATRIX.md) · [Electron main](https://github.com/shubham909090/Zoop). The downloads below are the Electron preview. [Get the Rust test build and clients](https://github.com/shubham909090/Zoop/releases/tag/zoop-lab-v0.7.0-dev.9).

[Download the desktop preview](#downloads) · [Start from a terminal](#for-developers) · [Agent guide](skills/pairkite/SKILL.md) · [How it works](docs/guide.md)

> **Electron 0.6.8** and [Zoop Lab 0.7.0-dev.9](https://github.com/shubham909090/Zoop/releases/tag/zoop-lab-v0.7.0-dev.9) use the same invite and session protocol. Use a fresh invite when switching apps. Saved devices and history stay with their original profile.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/zoop-home.png">
  <img src="docs/zoop-home-light.png" alt="Zoop with an invitation field, saved devices and a Create invite button">
</picture>

## Pair once

1. **On the computer getting help**, choose **Create invite** and send it privately to the helper. It expires in 15 minutes.
2. **On the helper computer**, paste it into **Give help** and choose **Join**, or run `zoop join` with the [Node CLI](#for-developers). Compare the six digits on a trusted call.
3. **The owner approves** the access needed for this session. Choose **Take control** for private steps, **Give back** to continue, or **End** to disconnect.

The desktop apps can remember a pairing for later. The owner still approves each connection. The standalone helper uses a fresh invite each time.

## Give your agent a starting point

Open **Agent setup → Copy for agent** and paste the instructions into your coding agent. Then give it a task like this one.

> The checkout page breaks on this laptop. Compare the browser error with the dev server log. Tell me what failed before changing any files.

Zoop can [read several windows together](docs/guide.md#work-across-apps), target controls by name, and send a short sequence in one trip. Agents can [reserve different windows](cli/README.md#give-each-worker-a-window) and use separate shells. All apps on a desktop share its keyboard and pointer, so Zoop queues actions that change focus or send input.

- **Share screens** lets the helper see all displays. **Watch live** is view-only and saves nothing. Choose **Listen** for sound when the owner has enabled computer audio or the microphone. Photos and short clips are separate actions.
- **Allow recording** lets the helper [record while working](docs/guide.md#record-while-you-work). Take control pauses access and recording. Give back resumes what remains approved.
- **History** keeps summaries and requested media on the helper computer until cleared. You can share one past session with a local agent for 30 minutes.

Zoop tries a direct connection first. On restrictive networks it can use an [encrypted fallback](docs/guide.md#networking). The helper's agent may send results to its AI provider.


## Downloads

**[Zoop Lab 0.7.0-dev.9 · Rust app, native console and SDK](https://github.com/shubham909090/Zoop/releases/tag/zoop-lab-v0.7.0-dev.9)**

**Zoop 0.6.8 Electron preview** · [Windows x64 installer](https://github.com/shubham909090/Zoop/releases/download/v0.6.8/Pairkite-Setup-0.6.8-x64.exe) · [Apple silicon DMG](https://github.com/shubham909090/Zoop/releases/download/v0.6.8/Pairkite-0.6.8-arm64.dmg) · [Release notes and checksums](https://github.com/shubham909090/Zoop/releases/tag/v0.6.8)

Use a current client on both computers for live viewing and audio. To update Electron, end any active session, open **Settings → Check for updates** and choose **Restart to update**. In versions before 0.6.2, look beside the version on the home screen. [How updates work](docs/preview-updates.md). For a fresh install or an older version, quit Pairkite or WindowHarbor first. On Mac, drag Pairkite into Applications. A Mac under test or receiving help needs [Accessibility for window controls](docs/guide.md#mac-accessibility).

This preview lacks trusted publisher signatures and Mac notarization. Use a spare account with test data and keep system protections on.

## For developers

**With the desktop app**, join there and use its built-in CLI. **Without a desktop app on the helper side**, install the [Node CLI](cli/README.md) with Node 22+ on macOS or Windows. The owner still uses a desktop app to approve access.

```sh
npm install --global --ignore-scripts https://github.com/shubham909090/Zoop/releases/download/v0.6.8/pairkite-cli-0.6.8.tgz
zoop help
```

Already using the Rust console client? Install the Node package in an empty project without `--global` and run `npx --no-install zoop` there. The native console controls a running desktop app. The Node CLI can also join independently. [Build from source](docs/review.md#try-a-disposable-session).

### Help another computer

Run `zoop join` in one terminal. Paste the invite at the hidden prompt and leave that terminal open. In a second terminal, try the following after approval.

```sh
zoop peer session
zoop peer windows --group
zoop peer snapshot --app Chrome --interactive
```

Run `zoop watch` for a private, local browser viewer if the host supports Watch live and has shared screens. Close it to stop viewing. Ctrl+C in the **join** terminal ends the session.

### Test this computer

Run `zoop here start`, choose `view` or `control`, then run `zoop here windows --group` in another terminal. Ctrl+C ends access. With the desktop app, use `zoop local start` for the full set of local controls.

### Connect an agent

Install the optional guide with `zoop skill install codex` or `zoop skill install claude`. For MCP, choose **one** target per registration. For example, `codex mcp add zoop-peer -- zoop peer mcp` points at the session started with `zoop join`.

[All CLI modes, MCP and Node examples](cli/README.md) · [Fast workflows](docs/fast-workflows.md) · [Permissions](SECURITY.md)


## Before you share

- **Viewing** covers accessible content across apps, including background windows. Close private apps first. Results can reach the helper’s AI provider.
- **Using apps** can send messages, delete data or control a terminal app without another prompt. Grant it only to someone you trust.
- **Running commands** gives the agent your account’s shell permissions. In session mode a request runs immediately. Ending a session cannot undo a change.

[If your network changes](docs/guide.md#if-wi-fi-drops-or-you-switch-networks), the agent pauses until the connection recovers. A new connection needs your approval.

Both people see changes to the same window. Background actions depend on app support. For independent work, use a separate test profile and database.

[Examples and troubleshooting](docs/guide.md) · [Agent tools](docs/guide.md#agent-interface) · [Networking](docs/guide.md#networking) · [Report a security issue](SECURITY.md)

## Review the source

The default branch contains the Electron app. Some installer filenames and local paths retain the Pairkite name for compatibility. The [Rust/Tauri candidate](https://github.com/shubham909090/Zoop/tree/zoop/rust-release-candidate/rust) is under review. Both branches include the same [standalone Node helper](src/standalone) and [agent interface](src/agent). The native Rust console client still connects through a running desktop.

For the native implementation, start with [Rust session and IPC code](rust/src) and the [WebView adapter](rust/webview.ts). Compare with the [Electron host session](src/main/hostSession.ts). For pairing, read the [invite proof](src/main/auth.ts) and [connection protocol](src/shared/protocol.ts). The [standalone rehearsal](qa/session/standalone.mjs) uses a synthetic host. See the [review checklist](docs/review.md).

## Build and verify

Use the [native build instructions](rust/README.md) for Rust. The steps below exercise the Electron reference implementation.

Use Node.js 22 or later and npm. Run on the target OS for native verification.

```sh
npm ci
npm start
```

After closing the desktop app, run the checks separately. The last command opens two temporary native windows and needs Accessibility on macOS.

```sh
npm run typecheck
npm test
node --test qa/packaged/native-resources.test.cjs
npm run build -- --production
npm ci --prefix qa/session
node qa/session/rehearsal.mjs
npx --no-install tsx qa/native/smoke.mts
```

Use `npm run dist:mac` or `npm run dist:win` for packages under `release/`, then run `node qa/packaged/verify-packaged.mjs` on the target OS. The build scripts disable publishing. See the [two-instance rehearsal](qa/session/README.md) and [native test](qa/native/README.md) for prerequisites and simulation boundaries.

The Electron [main process](src/main/main.ts) owns the local agent channel, lifecycle and [permission gate](src/main/hostSession.ts). The [renderer](src/renderer/renderer.ts) handles the two roles and WebRTC. [MCP and CLI](src/agent) share the [engine](src/engine.ts), which calls the bundled native automation tools or an approved shell.

See [release verification](RELEASE.md) and [how preview updates work](docs/guide.md#updates).

## Contribute

Start with a reproducible test case in a disposable app. Include the OS, CPU architecture, app version, the expected result and the first failing step. For UI actions, include whether the target was in the background and whether focus moved. Remove invites, desktop contents, command output and user paths before posting. See [security reporting](SECURITY.md) for sensitive issues.

## License

Zoop is available under the [MIT License](LICENSE). It bundles [Vercel Labs agent-desktop](https://github.com/vercel-labs/agent-desktop) 1.4.1 (Apache-2.0), [PeerJS](https://github.com/peers/peerjs) and [Electron](https://www.electronjs.org/). See [third-party notices](THIRD_PARTY_NOTICES.md).
