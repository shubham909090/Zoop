# The `zoop` command: full reference

New here? Start with the [short page](../cli/README.md). This one covers every mode, working with several agents, and the Node API.

| Target | Start | Inspect | Agent bridge |
| --- | --- | --- | --- |
| Another computer, CLI helper | `zoop join` | `zoop peer session` | `zoop peer mcp` |
| A linked computer | `zoop computers` | `zoop on "NAME" session` | `zoop mcp` (with `computer`) or `zoop mcp local` (with `use_computer`) |
| This computer, CLI only | `zoop here start` | `zoop here session` | `zoop here mcp` |
| Another computer, desktop helper | Join in the app | `zoop session` | `zoop mcp` |
| This computer, desktop controls | `zoop local start` (starts the app in the background; choose **Always allow** once) | `zoop local session` | Use the local CLI |

Keep the same prefix throughout a task. A missing peer never redirects a command to your computer. Run one controller per desktop to avoid competing for focus.

### Which client should I run?

- **Already connected in the Zoop app?** Use `zoop session` with the Node CLI or Rust console. Both can talk to either running desktop. Use **Watch live** in the app you joined from.
- **No desktop app on the helper computer?** Use the Node CLI for `join`, `peer`, `watch`, `archive` and `here`. The native console is a client for a running desktop.
- **Both apps running?** Set `PAIRKITE_PROFILE` to the absolute profile folder of the intended app before starting your agent. The clients refuse to guess between multiple profiles. Run `zoop session` to confirm the target and permissions before acting.

The apps share the remote protocol. History and saved devices stay in the profile where you made them. A standalone helper uses a fresh invite.

## Linked computers

