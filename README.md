# Zoop

[![The word zoop as a marble run, with a green ball rolling through it. Give your AI hands.](docs/zoop-hero.jpg)](https://getzoop.vercel.app/)

**Computer use for small local models.** The AI on your laptop gets hands: it opens, reads, clicks and types in the real apps on your Mac or Windows PC. It needs no vision and no special training, and with a local model nothing leaves your computer. Claude Code, Codex and other big agents can use it too.

> **An 8B open model did 42 of 48 everyday jobs in real apps and websites,** on a 16 GB MacBook, half of them within 18 seconds. [See the test and run it yourself](docs/small-models.md).

## How it works

Instead of a screenshot, the model gets a short list, and answers with a name from it:

```
Window w-13: New customer (Sign-up)
text box "Full name" (empty)
text box "Email" (empty)
button "Cancel"
button "Submit"
```

`click "Submit"` finds that button, clicks it and shows the window again. No coordinates, and no guessing: if two buttons have that name, Zoop asks which one.

## Start in a minute

1. **Install Zoop** for [Mac (Apple silicon)](https://github.com/shubham909090/Zoop/releases/latest/download/Zoop-arm64.dmg) or [Windows x64](https://github.com/shubham909090/Zoop/releases/latest/download/Zoop-Setup-x64.exe). Not signed by Apple or Microsoft yet, so the system asks once:
   - **Mac:** System Settings → Privacy & Security → **Open Anyway**
   - **Windows:** **More info → Run anyway**
2. **Connect your AI app:**
   - **One click on a Mac:** [LM Studio](https://lmstudio.ai/install-mcp?name=zoop&config=eyJjb21tYW5kIjoiL0FwcGxpY2F0aW9ucy9ab29wLmFwcC9Db250ZW50cy9NYWNPUy96b29wLWNsaSIsImFyZ3MiOlsibWNwIiwibG9jYWwiXX0%3D) · [Cursor](https://cursor.com/en/install-mcp?name=Zoop&config=eyJjb21tYW5kIjoiL0FwcGxpY2F0aW9ucy9ab29wLmFwcC9Db250ZW50cy9NYWNPUy96b29wLWNsaSIsImFyZ3MiOlsibWNwIiwibG9jYWwiXX0%3D) · [VS Code](https://insiders.vscode.dev/redirect/mcp/install?name=zoop&config=%7B%22command%22%3A%22%2FApplications%2FZoop.app%2FContents%2FMacOS%2Fzoop-cli%22%2C%22args%22%3A%5B%22mcp%22%2C%22local%22%5D%7D) · [Goose](https://block.github.io/goose/extension?cmd=%2FApplications%2FZoop.app%2FContents%2FMacOS%2Fzoop-cli&arg=mcp&arg=local&id=zoop&name=Zoop&description=Use%20the%20apps%20on%20this%20computer)
   - **Windows, or any other MCP app** (Cline, Jan, Claude Desktop...): open **Agent setup** in Zoop and copy the settings for "LM Studio, Cline, Goose and other AI apps". They look like this:
     `{ "mcpServers": { "zoop": { "command": "/Applications/Zoop.app/Contents/MacOS/zoop-cli", "args": ["mcp", "local"] } } }`
   - **Claude Code:** `/plugin install zoop --marketplace shubham909090/Zoop`
   - **Codex:** install the [command line](#command-line), then run `zoop skill install codex`
   - **Any agent that uses skills:** install the [command line](#command-line), then run `npx skills add shubham909090/Zoop`
3. **Ask for something:** *"Open Notes and write down my shopping list."* Choose **Always allow** once, and it never asks again.

## Why it works with small models

| | |
| --- | --- |
| **Short** | Fourteen plain tools, about 1,300 tokens in total. Long windows come in pages. |
| **Names, not pixels** | Five buttons called "Delete" say which row they belong to. |
| **Reads pictures as words** | What an app only draws is read on your computer, and can be clicked by name too. |
| **Every step shows the result** | And a mistake explains itself: *There is nothing named New here. Did you mean "New Note"?* |
| **Out of your way** | It works behind the window you are using. When a step needs the front, it waits for a pause and gives it back. |
| **Tidy and light** | It closes what it opened, also when the model forgets to, and nothing of yours. At rest it uses about 45 MB on a Mac and 15 to 35 MB on Windows. |

Has your model got vision? Add `--vision` and it can also take a screenshot and click a point in it.

## What to ask

- *"In plan.txt, change Tuesday to Friday and save it."*
- *"Book this trip on the page: Asha Rao, Lisbon, aisle seat, 3 nights."*
- *"Make a folder Archive and move order.txt into it."*
- *"Find the price of Sharp Objects in this book shop."*

An 8B model did all of these in our test. With a bigger one, ask for more: *"Click through the sign-up form in Chrome and tell me what breaks."*

## All your computers, from one

Link your computers once, and your agent can work on any of them: *"Take the report from the office PC and put it in Numbers here."*

1. On the computer to be used, open Zoop and choose **Show code**.
2. On yours, type that code into Zoop, or give it to your agent.
3. Press **Allow** there, once, and choose what is permitted.

From then on it is simply there, also after a restart, whenever it is on and somebody is logged in. It never asks again, unless you want it to: each computer has a page with switches for seeing, using apps, copying files, running commands and **Ask me first**. While another computer works there, a small sign says so, with **Stop**.

```sh
zoop computers                                   # which there are, and whether they are online
zoop on "Office PC" windows --group              # any command, on that one
zoop on "Office PC" files fetch "~/report.xlsx"  # copy a file here
```

It goes between a Mac and a Windows PC as well, and each link is between two computers only: nobody gets on to the next one through it.

**Helping somebody?** Zoop is also AnyDesk for AI agents. They choose **Create an invite**, you paste it, and they allow what they want to. They see a banner the whole time, can take control or end it, and don't need an AI subscription. [More about help sessions](docs/guide.md#pair-once)

## Before you say Allow

- **It can read any open window**, also behind others. Close private ones first. With an online model, what it reads goes to that company.
- **It can send messages, delete things and change settings** without asking again. Passwords, codes and payments stay with you.
- **Running commands** gives an agent your account's rights. Ending a session cannot undo a change.
- **A linked computer comes in without asking.** Link only computers you trust, and remove one you no longer do.

[Privacy](PRIVACY.md) (no accounts, no tracking) · [Security](SECURITY.md)

## Command line

Works with the desktop app, and on its own for joining another computer. Needs Node 22 or newer.

```sh
npm i -g https://github.com/shubham909090/Zoop/releases/latest/download/zoop-cli.tgz
zoop local windows     # this computer
zoop join              # help another one, with an invite
zoop help
```

[All commands, MCP and Node examples](docs/cli.md) · [Fast workflows](docs/fast-workflows.md)

## More

[Guide and troubleshooting](docs/guide.md) · [Small-model test](docs/small-models.md) · [Source code and building](docs/development.md) · [All releases and checksums](https://github.com/shubham909090/Zoop/releases)

Something not working? [Tell us](https://github.com/shubham909090/Zoop/issues): your system, the app, and the first step that went wrong. Leave out invites, private text and user names.

## License

Zoop is available under the [MIT License](LICENSE). It bundles [Vercel Labs agent-desktop](https://github.com/vercel-labs/agent-desktop) 1.4.1 (Apache-2.0) and [PeerJS](https://github.com/peers/peerjs) (MIT), and is built with [Tauri](https://tauri.app). See [third-party notices](THIRD_PARTY_NOTICES.md).
