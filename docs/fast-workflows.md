# Fast workflows in Zoop

Examples below use the desktop app and [Node client](cli.md). With a standalone helper use `zoop peer` instead of `zoop`. For local CLI-only testing use `zoop here` instead of `zoop local` for supported commands. The `zoop` and `pairkite` commands are aliases. Desktop commands without a prefix operate on an approved remote session.

## Local testing

Open the app and run `zoop local start`. The desktop asks once for permission to view or control your apps. Keep private windows closed. Run `zoop local session` and check `target`, `stage` and `grants` before acting. Use the same commands below with `local` after `zoop`. The local bridge passes requests straight to the native engine. It needs no invite, relay or second device. Local and remote sessions are mutually exclusive.

```sh
zoop local windows --group
zoop local snapshot w-11 w-12 w-13 --interactive
zoop local batch '[{"op":"window","action":"focus","windowId":"w-11"},{"op":"press","windowId":"w-11","key":"ctrl+2"},{"op":"snapshot","windowId":"w-11"}]' --wait-for "Shipping"
zoop local stop
```

Substitute real window IDs. Use cmd+2 on Mac. Up to three distinct windows can be read in parallel. Clients share one input queue. A batch keeps its input steps together. A later snapshot of the same window invalidates earlier references, so give each window one agent and coordinate keyboard focus. If a request fails mid-action, inspect the result before continuing. The queue refuses excess work instead of launching unlimited processes.

All programs in your user account share this access. Screen capture and terminal access start off. Turn them on separately in the app if needed. Local pictures are temporary files outside remote History, deleted after ten minutes. Use **Take control** on the bar to pause. Typing a local CLI command does not automatically pause local mode. Use **Give back** to resume, then check `zoop local session` and refresh references. **End**, lock, sleep or the 30-minute limit terminates the session.

Optional skill installation is offline. Run `zoop skill install codex` for Codex, `zoop skill install claude` for Claude Code or `zoop skill install` for ~/.agents. Restart the agent session. This writes only the pairkite SKILL.md and refuses to overwrite different content. Remove the installed guide to uninstall the skill.

## Find the right window

```sh
zoop session
zoop windows --group
zoop snapshot w-11 w-12 w-13 --interactive
zoop snapshot w-11 --query "Shipping" --deep
```

Substitute IDs from your session. Reads can run across three windows at once. The last command searches the native result before the 600-control limit. Use deep mode only if a page is incomplete or a control is ambiguous. It gives the native reader more time. Every snapshot replaces that window’s previous references.

## Keep reads small (Zoop 0.7.0)

```sh
zoop local snapshot w-11 --limit 40
zoop local snapshot w-11 --changes
zoop local wait-for w-11 "Deployed" 300
```

Reads print one line per control, such as `@s1:e5 textfield "Address" = "trello.com" focused`. A leading `zoop --json` or `ZOOP_JSON=1` returns the raw objects. `--limit N` returns only the first N controls and counts the rest. Texts over 2,000 characters (300 for names of controls) end in `…`. `--query` shows the part around the match.

`--changes` (MCP `changes: true`) is a look. It lists only controls that are new, changed or moved since your last read of that window with the same filters. A look issues no references and leaves your existing references usable. Take an ordinary read to act on a new control. After a batch, the next look lists everything.

`wait-for` keeps reading, up to 300 seconds, until the text appears. It never sends input. It fails with `NOT_FOUND` at the deadline and stops early if a sign-in or code prompt appears. On a Mac, `windows` shows each Chrome window's profile, and `--title` also matches the profile name. On Windows, a frozen app returns `APP_NOT_RESPONDING`. An administrator window returns `ELEVATED_WINDOW`. Nothing is sent to either.

## Run a short plan

With the new CLI, put known steps in one command. This saves a round trip per extra step. Each example below is independent. Use actual window IDs and current refs.

```sh
zoop batch focus w-11 press w-11 ctrl+l find w-11 Address
zoop batch click @abc:e4 wait-for w-11 "Shipping"
zoop local batch focus w-12 press w-12 cmd+2 snapshot w-12
```

Use `focus`, `restore` or `minimize` with a window ID, `press ID KEY`, `click REF`, `right-click REF`, `set-value REF "text"` or `scroll REF down 3`. Finish with at most one read. Choose `windows`, `snapshot ID`, `find ID "text"` for one filtered read, or `wait-for ID "text"` for a bounded wait. Quote each text value as one argument. The JSON form below also works on 0.6.2.

