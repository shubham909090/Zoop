# Zoop routine navigation benchmark

Local measurements on 18 December 2026. These numbers measure the common TypeScript workspace and transport using a disposable headless Chrome fixture. They exclude model inference, app startup and connection setup. The local route uses Zoop’s direct desktop queue and Unix socket. The remote route uses two WebRTC endpoints on this Mac with both selected candidates verified as TURN relays through a temporary coturn server.

The form, menu, file list, settings and page controls are HTML fixtures. The multi-window task reads three separate pages. Accessibility is simulated with DOM reads and writes. JPEG capture, call dispatch, framing, IPC and the TURN hop are real. This cannot establish macOS AX, Windows UIA, Rust native or real internet performance. No Codex comparison or model-turn counts were measured.

## Reproduce

Install dependencies, Chrome and coturn. Set `CHROME` to the Chrome executable if using a different location. From the repository root, run these in order.

```sh
ZOOP_BASELINE=1 node --import tsx qa/session/speed.mjs
node --import tsx qa/session/speed.mjs
```

Baseline mode disables socket reuse, negotiated snapshot differences and photo pacing, and issues explicit reads and actions. Both runs use the same fixture definitions. A failed assertion aborts the run. One warm-up and 12 timed repetitions per task per route passed with zero failures in the completed runs. Each task result is the median wall time in milliseconds. Calls are tool requests per task. A model may submit multiple tool calls in a turn.

| Task | Calls before → after | Local ms | Loopback TURN ms |
| --- | ---: | ---: | ---: |
| Fill and submit | 4 → 1 | 0.96 → 0.78 | 2.9 → 1.29 |
| Open menu and select | 5 → 1 | 1.17 → 0.8 | 3.65 → 1.27 |
| Three concurrent reads | 1 → 1 | 0.33 → 0.3 | 0.93 → 1.01 |
| Navigate a folder fixture | 3 → 1 | 0.71 → 0.48 | 2.11 → 1.03 |
| Change one setting | 3 → 1 | 0.68 → 0.48 | 2.18 → 1.02 |
| Follow a page link | 3 → 1 | 1.09 → 0.85 | 2.65 → 1.48 |

## Action latency

Each action uses three warm-ups and 40 timed runs per route. p50 and p95 in milliseconds use nearest rank. The large fixture contains 272 controls. Batch means one click and a fresh snapshot. The screenshot is an 800 × 600 JPEG. Bytes count the framed application messages, excluding protocol overhead below the data channel.

| Route | Action | p50 before → after | p95 before → after | Bytes before → after |
| --- | --- | ---: | ---: | ---: |
| Local | read | 0.95 → 0.91 | 1.19 → 1.38 | — |
| Local | click | 0.19 → 0.16 | 0.24 → 0.21 | — |
| Local | type | 0.19 → 0.17 | 0.25 → 0.18 | — |
| Local | batch | 1.04 → 1 | 1.75 → 1.64 | — |
| Local | screenshot | 33.53 → 33.7 | 50.91 → 51.47 | — |
| TURN | read | 2.84 → 1.57 | 3.39 → 1.99 | 19042 → 1630 |
| TURN | click | 0.62 → 0.66 | 0.66 → 1.05 | 165 → 165 |
| TURN | type | 0.62 → 0.65 | 0.68 → 0.86 | 185 → 185 |
| TURN | batch | 3 → 1.74 | 7.58 → 1.95 | 19191 → 1829 |
| TURN | screenshot | 54.05 → 113.47 | 1287.6 → 503.94 | 179948 → 180643 |

The largest improvement was removing calls between screen transitions. Individual relay clicks, text entry and the multi-read did not improve in this run. Sub-millisecond differences are sensitive to machine load. A previous photo taking 250 ms or longer enables pacing for one minute on supporting peers. That cut slow transfers here but increased median screenshot latency. A photo always needs separate permission. A flow never takes one automatically.

The transport reuses at most one previous eligible control list per direction, drops it on permission changes and rebinds unchanged rows to the fresh snapshot ID. It never substitutes an old accessibility read for a new one. CLI and MCP use the same flow syntax. See [the client guide](cli.md#move-through-a-menu-in-one-call).

