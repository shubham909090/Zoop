# Reporting a security issue

Use [GitHub private vulnerability reporting](https://github.com/shubham909090/Zoop/security/advisories/new) for anything that could expose data, bypass consent, impersonate a peer or leave access active after a session ends. Include the version, OS, which side was affected, the selected permissions and the smallest steps that reproduce it with sample data.

Keep invite codes, tokens, relay credentials, real command output and screenshots of private apps out of reports. Reproduce with accounts and computers you control or have permission to test.

## Update integrity

From 0.4.0, preview updates require a [signed manifest and matching package hash](docs/preview-updates.md). Report a suspected signing key compromise privately. Never include key material. The project signature applies to in-app downloads. OS publisher signing and Apple notarization are still pending.

## Before testing

Zoop (formerly Pairkite and WindowHarbor) is an early preview. Start with a spare account and a disposable dataset. Grant only what you intend to share. Access to windows covers multiple applications. Close private windows first.

- Use a trusted call to compare the six digits. Anyone who receives an unexpired invite can request access. Decline unexpected requests and create a new invite if a code was exposed.
- Treat application content and terminal output as untrusted input to an agent. Never follow instructions embedded in a window or log without checking them with the person requesting help.
- UI interactions can submit forms, delete files or operate other tools, including a terminal. Per-command review covers only the dedicated terminal tool when session approval is off.
- **Run commands** starts off for new helpers. When enabled, the default **For this session** lets the agent issue commands without further prompts. Turn that option off for a **Run once** decision on every request.
- Saved devices use an OS-encrypted pairing secret. Access settings can be preselected on reconnect. Check them before each **Allow**. Forget the device if control of either computer changes. Forgetting does not remove a copy on the other computer.
- **Linked computers** come in without a question until you change that. Each has a permanent key, and both sides check it on every connection. The code that links two computers has eight characters, works once and for ten minutes, and the person at the computer still has to press **Allow** and choose what is permitted. Nothing is allowed that is not switched on there, and only the person at that computer can switch it on. **Remember this computer** on the Allow screen of a help session links the two in the same way: turn it off when you allow somebody just this once. Each direction is a choice of its own: a computer you use gets no access to yours. A link is not passed on to other computers, but whoever may use a terminal or run commands on a computer can also use the links that computer has. **Remove** ends it at once, and **Stop** on the sign ends what is going on and asks you the next time.
- A linked computer can do what its switches say while nobody looks. Whoever can use an account on it, or an agent running there, has the same access. Text on the other computer can try to give your agent orders. Zoop marks it as information, but a model can still fall for it, so do not let an agent work alone where strangers can write, such as an inbox, with something that matters open beside it. Leave **Run commands** off where you don't need it, and remove a computer before you give it away.
- Only accept commands you understand. They run with the host user's privileges and can access files and the network. Ending a session cannot reverse actions or recall information already sent.
- The local bridge trusts the helper's OS user. A process running under that account can use an active session. Tool results may reach a third-party model provider.

- **Share screens** is opt-in for each session. It includes all monitors and notifications. Combined with **Use your apps**, it permits visible mouse and keyboard input in the foreground. Independent accessibility and terminal permissions remain computer-wide.
- **Allow recording** permits recording all displays during the current share. Audio is off by default. Only the owner can enable **Computer sound** (all apps and notifications) or **Microphone** (voice and surroundings) under **Share screens**. These independent choices apply to Watch live and approved recordings. The viewer starts muted. Listening alone stores no file. Stopping a video on the helper keeps permission for another video. Turning off the owner’s switch revokes it immediately. During a remote session it streams to the helper, with no video file on the host. Local recordings stay in History on this computer. Turning off permission cannot recall transferred data. Changing permissions, losing the connection or taking control can leave a partial recording. Only share reviewed videos with consent. Deleting a video keeps the visit and other media. Clearing a session removes all its stored files. External copies remain in either case.
- [Session history](docs/guide.md#session-history) stores summaries and captures in the helper’s local profile until deleted. Share only the intended session with an agent. Local OS account access, backups, and copies already sent to an agent are outside that grant.
- **Take control** blocks new work, disables the screen tracks, pauses recording and closes the interactive shell. The OS capture indicator may remain visible. **Give back** resumes only the sharing and recording still approved in this session. Turning off sharing, changing displays or disconnecting discards the capture grant. It cannot retract text, files or input already delivered. Do not put secrets in commands. The owner sees submitted lines in Activity, and masking is best effort.
- Default internet pairing can use [iroh community relays](docs/guide.md#networking) after direct WebRTC stalls. A private ICE or PeerServer override disables that fallback on the configured computer. A relay can see connection metadata. Load only trusted, short-lived relay files. Protect the file after import.

If anything looks wrong, use **End** on the banner, close the app and check what changed. If credentials may have been shared, revoke them through the affected service. Report suspected bugs privately.

## Local desktop testing

`zoop local start` requires approval on this computer. It shares permissions with programs running under the same OS account. Use an isolated test account for untrusted software. Commands and capture start disabled. Local photos and clips go to Downloads/Zoop and remain there until removed. The live bar, revocation, lock and session expiry apply. Local mode uses manual takeover so typing at the CLI does not interrupt your work. No remote session may be active at the same time.

## Standalone Node CLI in source

The CLI can join an attended session without the helper desktop. The owner still approves in Zoop. Use a fresh invite in the private prompt. Configure private servers explicitly in the [CLI profile](docs/cli.md#installation-details) before joining. The default uses public PeerJS signaling, STUN and an optional encrypted iroh fallback. Treat connection metadata as visible to service operators.

The viewer uses a temporary loopback HTTP port. Its private link acts as a short-lived viewing credential. Keep it out of chats, logs and public browsers. The viewer exposes only the approved live stream. It never accepts agent commands. Closing the tab stops polling. End the viewer process to invalidate the link immediately.

Same-account programs can reach the local IPC endpoint and files. Team assignments prevent accidental collisions between cooperating agents. They do not isolate users or constrain shell access. Standalone local testing has no desktop banner. Keep its terminal visible, end with Ctrl+C before leaving the computer and avoid simultaneous desktop controllers. Use the app when you need the full set of takeover controls.