For a known window, focus Chrome, open its second tab and check for a heading. This example uses Windows shortcuts. Use cmd+2 on macOS.

```sh
zoop batch '[{"op":"window","action":"focus","windowId":"w-11"},{"op":"press","windowId":"w-11","key":"ctrl+2"},{"op":"snapshot","windowId":"w-11"}]' --wait-for "Shipping"
```

MCP clients can send the same array as `remote_batch({steps, waitFor:"Shipping"})`. Keep MCP running across calls. A batch needs **Use your apps**. Up to twelve steps execute in order on the host. The final step can be a snapshot or a window list. The other steps can be window, press, click, rightClick, scroll or setValue. With waitFor, the host reads up to three times for matching text and returns matching controls. The limit for starting additional reads is 1.5 seconds. An individual native read can take longer.

**Stop at a decision.** A text match means that text appeared somewhere in the window. It cannot prove a form was submitted. Never batch a confirmation that depends on a previous result. Failed actions can have side effects. Check state and avoid replaying the sequence.

## Let the owner work

On your own computer, agents stay out of your way. Apps and pages open behind the window you work in. Most clicks and typing need neither the front nor your pointer. A step that does waits until you pause for a second, then puts your window and pointer back. At the end, `zoop local tidy` (the `clean_up` tool) closes what the agent opened and nothing else. A window in which you opened something too stays. If something has unsaved text, it is left open and the agent is asked.

On a computer you are helping:

When automatic pause is available, a local click, scroll or key event outside the app pauses the helper. The observer reports activity only, without key values. **Take control** is always available on the live bar. It pauses capture and closes the interactive terminal. Only the owner can **Give back**, which resumes sharing and recording if still enabled.

On owner-control, use `zoop wait` or `remote_session({waitMs:25000})`. Check the reply. If the owner still has control, keep waiting. After the handoff, check grants and request fresh snapshots. Work is never automatically replayed.

## Measure it

Run `node --require tsx/cjs qa/session/batch-cost.cjs` from the checkout to compare three CLI invocations with one batch. This uses a temporary app profile, real CLI and IPC, an 80 ms simulated round trip and a fake desktop. It checks that both paths deliver the same steps in the same order. It measures process and transport overhead only.

The disposable Windows job in [desktop checks](https://github.com/shubham909090/Zoop/actions/workflows/verify-desktop.yml) runs two desktop instances against a loopback relay. Its Chrome comparison alternates separate and grouped calls on one connected MCP process. It also checks an in-page action, inspects local reports in Explorer and reads Chrome, Explorer and Notepad together. Browser content and files are disposable. Timings include local transport and native automation. They exclude model reasoning and internet latency.

### Windows runs on 6943489

Each sequence focused the test browser and selected tabs 1, 2 and 1. The runner checked the final title. Times below are milliseconds, in execution order.

| Hosted Windows runner | Separate, first focus | Batch A | Batch B | Separate, already focused | Read Chrome, Explorer and Notepad |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Update and session](https://github.com/shubham909090/Zoop/actions/runs/49935898020) | 2,694 | 160 | 157 | 319 | 1,724 |
| [Desktop checks](https://github.com/shubham909090/Zoop/actions/runs/49935873955) | 2,358 | 259 | 248 | 497 | 1,798 |

The first sequence includes switching from a different foreground app. Compare the last three browser measurements for the already-focused case. These two samples do not establish market performance or predict latency between two homes.

## Recover a missing control

Use `zoop snapshot w-11 --query Shipping --visual-fallback` for a foreground window when all-display capture is appropriate. The equivalent MCP argument is `visualFallback:true`. Zoop checks accessible controls first. A missing match or incomplete browser view can return a photo if **Share screens** is on. CLI returns a file path. MCP returns the image inline. Remote photos stay in the helper’s History.

An ambiguous input can return up to five matches from a fresh, deeper read with parent labels. Only the read repeats. Confirm which control is intended and check the outcome before using a new ref. A targeted shortcut tries to focus its window once and stops if focus or ownership cannot be confirmed.

On updated hosts, `--verify` and `--expect` can send the action and its verification read in one trip. Older hosts retain separate calls. An expected string can already be present before an action.

## Review a recording

Open **History** and select a timestamp beside an action to play from just before it. The offset excludes time the owner held control. With **Share with agent** on for this session, `zoop history` and `local_history` expose `playback.file` and `playback.offsetMs`. Use **Show file** for the original MP4 or WebM.