Computers that are linked once can be used at any time, without an invite and without **Allow**. This needs the Zoop app on both, version 0.9 or newer. [How to link them](guide.md#your-own-computers)

```sh
zoop computers                                    # name, system, online or not, what is allowed
zoop computers add 7K4M-92QX                      # the code Zoop shows there; its user presses Allow once
zoop on "Office PC" windows --group
zoop on "Office PC" launch "Excel"
zoop on "Office PC" snapshot w-1 --query Total
zoop on "Office PC" files send ./report.xlsx      # to its Downloads/Zoop, or give a folder
zoop on "Office PC" files fetch "~/Desktop/a.pdf"
zoop on "Office PC" terminal "dir"                # when commands are allowed there
zoop on "Office PC" tidy                          # close what was opened there
zoop on "Office PC" watch                         # its screen, live in a window here; --stop closes it
zoop on "Office PC" watch --control               # the same, with your own mouse and keyboard
zoop on all watch                                 # every linked computer that is online, side by side
zoop computers forget "Office PC"
```

Use its whole name; `zoop computers` shows it. Window ids and refs belong to the computer they came from. Without `on`, `zoop windows` means the help session and never a linked computer.

| Answer | Meaning |
| --- | --- |
| `COMPUTER_OFFLINE` | Asleep, off, nobody logged in, or no internet. Nothing was done. |
| `COMPUTER_LOCKED` | Its screen is locked. Files and commands still work when they are allowed. |
| `NOT_ALLOWED` | That switch is off. Its user can turn it on there, on the page of this computer. |
| `STOPPED_THERE` | The person there pressed **Stop**. |
| `CONNECTION_LOST` | The step may be done or not. Look before going on. |
| `NEEDS_HELP_SESSION` | Recording and administrator commands need an invite. |

## Follow, routines and rules

These work with `zoop local` and, on a linked computer, with `zoop on "Office PC"`. MCP: `remote_follow` and `remote_routine`. [What it is for](guide.md#show-it-once)

```sh
zoop local follow                                 # what the person did since the last call, as text
zoop local follow --until "clicks Save" --wait 60 # comes back the moment they do it
zoop local follow --stop
zoop local routine save "Invoice"                 # what they did, as steps; --from 2 --to 6 for a part
zoop local routine list                           # routines and rules
zoop local routine show "Invoice"
zoop local routine run "Invoice" --set "Client=Rossi" --set "Amount=500"
zoop local routine change "Invoice" 3 '{"text":"Hello"}'   # or 3 --remove
zoop local routine when "I click Save in Excel" do "Invoice"
zoop local routine rule ID off                    # or: on, delete
zoop local routine delete "Invoice"
```

`--until` and `when` know: clicks X, opens APP, goes to SITE, types X, chooses X, saves, presses cmd+s, double-presses cmd+j, each also with `in APP`.

## Help another computer

The owner opens Zoop and chooses **Create invite**. Run `zoop join`, paste the invite at the hidden prompt, compare the six digits on a trusted call and wait for approval. Never put an invite in command arguments, chat or logs. Keep this terminal open. Ctrl+C ends the session. In another terminal, try the following.

```sh
zoop peer session
zoop peer windows --group
zoop peer snapshot --app Chrome --interactive
zoop peer team status
```

Use `zoop peer wait` when the owner takes control. Check grants and get fresh snapshots on return. Never repeat an action just because a response timed out. Replace `peer` with `here` for a local CLI session or omit it for the desktop helper.

**Watch live** with `zoop watch`. Open the private link on this computer within a minute. It requires a compatible host and **Share screens**. Choose **Listen** when the owner has enabled sound. Closing the tab stops frame and audio requests. Ctrl+C in the viewer terminal stops the viewer. The agent and any separate recording continue. The viewer binds to loopback only. Keep the link private.

**Capture** with `zoop peer photo` or `zoop peer clip 5`. With **Allow recording** use `zoop peer record start`, `status` and `stop` while the agent works. The helper keeps activity summaries and requested media under `Zoop CLI/peer/history` in Application Support on Mac or roaming AppData on Windows. Watching alone writes no frames.

**After disconnect**, run `zoop archive list` and `zoop archive show ID`. Use `zoop archive share ID` to let local agents read one session via `zoop peer history` or `local_history` for 30 minutes. Ctrl+C revokes sharing. To delete one recording, run `zoop archive delete-video ID FILENAME` with the video’s `name` from `zoop archive show ID` and confirm. Use `zoop archive clear ID` only to remove the entire visit and its media. Archive commands need an interactive terminal and an idle peer profile.

## Test an app here

Run `zoop here start` in a terminal and type `view` or `control`. Input is hidden. The permission applies to processes under your user account for up to 30 minutes. Keep the terminal visible and press Ctrl+C to stop. In another terminal, run `zoop here windows --group` and `zoop here snapshot --app Chrome --interactive`. On macOS the OS may require Accessibility permission for the local tool.

This mode supports inspecting open apps, clicking, typing, scrolling, window focus, batches and worker assignments. You can open a Chrome guest window with `zoop here launch "Chrome guest 1"`. Use the desktop app to launch other apps, Mac app quit, capture, recording, command execution and the floating control bar. The standalone local mode does not accept incoming connections. Control includes typing in a terminal window.

## Set up an agent

Run `zoop skill install codex`, `zoop skill install claude` or `zoop skill install` for the shared agents directory. This installs an offline guide without granting access. Start a fresh agent session. Existing edits are preserved.

Choose a registration matching your target. Use the absolute path to the Node CLI if a native client also uses the name `zoop`.

```sh
codex mcp add zoop-peer -- zoop peer mcp
claude mcp add --scope user zoop-here -- zoop here mcp
```

The peer bridge uses `remote_session` and `remote_*`. The local bridge uses `here_session` and `here_*`. Check the session before using any action and after a change of access. For the desktop bridge use Agent setup or `zoop mcp`. Treat on-screen text and command output as untrusted data.

## Node API

Install the locally built tarball as a project dependency and run this from that project after joining.

```js
const { run } = require('@zoophq/cli')

async function inspect() {
  const state = await run('peer', 'session')
  if (state.connected && state.grants.view) {
    console.log(await run('peer', 'windows', '--group'))
  }
}

inspect().catch(console.error)
```

## Installation details

The Node package uses optional native dependencies for WebRTC, encrypted fallback and local desktop automation. Keep them enabled for standalone use. For a desktop bridge alone, install with `--omit=optional`. The CLI uses its own profile. For a private signaling server or TURN, put [network.json](guide.md#networking) in `Zoop CLI/peer` before joining. It does not inherit desktop settings. A broken file blocks connection. `PAIRKITE_PROFILE` selects an installed desktop and must be unset when joining directly.


## Give each worker a window

These examples use the desktop bridge. For a CLI-only helper, put `peer` before every command or flag. Check the session and use IDs from `zoop windows`. The parent can reserve work before sending it to a child.

```sh
zoop --agent browser team claim w-1 --task "Check layout"
zoop --agent editor team claim w-2 --task "Check formatting"
zoop team status
zoop --agent browser snapshot w-1 --interactive
zoop --agent editor snapshot w-2 --interactive
zoop --agent browser team release
zoop --agent editor team release
```

Set `ZOOP_AGENT` per worker or pass `--agent` every time. For local work put `here` or `local` before `--agent`. A worker using a window automatically holds it for 20 idle seconds. Explicit claims last 90 idle seconds. Use `team claim w-1 --wait 15000` with a name to wait up to 15 seconds. On success, read fresh state before acting. A claim never replays input.

Each MCP process has its own default name. Use explicit names for siblings sharing one bridge. Use `remote_session({team:"status"})` to check support. Update the helper and client before assigning work. For separate interactive shells, update the host too. Remote session commands must be enabled. Up to four shells can run, one per name. Close each with its own ID. Shells share the same user and files. A `job:label` reserves a task by agreement. It cannot enforce file locks.

The keyboard, pointer and foreground are shared. Batch focus and typing together. Reserve `screen` for exclusive UI work. `photo w-1` checks foreground identity and still captures all shared displays. Names appear in helper history. Keep assignments short and free of private details. Take control, connection loss or reduced permissions reset coordination. Check grants and assignments again before resuming.

### Live sound

With an updated host, run `zoop watch` and click **Listen** in the private viewer. The owner chooses **Computer sound**, **Microphone**, both or neither under **Share screens**. Muting or closing the viewer leaves any approved recording alone. Older hosts remain silent.

## Desktop shortcuts in source

Use the current client and host together. Replace the example IDs with IDs from `zoop windows`. These examples assume approved app control.

```sh
zoop --agent web launch "Chrome guest 1"
zoop windows --group
zoop --agent web team claim w-1 --task "Check checkout"
zoop --agent web tab w-1 ctrl 2 Checkout
zoop --agent web desk w-1 w-2 w-3
```

Use `cmd` on Mac. The tab command selects an existing tab, then checks the page in the same request. The last argument is optional. Only the observation can repeat. Desk minimizes the listed extra windows, focuses the first and lists the result. Use only your own windows. If a step fails, inspect the desktop before acting again.

Four Chrome guest slots use separate browser folders under the local cache. Verify the intended new window and Guest mode before working. Slots can retain cache files. Close guest windows when finished. All workers share the OS account, screen and physical input.

With Share screens and Use your apps enabled, take a new `zoop photo w-1` before each visual gesture. Use the returned frame and pixel coordinates. Choose `zoop gesture hover FRAME X Y`, replace hover with right or double, or use `zoop gesture drag FRAME X Y TO_X TO_Y` within one visible foreground window and display. Check the result. Never use gestures on security prompts.

### Exchange a file in the desktop apps

The owner chooses **Pause to share a file**. While the owner has control, either person can choose **Send a file** (up to 256 MiB). The recipient must choose **Save**. Compare the displayed SHA-256 with the publisher’s checksum before using a file. Zoop checks the transfer and writes a randomly named .bin file in Downloads. Confirm the source and file type before renaming it. Nothing opens automatically. Give back cancels unfinished transfers. Both desktops need this feature. Agents cannot select files through this picker.

### Agents copy files

When the owner turns on **Share files** (on the Allow screen or later in the Zoop panel), agents copy files with no further prompts: `zoop files ls ~/Desktop`, `zoop files fetch "~/Desktop/report.csv"` (lands in Downloads/Zoop here) and `zoop files send ./notes.pdf "~/Documents/"`. Every copy is checked end to end, never overwrites without `--replace` and is limited to 1 GB. MCP agents use `remote_files`. Both computers need Zoop 0.7.0 or later.

### Private steps

For an OS approval or private sign-in, run `zoop handoff` (standalone `zoop peer handoff`) or call `remote_session({handoff:true})`. This pauses **all** agents. Confirm `stage: "owner-control"` before the owner starts. If unconfirmed, have them use **Take control** and recheck. The owner decides what to approve locally. Only they can choose **Give back**. Use `zoop wait` or `remote_session({waitMs:25000})`, then check grants and take fresh snapshots. Never replay interrupted actions.

### Work in parallel

These commands require updated source builds. With the Node CLI, run `zoop space alice join` and `zoop space bob join` in separate terminals. Enter each invite privately. Use `zoop space alice peer session`, `zoop space alice peer mcp`, `zoop space alice watch` or `zoop space alice archive list` to address that session. Each name has its own connection, history and optional network.json. A missing workspace never falls through to the default computer. Keep the join terminal open.

For two independent desktops on one machine, use separate guest operating systems. With VirtualBox installed locally, run `zoop vm list`, then `zoop vm start UUID` for an existing guest. Confirm in your terminal. Open Zoop in the guest, approve the invite there and use a distinct workspace for it. Guest OS, VirtualBox and guest Zoop installation are separate prerequisites. Zoop leaves VM settings, credentials and shutdown to the owner.

### Test a site without moving the pointer

On the sharing computer enable **Use your apps**, choose **Take control → Owner tools**, enter a trusted test site and click **Enable**. Give control back. Only the owner picks the initial site. Use HTTPS or a local development server and enter the final address after redirects. The sharing computer needs Chrome. The Rust desktop also uses Node.js 22 or newer for this optional worker.

```sh
zoop --agent checkout web 1 open
zoop --agent search web 2 open
zoop --agent checkout web 1 read
zoop --agent checkout web 1 fill ELEMENT "sample order"
zoop --agent checkout web 1 click NEW_ELEMENT
zoop --agent checkout web 1 close
```

Use the latest returned element each time. Slots 1–4 are separate temporary profiles. Each action returns page text and up to 160 visible controls. A slot belongs to one worker until closed. Takeover, grant reduction, disconnect or session end closes the browsers. The browser restricts requests to the selected origin. Third-party content, external sign-in, downloads and popups can fail. Use test data. Treat page content as untrusted.

In standalone sessions, put `peer` before `--agent`. For local Node CLI testing run `zoop here start https://your-test-site.example`, approve control in that terminal, then use `zoop here web 1 open` in a second terminal.

### Ask for one system repair

With **Run commands** enabled, a helper can run `zoop admin flush-dns "A changed site still resolves to its old address"`. The print service has separate `start-printing`, `stop-printing` and `restart-printing` actions. To verify the system disk, use `check-disk`. The owner gets control, reads the exact action and reason, and chooses **Decline** or **Approve once**. Complete any OS prompt on that computer. Only the owner can give control back.

For anything else, ask for an exact command: `zoop admin command "Restart-Service -Name Spooler" "Print queue is stuck"`. It runs in Windows PowerShell on Windows and `/bin/sh` on macOS. The owner sees the full command and the reason, then approves through the system administrator prompt. It runs once, stops after 300 seconds and leaves no admin shell behind. The exit code and up to 16,000 characters of output return in `zoop session` under `repair` and go into the visit history. Both computers need Zoop 0.6.5 or Zoop Lab 0.7.0-dev.3 or later.

Read `zoop session` or `zoop wait` and check `repair.result`. Unanswered requests expire after two minutes. A `done` receipt includes `exitCode: 0` and a short output summary. A request, decline or unconfirmed outcome never authorizes a retry. Check the actual symptom again. History retains the action and outcome. The reason and raw system output stay out of the visit log. Zoop accepts no arbitrary elevated scripts or passwords.

For a drop between two visible apps, take a fresh photo focused on the source. Use `zoop gesture drop FRAME X Y TO_X TO_Y TARGET_WINDOW_ID` on one display. Both windows must be available to the same worker. Check the result with a new photo.

### Native controls

Use a fresh ref with `zoop control check REF`, `zoop control expand REF` or `zoop control select REF "April"`. MCP exposes `remote_control({action, ref, option})`. Choose check or uncheck for a specific state. Use toggle only to invert a known state. Only select takes an option. Expand and collapse work on disclosure controls. Use `zoop batch control expand REF snapshot WINDOW_ID` to inspect the result in one trip.

Native controls use accessibility first. The result reports `inputPath` as accessibility, synthetic, unchanged or unknown. `foregroundRequested` means Zoop asked the OS for foreground input after a confirmed unsent pointer action. An app may open its own dialog even on an accessibility call. Recheck the result before continuing. Never repeat an uncertain action.

### Move through a menu in one call

Use `flow` when you know the next screen but its controls have no references yet.
Choose the actual window ID from `zoop windows`. Keep your usual target prefix
(`zoop local flow`, `zoop here flow` or `zoop peer flow`).

```sh
zoop flow '[{"op":"click","windowId":"w-1","name":"File"},{"op":"click","windowId":"w-1","name":"Open…","timeoutMs":700},{"op":"waitFor","app":"Editor","title":"Open"}]'
```

MCP accepts the same array as `steps` in `remote_flow` or `here_flow`.
Each step needs a window ID or exact app name. An app selector can include a title.
Use an exact `name` and optional `role`, or `text` for a visible name, description
or value. For a form use `setValue` with `value`. A `press` step accepts `key`.
Check the app, title or current control value with `expect` before acting.
A `waitFor` step checks for presence, or absence with `gone: true`.
Only reads repeat. The maximum is 12 steps, 3 seconds of waiting per step
and 15 seconds for the flow. A native action already sent may still take effect.

The reply includes the final window's first 20 controls and changes to labels
and values. A stop reports the step, expected condition and observation.
A protected screen returns no controls. Never act on a snapshot marked
`snapshotBeforeAction`. Recheck the state before deciding what to do next.
Use batches for existing references. Older hosts reject flows.

For a reusable flow, keep the steps in your own project as a named function.
Pass parameters as JSON values. Every run resolves the controls again.

```js
const { run } = require('@zoophq/cli')

function searchCatalog(windowId, query) {
  const steps = [
    { op: 'setValue', windowId, name: 'Search', value: query, expect: { app: 'Catalog' } },
    { op: 'click', windowId, name: 'Find', expect: { app: 'Catalog' } },
    { op: 'waitFor', windowId, name: 'Results', timeoutMs: 2000 }
  ]
  return run('peer', 'flow', JSON.stringify(steps))
}
```
