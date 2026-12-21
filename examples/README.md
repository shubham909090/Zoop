# Reference projects

These upstream repositories were used to compare window targeting, input delivery and terminal lifecycle. Pairkite uses agent-desktop 1.4.1 and node-pty 1.1.0 from the lockfile. The native point helpers are original to Pairkite. The other repositories are references only.

| Project | Reference checkout |
| --- | --- |
| [agent-desktop](https://github.com/vercel-labs/agent-desktop) | e00ed7a |
| [node-pty](https://github.com/microsoft/node-pty) | 5727cd4 |
| [PyAutoGUI](https://github.com/asweigart/pyautogui) | b4255d0 |
| [gohook](https://github.com/robotn/gohook) | 8a788a2 |
| [Open Skydive](https://github.com/Rikinshah787/open-skydive/blob/54a2c37/src/reflex.rs) · local response loops | 54a2c37 |
| [openSkydive](https://github.com/ThinkFlowLab/openSkydive/blob/9647d60/src/core/remoteRouter.ts) · intent routing | 9647d60 |
| [OpenSky](https://github.com/Abhishek764/opensky/blob/b832c69/src/opensky/engine.py) · planning and UI observation | b832c69 |
| [agent-browser](https://github.com/vercel-labs/agent-browser/tree/d633611) · batching and fresh references | d633611 |
| [cua-driver](https://github.com/trycua/cua/tree/5a345cf/libs/cua-driver) · change-only reads, carried refs, Chromium wake, hung and elevated windows | 5a345cf |
| [Hermes Agent](https://github.com/NousResearch/hermes-agent/tree/148b9ea/tools/computer_use) · label caps, agent-facing computer use | 148b9ea |

Keep checkouts in the ignored `release/examples/` folder. They are not build inputs.
