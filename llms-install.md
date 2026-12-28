# Installing Zoop (instructions for an AI agent)

Zoop lets a model use the apps on this Mac (Apple silicon) or Windows x64 PC through MCP. It has two parts: the Zoop app, which asks the user for permission and does the work, and a small MCP server.

1. **Is the app installed?** Mac: `/Applications/Zoop.app`. Windows: `%LOCALAPPDATA%\Programs\Zoop`. If not, ask the user to install it from https://github.com/shubham909090/Zoop/releases/latest (`Zoop-arm64.dmg` or `Zoop-Setup-x64.exe`). The builds are not notarized or signed yet, so the system warns once: on Mac, System Settings → Privacy & Security → Open Anyway; on Windows, More info → Run anyway. Let the user do this step.
2. **Add the MCP server** to the client's settings, keeping what is already there:

   ```json
   { "mcpServers": { "zoop": { "command": "npx", "args": ["-y", "@zoophq/cli", "mcp", "local"] } } }
   ```

   This needs Node 22 or newer. Without Node, use the copy inside the app as the command, with `"args": ["mcp", "local"]`: `/Applications/Zoop.app/Contents/MacOS/zoop-cli` on Mac, or the full path to `Programs\Zoop\cli\zoop.exe` under the user's local app data folder on Windows. Add `"--vision"` to the args if the model can see pictures.
3. **Check it:** call `list_windows`. The first time, Zoop asks the user on screen; they choose **Always allow** once. On a Mac they may also need to turn on Accessibility for Zoop; Zoop opens the right settings page.

There are no API keys and no environment variables to set.
