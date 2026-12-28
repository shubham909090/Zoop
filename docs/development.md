# Working on Zoop

## Review the source

Zoop is built from the [Rust/Tauri branch](https://github.com/shubham909090/Zoop/tree/zoop/rust-release-candidate/rust). The default branch still holds the Electron app (0.6.x). Some local paths keep the Pairkite name for compatibility. Both branches include the same [standalone Node helper](../src/standalone) and [agent interface](../src/agent). The native Rust console client still connects through a running desktop.

For the native implementation, start with [Rust session and IPC code](https://github.com/shubham909090/Zoop/tree/zoop/rust-release-candidate/rust/src) and the [WebView adapter](https://github.com/shubham909090/Zoop/blob/zoop/rust-release-candidate/rust/webview.ts). Compare with the [Electron host session](../src/main/hostSession.ts). For pairing, read the [invite proof](../src/main/auth.ts) and [connection protocol](../src/shared/protocol.ts). The [standalone rehearsal](../qa/session/standalone.mjs) uses a synthetic host. See the [review checklist](review.md).

## Build and verify

Use the [native build instructions](https://github.com/shubham909090/Zoop/blob/zoop/rust-release-candidate/rust/README.md) for Rust. The steps below exercise the Electron reference implementation.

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

Use `npm run dist:mac` or `npm run dist:win` for packages under `release/`, then run `node qa/packaged/verify-packaged.mjs` on the target OS. The build scripts disable publishing. See the [two-instance rehearsal](../qa/session/README.md) and [native test](../qa/native/README.md) for prerequisites and simulation boundaries.

The Electron [main process](../src/main/main.ts) owns the local agent channel, lifecycle and [permission gate](../src/main/hostSession.ts). The [renderer](../src/renderer/renderer.ts) handles the two roles and WebRTC. [MCP and CLI](../src/agent) share the [engine](../src/engine.ts), which calls the bundled native automation tools or an approved shell.

See [release verification](../RELEASE.md) and [how preview updates work](guide.md#updates).

## Helpers without the desktop app

The [Node CLI](cli.md) works with the desktop app, and on its own for joining another computer (`zoop join`) or testing this one (`zoop here`). The owner always approves access in a desktop app.

```sh
npm i -g https://github.com/shubham909090/Zoop/releases/latest/download/zoop-cli.tgz   # Node 22+
zoop help
```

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

[All CLI modes, MCP and Node examples](cli.md) · [Fast workflows](fast-workflows.md) · [Permissions](../SECURITY.md)


## Contribute

Start with a reproducible test case in a disposable app. Include the OS, CPU architecture, app version, the expected result and the first failing step. For UI actions, include whether the target was in the background and whether focus moved. Remove invites, desktop contents, command output and user paths before posting. See [security reporting](../SECURITY.md) for sensitive issues and [privacy](../PRIVACY.md) for what Zoop keeps (no accounts, no tracking).
