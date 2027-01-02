# Zoop clients for 0.12.0

Use disposable profiles for these unsigned Lab builds. Keep the original Electron configuration. Give Lab its own profile. The native console client and SDK use the local desktop’s authenticated endpoint. Installing a client grants no access.

## CLI without a desktop install

Use the [standalone Node CLI](../docs/cli.md) from this source tree. Run `zoop join` and keep that terminal open, then use `zoop peer session` and `zoop peer mcp`. The owner uses the app to allow the session. For your own apps use `zoop here start`. Use an absolute executable path if the native console and the Node CLI are both installed. Native console binaries do not include Node or start their own peer connections.

## Install and select a desktop

Verify the archive against clients.sha256. Unzip the matching native CLI into an empty, user-owned directory. Call its absolute path or add that directory to the current shell's PATH. The native commands are zoop, pairkite and windowharbor (the npm package installs only zoop). Use the console executable on Windows. The desktop also includes a console client at `Zoop.app/Contents/MacOS/zoop-cli` or `%LOCALAPPDATA%\Programs\Zoop\cli\zoop.exe`. The bundled native client opens its sibling desktop with `open`. A standalone client checks standard installation paths and refuses ambiguous installations. Open explicit profiles manually.

```sh
zoop --version
zoop --help
zoop guide
zoop --user-data-dir="/absolute/disposable/profile" doctor
zoop --user-data-dir="/absolute/disposable/profile" session
```

Give the desktop the same first argument when launching a test profile. All new clients accept an absolute PAIRKITE_PROFILE environment variable. The first native profile flag takes precedence. Otherwise discovery requires a single endpoint among Zoop, Zoop Lab, Pairkite and WindowHarbor under Application Support or roaming AppData. With multiple profiles, explicitly select one. Never share a live Electron data directory with Rust. A stopped or stale endpoint needs a desktop restart. Inspect state after any uncertain delivery. Inputs are never retried by discovery.

The released Node client needs Node 22 or newer. To install just the Node desktop bridge and SDK offline, use an empty project and run `npm install --offline --omit=optional --ignore-scripts --no-audit --no-fund /absolute/path/zoophq-cli-0.12.0.tgz`, or `npm i @zoophq/cli` online. Run zoop under node_modules/.bin. Use `await require('@zoophq/cli').run('session')` in an async function. Native clients require no Node runtime. To use the Rust SDK, extract zoop-client-rust.tar.gz, add a path dependency on zoop-client and call `zoop_client::call(&zoop_client::discover()?, serde_json::json!({"kind":"session"})).await?` from a Tokio runtime with I/O and time enabled. Building the SDK offline needs the locked crates cached or vendored.

## Agent use

For this computer, any MCP app and any model: run the client with `["mcp","local"]` (add `"--vision"` for a model that can see pictures). It offers twelve plain tools and names controls instead of numbering them. See the [small-model test](../docs/small-models.md). For another computer, or for agents such as Claude Code and Codex, use `["mcp"]` as below.

Configure a stdio server with the absolute native console path and arguments `["--user-data-dir=/absolute/profile","mcp"]`. The Node equivalent uses `["mcp"]` and PAIRKITE_PROFILE. The desktop entry point accepts `--mcp` and `--cli`. Existing Electron command paths keep running Electron until the owner explicitly switches the registration. Check for zoop, pairkite and windowharbor before adding another entry. Back up the configuration, change only the intended server, restart the client and verify session and guide. Restore the previous entry to roll back. Optional `zoop skill install agents`, `codex` or `claude` writes the guide to that user's skill directory. Review the destination first.

Normal data commands return JSON on stdout. Help, version and guide return text. Failure exits 1 with diagnostics on stderr. Doctor also emits a status object. MCP uses line-delimited JSON-RPC and indicates tool failures in the result. Remote work needs an approved connection. Local work starts with `zoop local start` and explicit desktop approval. End with `zoop local stop`. Prefer one bounded batch for focus, shortcuts and verification. Re-inspect after handback or a changed ref. Leave private entry and OS decisions to the owner.

For Electron 0.6.8 and Lab dev.3, run the [client comparison](../qa/session/README.md#compare-packaged-clients) against both packaged desktop clients and both Node tarballs. It compares 58 CLI requests and 21 MCP tool definitions in the updated source builds. Use the desktop viewer for a desktop session and `zoop watch` for a Node `zoop join` session. History and saved devices are separate.

The older compatibility checks cover the 0.6.3 request vocabulary. Features depend on the connected host. Use batchVerify and screen capabilities from the live session. Older peers may return WebM. Check the returned path and format. The 0.6.2 tests cover proofs, framing, recovery and host cancellation. No complete live cross-platform session has been certified.

To remove a standalone client, remove its dedicated directory and the PATH entry. Remove only registrations or skills added for that client. Removing the client preserves desktop data.

## Mac host and private input

With the updated app and client, use `zoop window quit w-123 'Exact App'` only when asked to quit the whole Mac app. Use the current ID and exact listed name. The equivalent MCP call is `remote_window({"action":"quit","windowId":"w-123","expectedApp":"Exact App"})`. A pending request may show a save prompt. Only `confirmed:true` proves exit. Never force, replay or substitute a different window. Quit is unavailable in a batch, on Windows, or with the 0.6.3 host. Refresh refs after focus, keyboard input or restoring a window.

For a Mac project use Choose folder at approval, or Take control before changing the selection. New command processes and shells receive the optional ZOOP_PROJECT path. Check it with `test -n "$ZOOP_PROJECT" && cd "$ZOOP_PROJECT" && pwd`. A folder hint does not limit command access or grant OS permission. Avoid broad folder searches and System Events. If an interactive shell expires after five idle minutes, inspect prior work before starting another.

Use the desktop viewer for GUI sessions or `zoop watch` for a standalone Node session. Both peers must support v1 and the owner must share screens. Close the viewer to stop pulls. Recording needs separate permission and a separate stop. Take control before entering any private information and handle OS prompts locally. Never request a photo of a password or a verification code.
