# Zoop: computer use for any AI model

Zoop lets an AI use the real apps on your Mac or Windows PC: open them, read them, click, type, fill in forms. **The model needs no vision and no computer-use training.** If it can call a tool, it can use Zoop, including small open models running on your own machine.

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

1. Install the free [Zoop app for Mac or Windows](https://github.com/shubham909090/Zoop/releases/latest). It works quietly in the background.
2. Connect your AI app:

**LM Studio, Cline, Goose, Jan, Cursor, Claude Desktop and other MCP apps**

```json
{ "mcpServers": { "zoop": { "command": "npx", "args": ["-y", "@zoophq/cli", "mcp", "local"] } } }
```

One click: [LM Studio](https://lmstudio.ai/install-mcp?name=zoop&config=eyJjb21tYW5kIjoibnB4IiwiYXJncyI6WyIteSIsIkB6b29waHEvY2xpIiwibWNwIiwibG9jYWwiXX0%3D) · [Cursor](https://cursor.com/en/install-mcp?name=Zoop&config=eyJjb21tYW5kIjoibnB4IiwiYXJncyI6WyIteSIsIkB6b29waHEvY2xpIiwibWNwIiwibG9jYWwiXX0%3D) · [VS Code](https://insiders.vscode.dev/redirect/mcp/install?name=zoop&config=%7B%22command%22%3A%22npx%22%2C%22args%22%3A%5B%22-y%22%2C%22%40zoophq%2Fcli%22%2C%22mcp%22%2C%22local%22%5D%7D) · [Goose](https://block.github.io/goose/extension?cmd=npx&arg=-y&arg=%40zoophq%2Fcli&arg=mcp&arg=local&id=zoop&name=Zoop&description=Use%20the%20apps%20on%20this%20computer)

Add `"--vision"` at the end if your model can see pictures. Without Node, use the copy inside the app: `/Applications/Zoop.app/Contents/MacOS/zoop-cli` on Mac or `%LOCALAPPDATA%\Programs\Zoop\cli\zoop.exe` on Windows, with `mcp local`.

**Claude Code and Codex**

```sh
npm i -g @zoophq/cli          # Node 22+
zoop skill install claude     # or: codex
```

3. Ask for something: *"Open Notes and write down my shopping list"*. The first time, Zoop asks you once. Choose **Always allow**.

## Why it suits small models

- **Ten plain tools**, about 900 tokens in total, so they fit in a short context.
- **Controls go by name.** Nothing to count, no coordinates. Several buttons called "Delete" say which row they belong to, and Zoop never guesses between them.
- **Every action shows the result**, and says so when nothing changed.
- **Mistakes explain themselves**: "There is nothing named New here. Did you mean "New Note"?"
- **Light**: the client uses about 10 MB of memory.

[How small models did in our test, and how to run it yourself](https://github.com/shubham909090/Zoop/blob/main/docs/small-models.md)

## Help someone else's computer

Zoop also works like AnyDesk for AI agents. The other person creates an invite, compares six digits with you, picks what to allow, and can take control or stop at any time.

```sh
claude mcp add --scope user zoop -- zoop mcp     # tools for the other computer
zoop session                                     # is it connected, and what is allowed?
```

## More

- `zoop help` lists every command. `zoop guide` prints the guide your agent reads.
- [Full command reference](https://github.com/shubham909090/Zoop/blob/main/docs/cli.md): several agents at once, Node API, no-app mode, recordings, files.
- [Permissions and safety](https://github.com/shubham909090/Zoop/blob/main/SECURITY.md). Zoop leaves passwords, codes and payments to you.
- [Website](https://shubham909090.github.io/Zoop/) · [Source](https://github.com/shubham909090/Zoop) · MIT License
