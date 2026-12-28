# Zoop: computer use for any AI model

[![The word zoop as a marble run, with a green ball rolling through it. Give your AI hands.](docs/zoop-hero.jpg)](https://getzoop.vercel.app/)

**Your model can already think. Zoop gives it hands.** It opens, reads, clicks and types in the real apps on your Mac or Windows PC. The model needs no vision and no computer-use training: if it can call a tool, it can use Zoop, from a small open model in LM Studio to Claude Code and Codex.

> **An 8B open model on a laptop: 18 of 18 jobs on our simulated desktop.** Six of those were new jobs we had not tuned for, and it got them on the first try. With tools made for big agents, the same model managed 1 of the first 6. [See the test and run it yourself](docs/small-models.md).

Instead of a screenshot, the model gets a short list, and answers with a name:

```
Window w-13: New customer (Sign-up)
text box "Full name" (empty)
text box "Email" (empty)
button "Cancel"
button "Submit"
```

`click "Submit"` → Zoop finds that button, clicks it and shows the window again. No coordinates, no guessing.

It's also **AnyDesk for AI agents**: with their permission, your agent can help on a friend's or customer's computer. They don't need an AI subscription.

[Download](#downloads) · [Website](https://getzoop.vercel.app/) · [Small-model test](docs/small-models.md) · [How it works](docs/guide.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/zoop-home.png">
  <img src="docs/zoop-home-light.png" alt="Zoop with an invitation field, saved devices and a Create invite button">
</picture>

## What to use it for

**Your own computer, with a model that never leaves it**
- *"Read me what the school wrote in Mail and add the date to Calendar."*
- *"Copy this month's totals from our old accounting app into Numbers."* Works with apps that have no API and no plugin.
- *"Turn on dark mode and mute notifications from Chat."*

**Building and testing software**
- *"Click through the sign-up form in Chrome and tell me what breaks."*
- *"Open my app, try every menu, and write down anything that looks wrong."*
- *"This bug only happens on Windows. Reproduce it on that PC and read me the log."*

**Helping someone else, while they watch**
- *"Dad's printer stopped working. Have a look."* He presses Allow, sees everything, and can take over at any time.
- *"Set up this laptop for our new colleague."*
- *"Find out why the export fails on the customer's computer."*

## Start in a minute

1. **Install Zoop** for [Mac (Apple silicon)](https://github.com/shubham909090/Zoop/releases/latest/download/Zoop-arm64.dmg) or [Windows x64](https://github.com/shubham909090/Zoop/releases/latest/download/Zoop-Setup-x64.exe).
2. **Connect your AI app:**
   - **One click on a Mac:** [LM Studio](https://lmstudio.ai/install-mcp?name=zoop&config=eyJjb21tYW5kIjoiL0FwcGxpY2F0aW9ucy9ab29wLmFwcC9Db250ZW50cy9NYWNPUy96b29wLWNsaSIsImFyZ3MiOlsibWNwIiwibG9jYWwiXX0%3D) · [Cursor](https://cursor.com/en/install-mcp?name=Zoop&config=eyJjb21tYW5kIjoiL0FwcGxpY2F0aW9ucy9ab29wLmFwcC9Db250ZW50cy9NYWNPUy96b29wLWNsaSIsImFyZ3MiOlsibWNwIiwibG9jYWwiXX0%3D) · [VS Code](https://insiders.vscode.dev/redirect/mcp/install?name=zoop&config=%7B%22command%22%3A%22%2FApplications%2FZoop.app%2FContents%2FMacOS%2Fzoop-cli%22%2C%22args%22%3A%5B%22mcp%22%2C%22local%22%5D%7D) · [Goose](https://block.github.io/goose/extension?cmd=%2FApplications%2FZoop.app%2FContents%2FMacOS%2Fzoop-cli&arg=mcp&arg=local&id=zoop&name=Zoop&description=Use%20the%20apps%20on%20this%20computer)
   - **Windows, or any other MCP app** (Cline, Jan, Claude Desktop...): open **Agent setup** in Zoop, choose "LM Studio, Cline, Goose and other AI apps" and copy the settings. They look like this:
     `{ "mcpServers": { "zoop": { "command": "/Applications/Zoop.app/Contents/MacOS/zoop-cli", "args": ["mcp", "local"] } } }`
   - **Claude Code:** `/plugin install zoop --marketplace shubham909090/Zoop`
   - **Codex:** install the command line below, then run `zoop skill install codex`
3. **Ask for something:** *"Open Notes and write down my shopping list."* The first time, choose **Always allow** once. That's it.

## Made for small and open models

| | |
| --- | --- |
| **Fits a short context** | Ten plain tools, about 900 tokens in total. Long windows come in pages. |
| **Controls go by name** | Nothing to count and no pixels. Several buttons called "Delete" say which row they belong to, and Zoop never guesses between them. |
| **Every step shows the result** | The window comes back after each action, and Zoop says when nothing changed. |
| **Mistakes explain themselves** | *There is nothing named New here. Did you mean "New Note"?* |
| **Light** | The app idles at 20 to 35 MB of memory. The connection to your AI app uses about 10 MB. |

Has your model got vision? Add `--vision` and it can also take a screenshot and click a point in it. Zoop leaves passwords, codes and payments to you.

## What agents can do

- **Use any app** on this computer: read windows, click, type, scroll, use menus and web pages. It works in the background where the app allows it.
- **Help another computer** peer-to-peer, with an invite and a six-digit check. The owner picks what to allow (see screens, use apps, run commands, share files), sees a banner the whole time and can take control or end it at any moment.
- **Copy files** between the two computers with one up-front permission, checked end to end.
- **Watch live**, take photos and short clips, record a session.
- **Work in parallel**: several agents each claim their own window.

## Pair once

1. **On the computer getting help**, choose **Create invite** and send it privately to the helper. It expires in 15 minutes.
2. **On the helper computer**, paste it into **Give help** and choose **Join**, or run `zoop join` with the [Node CLI](#for-developers). Compare the six digits on a trusted call.
3. **The owner approves** the access needed for this session. Choose **Take control** for private steps, **Give back** to continue, or **End** to disconnect.

The desktop apps can remember a pairing for later. The owner still approves each connection. The standalone helper uses a fresh invite each time.

## Give your agent a starting point

Open **Agent setup → Copy for agent** and paste the instructions into your coding agent. Then give it a task like this one.

> The checkout page breaks on this laptop. Compare the browser error with the dev server log. Tell me what failed before changing any files.

Zoop can [read several windows together](docs/guide.md#work-across-apps), target controls by name, and send a short sequence in one trip. Agents can [reserve different windows](docs/cli.md#give-each-worker-a-window) and use separate shells. All apps on a desktop share its keyboard and pointer, so Zoop queues actions that change focus or send input.

- **Share screens** lets the helper see all displays. **Watch live** is view-only and saves nothing. Choose **Listen** for sound when the owner has enabled computer audio or the microphone. Photos and short clips are separate actions.
- **Allow recording** lets the helper [record while working](docs/guide.md#record-while-you-work). Take control pauses access and recording. Give back resumes what remains approved.
- **History** keeps summaries and requested media on the helper computer until cleared. You can share one past session with a local agent for 30 minutes.

Zoop tries a direct connection first. On restrictive networks it can use an [encrypted fallback](docs/guide.md#networking). The helper's agent may send results to its AI provider.


## Downloads

[Mac (Apple silicon) DMG](https://github.com/shubham909090/Zoop/releases/latest/download/Zoop-arm64.dmg) · [Windows x64 installer](https://github.com/shubham909090/Zoop/releases/latest/download/Zoop-Setup-x64.exe) · [Release notes and checksums](https://github.com/shubham909090/Zoop/releases/latest)

Zoop is a small native app (Rust and Tauri) and updates itself. Coming from Zoop Lab? Quit it, delete it, and install Zoop. Permissions, saved devices and history carry over. The older Electron app stays available as [Zoop 0.6.8](https://github.com/shubham909090/Zoop/releases/tag/v0.6.8); the two connect to each other.

**First open.** The builds are not yet notarized by Apple or signed for Windows, so the system warns once:
- **Mac:** open the DMG, drag Zoop to Applications and open it. If macOS says it could not verify Zoop, go to **System Settings → Privacy & Security** and choose **Open Anyway**.
- **Windows:** if SmartScreen appears, choose **More info → Run anyway**.

## For developers

The [Node CLI](docs/cli.md) works with the desktop app, and on its own for joining another computer (`zoop join`) or testing this one (`zoop here`). The owner always approves access in a desktop app.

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

[All CLI modes, MCP and Node examples](docs/cli.md) · [Fast workflows](docs/fast-workflows.md) · [Permissions](SECURITY.md)


## Before you share

- **Viewing** covers accessible content across apps, including background windows. Close private apps first. Results can reach the helper’s AI provider.
- **Using apps** can send messages, delete data or control a terminal app without another prompt. Grant it only to someone you trust.
- **Running commands** gives the agent your account’s shell permissions. In session mode a request runs immediately. Ending a session cannot undo a change.

[If your network changes](docs/guide.md#if-wi-fi-drops-or-you-switch-networks), the agent pauses until the connection recovers. A new connection needs your approval.

Both people see changes to the same window. Background actions depend on app support. For independent work, use a separate test profile and database.

[Examples and troubleshooting](docs/guide.md) · [Agent tools](docs/guide.md#agent-interface) · [Networking](docs/guide.md#networking) · [Report a security issue](SECURITY.md)

## Review the source

Zoop is built from the [Rust/Tauri branch](https://github.com/shubham909090/Zoop/tree/zoop/rust-release-candidate/rust). The default branch still holds the Electron app (0.6.x). Some local paths keep the Pairkite name for compatibility. Both branches include the same [standalone Node helper](src/standalone) and [agent interface](src/agent). The native Rust console client still connects through a running desktop.

For the native implementation, start with [Rust session and IPC code](https://github.com/shubham909090/Zoop/tree/zoop/rust-release-candidate/rust/src) and the [WebView adapter](https://github.com/shubham909090/Zoop/blob/zoop/rust-release-candidate/rust/webview.ts). Compare with the [Electron host session](src/main/hostSession.ts). For pairing, read the [invite proof](src/main/auth.ts) and [connection protocol](src/shared/protocol.ts). The [standalone rehearsal](qa/session/standalone.mjs) uses a synthetic host. See the [review checklist](docs/review.md).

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

Use `npm run dist:mac` or `npm run dist:win` for packages under `release/`, then run `node qa/packaged/verify-packaged.mjs` on the target OS. The build scripts disable publishing. See the [two-instance rehearsal](qa/session/README.md) and [native test](qa/native/README.md) for prerequisites and simulation boundaries.

The Electron [main process](src/main/main.ts) owns the local agent channel, lifecycle and [permission gate](src/main/hostSession.ts). The [renderer](src/renderer/renderer.ts) handles the two roles and WebRTC. [MCP and CLI](src/agent) share the [engine](src/engine.ts), which calls the bundled native automation tools or an approved shell.

See [release verification](RELEASE.md) and [how preview updates work](docs/guide.md#updates).

## Contribute

Start with a reproducible test case in a disposable app. Include the OS, CPU architecture, app version, the expected result and the first failing step. For UI actions, include whether the target was in the background and whether focus moved. Remove invites, desktop contents, command output and user paths before posting. See [security reporting](SECURITY.md) for sensitive issues and [privacy](PRIVACY.md) for what Zoop keeps (no accounts, no tracking).

## License

Zoop is available under the [MIT License](LICENSE). It bundles [Vercel Labs agent-desktop](https://github.com/vercel-labs/agent-desktop) 1.4.1 (Apache-2.0), [PeerJS](https://github.com/peers/peerjs) and [Electron](https://www.electronjs.org/). See [third-party notices](THIRD_PARTY_NOTICES.md).
