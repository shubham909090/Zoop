# Zoop

**One AI. All your computers.** Link your Macs and PCs once, peer to peer. From then on, your AI can open, click and type on any of them, in the real apps, while you do something else. Works with Claude Code, Codex, Cursor, LM Studio and other MCP apps. Free and open source.

```sh
zoop computers                                   # your computers, and whether they are online
zoop on "Shop PC" windows --group                # any command, on that one
zoop on "Office PC" files fetch "~/report.xlsx"  # copy a file here
```

What to ask your agent:

- *"Switch all my computers to dark mode."*
- *"Read today's total on the shop PC and write it in the report on the office PC."*
- *"Dad's printer stopped working. Have a look."*

There is no Zoop account and no Zoop cloud. Each computer has its own switches for what it lets the others do, and shows a small sign with **Stop** while one of them works there.

## Start

1. Install the free [Zoop app for Mac or Windows](https://github.com/shubham909090/Zoop/releases/latest). It works behind the window you are using.
2. Connect your AI app:

**LM Studio, Cline, Goose, Jan, Cursor, Claude Desktop and other MCP apps**

```json
{ "mcpServers": { "zoop": { "command": "npx", "args": ["-y", "@zoophq/cli", "mcp", "local"] } } }
```

One click on a Mac, once the app is installed: [LM Studio](https://lmstudio.ai/install-mcp?name=zoop&config=eyJjb21tYW5kIjoiL0FwcGxpY2F0aW9ucy9ab29wLmFwcC9Db250ZW50cy9NYWNPUy96b29wLWNsaSIsImFyZ3MiOlsibWNwIiwibG9jYWwiXX0%3D) · [Cursor](https://cursor.com/en/install-mcp?name=Zoop&config=eyJjb21tYW5kIjoiL0FwcGxpY2F0aW9ucy9ab29wLmFwcC9Db250ZW50cy9NYWNPUy96b29wLWNsaSIsImFyZ3MiOlsibWNwIiwibG9jYWwiXX0%3D) · [VS Code](https://insiders.vscode.dev/redirect/mcp/install?name=zoop&config=%7B%22command%22%3A%22%2FApplications%2FZoop.app%2FContents%2FMacOS%2Fzoop-cli%22%2C%22args%22%3A%5B%22mcp%22%2C%22local%22%5D%7D) · [Goose](https://block.github.io/goose/extension?cmd=%2FApplications%2FZoop.app%2FContents%2FMacOS%2Fzoop-cli&arg=mcp&arg=local&id=zoop&name=Zoop&description=Use%20the%20apps%20on%20this%20computer)

Add `"--vision"` at the end if your model can see pictures. Without Node, use the copy inside the app: `/Applications/Zoop.app/Contents/MacOS/zoop-cli` on Mac or `%LOCALAPPDATA%\Programs\Zoop\cli\zoop.exe` on Windows, with `mcp local`.

**Claude Code and Codex**

```sh
npm i -g @zoophq/cli          # Node 22+
zoop skill install claude     # or: codex
```

3. Link another computer: install Zoop there too and choose **Show code**. Then, here:

```sh
zoop computers add CODE       # press Allow there, once
```

The first time your agent uses a computer, Zoop asks you once. Choose **Always allow**, and it never asks again.

## How it works

Instead of a screenshot, the model gets a short list, and answers with a name from it, like `click "Submit"`:

```
Window w-13: New customer (Sign-up)
text box "Full name" (empty)
text box "Email" (empty)
button "Cancel"
button "Submit"
```

- **Controls go by name.** No coordinates. Several buttons called "Delete" say which row they belong to, and Zoop never guesses between them.
- **Every action shows the result**, and says so when nothing changed.
- **Pictures as words**: what an app only draws is read on that computer, and can be clicked by name too.
- **Tidy**: it closes what it opened, and nothing of yours.
- **Small models can do it too**: fourteen plain tools, about 1,300 tokens in total. An 8B open model did 42 of 48 everyday jobs on a 16 GB MacBook. Zoop was tuned on those jobs, so take it as a best case ([the test](https://github.com/shubham909090/Zoop/blob/main/docs/small-models.md)).

## Help somebody once

Zoop also works like AnyDesk for AI agents. The other person creates an invite, compares six digits with you, picks what to allow, and can take control or stop at any time.

```sh
claude mcp add --scope user zoop -- zoop mcp     # tools for the other computer
zoop session                                     # is it connected, and what is allowed?
```

## More

- `zoop help` lists every command. `zoop guide` prints the guide your agent reads.
- [Full command reference](https://github.com/shubham909090/Zoop/blob/main/docs/cli.md): several agents at once, Node API, no-app mode, recordings, files.
- [Permissions and safety](https://github.com/shubham909090/Zoop/blob/main/SECURITY.md) · [Privacy](https://github.com/shubham909090/Zoop/blob/main/PRIVACY.md): no accounts, no tracking. Zoop leaves passwords, codes and payments to you.
- [Website](https://getzoop.vercel.app/) · [Source](https://github.com/shubham909090/Zoop) · MIT License
