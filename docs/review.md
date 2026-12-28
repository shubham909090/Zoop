# Reviewing Zoop

The [0.6.4 preview](https://github.com/shubham909090/Zoop/releases/tag/v0.6.4) includes the standalone CLI and live viewer. Keep private invites, customer data and screen captures out of issues.

## Choose an entry point

| Question | Start here |
| --- | --- |
| How does the owner grant or pause access? | [Host session](../src/main/hostSession.ts) and [protocol](../src/shared/protocol.ts) |
| How can the helper join without installing a desktop app? | [CLI commands](../src/standalone/commands.ts), [connection](../src/standalone/connect.ts), [session](../src/standalone/session.ts) |
| How do agents avoid collisions? | [Assignments](../src/agent/team.ts), [workspace](../src/agent/workspace.ts), [input scheduling](../src/engine.ts) |
| What gets recorded? | [Live protocol](../src/shared/watch.ts), [viewer](../src/standalone/viewer.ts), [recording](../src/main/recording.ts), [history](../src/main/history.ts) |
| Where is the Rust implementation? | [Native source and release gates](https://github.com/shubham909090/Zoop/tree/zoop/rust-release-candidate/rust) |

## Try a disposable session

On macOS or Windows with Node 22+ and Chrome installed, start from a clean clone. The following builds a local tarball and installs it into an isolated project. It makes no changes to desktop or agent settings.

```sh
npm ci --ignore-scripts
npm run check
npm run build:cli -- --source
npm pack ./release/cli --pack-destination release
npm install --prefix ./release/review --ignore-scripts ./release/pairkite-cli-0.6.3-source.0.tgz
npm ci --prefix qa/session --ignore-scripts
node --import tsx qa/session/standalone.mjs ./release/review/node_modules/@pairkite/cli/pairkite.cjs
```

The rehearsal starts a private PeerServer and a synthetic Chromium host. It checks invite masking, both proofs, the comparison code, pre-approval state, CLI and MCP window reads, authenticated live viewing, takeover, handback, archive sharing and deletion, local view-only denial and shutdown. The host supplies invented window data and a canvas image. No real desktop is captured or driven.

## What to check on real machines

- Exercise a fresh invite with Electron and Rust hosts on both platforms. Try direct internet and fallback routes. Verify older hosts still allow commands when live viewing is unavailable.
- Revoke screen access while watching, take control while recording and interrupt a pending action. Confirm the viewer clears, no stale action runs and the owner can end the session.
- Assign different windows to two named workers, contend for one window and hand control back. Verify each agent re-reads state. Test application-specific focus changes and simultaneous terminal work.
- Check macOS permissions, Windows desktop restrictions, application updates and installer identity on disposable accounts. Review the [security model](../SECURITY.md) before using private data.

## Why one pointer?

The shared desktop has one foreground target. Zoop can read different windows concurrently and keep separate terminal state. It serializes pointer, keyboard and focus operations. Use a single batch for focus plus input and claim `screen` when the task needs exclusive coordinated UI access. Other people and unrelated tools can still move the pointer.

For truly simultaneous browser work, use separate browser automation contexts when that fits the task. For two independent visible desktops, use separate OS sessions or VMs. These are deployment choices. Zoop does not create virtual desktops or intercept a person's mouse.
