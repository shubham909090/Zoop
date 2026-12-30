# Installing Zoop (instructions for an AI agent)

Zoop lets a model use the apps on this Mac (Apple silicon) or Windows x64 PC, and on other computers the user links to it, through MCP. It has two parts: the Zoop app, which asks the user for permission and does the work, and a small MCP server.

1. **Is the app installed?** Mac: `/Applications/Zoop.app`. Windows: `%LOCALAPPDATA%\Programs\Zoop`. If not, ask the user to install it from https://github.com/shubham909090/Zoop/releases/latest (`Zoop-arm64.dmg` or `Zoop-Setup-x64.exe`). The builds are not notarized or signed yet, so the system warns once: on Mac, System Settings → Privacy & Security → Open Anyway; on Windows, More info → Run anyway. Let the user do this step.
2. **Add the MCP server** to the client's settings, keeping what is already there. The app contains it, so nothing else has to be installed:

   ```json
   { "mcpServers": { "zoop": { "command": "/Applications/Zoop.app/Contents/MacOS/zoop-cli", "args": ["mcp", "local"] } } }
   ```

   On Windows the command is the full path to `Programs\\Zoop\\cli\\zoop.exe` in the user's local app data folder, for example `C:\\Users\\Ana\\AppData\\Local\\Programs\\Zoop\\cli\\zoop.exe`. Add `"--vision"` to the args if the model can see pictures.
3. **Check it:** call `list_windows`. The first time, Zoop asks the user on screen; they choose **Always allow** once. On a Mac, macOS also has to let Zoop use apps, once: Zoop opens the right settings page and the error says what to choose there. Pass that on to the user word for word.
4. **Other computers (optional):** the user installs Zoop there too, chooses **Show code** and gives you that code. Run `zoop-cli computers add CODE` (the same program as in step 2); they press **Allow** there, once. Then `use_computer` with its name switches to it.

There are no API keys and no environment variables to set.
