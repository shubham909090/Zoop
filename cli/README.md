# Zoop

**Computer use for small local models.** The AI on your laptop gets hands: it opens, reads, clicks and types in the real apps on your Mac or Windows PC. It needs no vision and no special training. Claude Code, Codex and other big agents can use it too.

An 8B open model did 42 of 48 everyday jobs in real apps and websites on a 16 GB MacBook ([the test, and how to run it](https://github.com/shubham909090/Zoop/blob/main/docs/small-models.md)).

Instead of a screenshot, the model gets a short list:

```
Window w-13: New customer (Sign-up)
text box "Full name" (empty)
text box "Email" (empty)
button "Cancel"
button "Submit"
```

It answers with a name, like `click "Submit"`. Zoop finds that button, clicks it and shows the window again.

## Start

1. Install the free [Zoop app for Mac or Windows](https://github.com/shubham909090/Zoop/releases/latest). It works behind the window you are using.
2. Connect your AI app:

**LM Studio, Cline, Goose, Jan, Cursor, Claude Desktop and other MCP apps**

```json
{ "mcpServers": { "zoop": { "command": "npx", "args": ["-y", "https://github.com/shubham909090/Zoop/releases/latest/download/zoop-cli.tgz", "mcp", "local"] } } }
```

One click on a Mac, once the app is installed: [LM Studio](https://lmstudio.ai/install-mcp?name=zoop&config=eyJjb21tYW5kIjoiL0FwcGxpY2F0aW9ucy9ab29wLmFwcC9Db250ZW50cy9NYWNPUy96b29wLWNsaSIsImFyZ3MiOlsibWNwIiwibG9jYWwiXX0%3D) · [Cursor](https://cursor.com/en/install-mcp?name=Zoop&config=eyJjb21tYW5kIjoiL0FwcGxpY2F0aW9ucy9ab29wLmFwcC9Db250ZW50cy9NYWNPUy96b29wLWNsaSIsImFyZ3MiOlsibWNwIiwibG9jYWwiXX0%3D) · [VS Code](https://insiders.vscode.dev/redirect/mcp/install?name=zoop&config=%7B%22command%22%3A%22%2FApplications%2FZoop.app%2FContents%2FMacOS%2Fzoop-cli%22%2C%22args%22%3A%5B%22mcp%22%2C%22local%22%5D%7D) · [Goose](https://block.github.io/goose/extension?cmd=%2FApplications%2FZoop.app%2FContents%2FMacOS%2Fzoop-cli&arg=mcp&arg=local&id=zoop&name=Zoop&description=Use%20the%20apps%20on%20this%20computer)

Add `"--vision"` at the end if your model can see pictures. Without Node, use the copy inside the app: `/Applications/Zoop.app/Contents/MacOS/zoop-cli` on Mac or `%LOCALAPPDATA%\Programs\Zoop\cli\zoop.exe` on Windows, with `mcp local`.

**Claude Code and Codex**

```sh
npm i -g https://github.com/shubham909090/Zoop/releases/latest/download/zoop-cli.tgz   # Node 22+
zoop skill install claude     # or: codex
```

3. Ask for something: *"Open Notes and write down my shopping list"*. The first time, Zoop asks you once. Choose **Always allow**, and it never asks again.

## Why it suits small models

- **Fourteen plain tools**, about 1,300 tokens in total, so they fit in a short context.
- **Controls go by name.** Nothing to count, no coordinates. Several buttons called "Delete" say which row they belong to, and Zoop never guesses between them.
- **Every action shows the result**, and says so when nothing changed.
- **Mistakes explain themselves**: "There is nothing named New here. Did you mean "New Note"?"
- **Pictures as words**: what an app only draws is read on your computer, and can be clicked by name too.
- **Tidy**: it closes what it opened, also when the model forgets to, and nothing of yours.

## What to use it for

- *"Copy this month's totals from our old accounting app into Numbers."* No API or plugin needed.
- *"Click through the sign-up form in Chrome and tell me what breaks."*
- *"Dad's printer stopped working. Have a look."* With his permission, on his computer.

## Help someone else's computer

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
