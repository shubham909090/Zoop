# Zoop

[![One AI. All your computers. Zoop](docs/zoop-hero.jpg)](https://getzoop.vercel.app/)

**One AI. All your computers.** Link your Macs and PCs once, peer to peer. From then on, your AI can open, click and type on any of them, in the real apps, while you do something else.

It works with Claude Code, Codex, Cursor, LM Studio and other MCP apps. Free and open source, for Mac and Windows.

https://github.com/user-attachments/assets/d6eb1b34-ef87-4f80-8b5c-d40e8f8ab835

*A real recording of Claude Code with Zoop on test computers, sped up in places.*

## Ask once, on any computer

- *"Switch all my computers to dark mode."*
- *"Read today's total on the shop PC and write it in the report on the office PC."*
- *"Fetch report.xlsx from the office PC and open it here."*
- *"Dad's printer stopped working. Have a look."*
- *"Watch how I enter this invoice, then do the other twenty."*
- *"When I double-press Cmd+J, answer the question on my screen."*

| | |
| --- | --- |
| **Link once** | A linked computer is simply there, also after a restart, whenever it is on and somebody is logged in. It never asks again, unless you want it to. |
| **Peer to peer** | Your computers talk to each other, encrypted. There is no Zoop account and no Zoop cloud. Where no direct line is possible, a public relay passes on the encrypted data and cannot read it. |
| **Many at once** | One agent can work on several computers at the same time, Mac and Windows mixed. |
| **See them all** | Say *"show me the shop PC"* or *"show me all my screens"*, and they are there live, side by side. |
| **Use them yourself** | Press **Use mouse and keyboard** in that live screen and work on the other computer by hand, Mac or Windows. Copy and paste go both ways. |
| **You stay the boss** | Each computer has its own switches for seeing, using apps, copying files, running commands and **Ask me first**. While another computer works there, a small sign says so, with **Stop**. |

## Ready in three steps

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
3. **Link the others.** Install Zoop there too and choose **Show code**. Type that code into Zoop on your computer, or give it to your agent, and press **Allow** there, once.

Then ask: *"Put today's sales from the shop PC into Numbers here."* The first time, choose **Always allow**, and it never asks again.

## It reads. It doesn't squint.

Instead of a screenshot, the model gets a short list, and answers with a name from it:

```
Window w-13: New customer (Sign-up)
text box "Full name" (empty)
text box "Email" (empty)
button "Cancel"
button "Submit"
```

`click "Submit"` finds that button, clicks it and shows the window again. No coordinates, and no guessing: five buttons called "Delete" say which row they belong to, and if two have the same name, Zoop asks which one.

- **Pictures become words too.** What an app only draws is read on your computer, and can be clicked by name.
- **Word, Excel and PowerPoint on Windows.** It fills a table or many cells in one step, changes a few words on a slide, and reads a running slide show.
- **Every step shows the result.** A mistake explains itself: *There is nothing named New here. Did you mean "New Note"?*
- **Out of your way.** It works behind the window you are using, and yours stays in front. On a Mac it even types there. When a step does need the front, it waits for a pause and gives it back at once.
- **Tidy and light.** It closes what it opened, and nothing of yours. At rest it uses about 45 MB on a Mac and 15 to 35 MB on Windows.

Has your model got vision? Add `--vision` and it can also take a screenshot and click a point in it.

## Show it once

- **It follows you.** Say *"help me while I do this"*. Zoop tells your agent what you click and type, in words, and the agent helps behind your window.
- **It learns it.** Say *"see what I did"*, and it becomes a routine: a list of steps you can read, change and run again with other names and numbers.
- **It does it by itself.** *"When I click Save in Excel, do the report."* Such a rule needs no AI running, and you can turn it off or change it in Zoop under **Routines**.

This works on your computer and on linked ones. A routine finds things by their names, and stops at a step that does not fit instead of guessing. Zoop follows only while your agent asks for it or a rule is on, a small sign shows it, and password boxes are never read.

## Any AI. Even a small one.

Because it is only text, a small model on your own laptop can do it too, and then nothing leaves your computer. An 8B open model did **42 of 48 everyday jobs** in real apps and websites on a 16 GB MacBook, half of them within 18 seconds. Zoop was tuned on those jobs, so take it as a best case. [See the test and run it yourself](docs/small-models.md).

It gets fourteen plain tools, about 1,300 tokens in total, and long windows come in pages.

## Your computers from the command line

```sh
zoop computers                                   # which there are, and whether they are online
zoop on "Office PC" windows --group              # any command, on that one
zoop on "Office PC" files fetch "~/report.xlsx"  # copy a file here
zoop on "Office PC" watch                        # see its screen live, or: zoop on all watch
zoop on "Office PC" watch --control              # use it with your own mouse and keyboard
zoop local routine run "Invoice" --set "Client=Rossi"   # do again what you showed once
```

Each link is between two computers only: nobody gets on to the next one through it.

**Helping somebody once?** They choose **Create an invite**, you paste it, and they allow what they want to. They see a banner the whole time, can take control or end it, and don't need an AI subscription. [More about help sessions](docs/guide.md#pair-once)

## Before you say Allow

- **It can read any open window**, also behind others. Close private ones first. With an online model, what it reads goes to that company.
- **It can send messages, delete things and change settings** without asking again. Passwords, codes and payments stay with you.
- **Running commands** gives an agent your account's rights. Ending a session cannot undo a change.
- **A linked computer comes in without asking.** Link only computers you trust, and remove one you no longer do.

[Privacy](PRIVACY.md) (no accounts, no tracking) · [Security](SECURITY.md)

## Command line

Works with the desktop app, and on its own for joining another computer. Needs Node 22 or newer.

```sh
npm i -g @zoophq/cli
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
