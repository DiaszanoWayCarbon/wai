# wai-1password

Gives your agents [1Password Environments](https://www.1password.dev/environments/). This extension has no code: its manifest contributes the [1Password Environments MCP server](https://www.1password.dev/environments/mcp-server), which ships inside the 1Password desktop app, to every session wai starts:

```toml
[[contributes.mcp_servers]]
name = "1password"
command = "1password-mcp"
```

With it, an agent can list your Environments and the names of their secrets, create and rename Environments, add secrets to one, and mount an Environment as a local `.env` file in the project. **It never sees a secret's value**: 1Password's server cannot return one, even when the agent asks.

## Requirements

The extension's page in wai's Extensions manager shows the first and third as **Found** or **Missing** under Requirements. All of these must hold, or the server is left out of sessions:

1. **The 1Password desktop app** for Mac or Linux, signed in, with a version that includes the MCP server (tested with 8.12.48 on macOS; the app has `Contents/MacOS/1password-mcp`).
2. **MCP turned on in 1Password:** Settings > Developer > **Integrate with MCP clients**. This links `1password-mcp` into `/usr/local/bin`. On a company account, an admin can turn it off under Policies > Agentic permissions > Local MCP server.
3. **`1password-mcp` on wai's `PATH`.** wai looks the bare name up itself. If it is missing, wai logs `wai: MCP server 1password: 1password-mcp is not on PATH`. To check:
   ```sh
   command -v 1password-mcp    # /usr/local/bin/1password-mcp
   ```
   wai opened from the Dock takes its `PATH` from your login shell, cached from the previous launch. If you turned the setting on while wai was running, restart wai. `/usr/local/bin` is on the usual login-shell `PATH`, but not on macOS's bare default.
4. **1Password open while you use it.** The server talks to the desktop app. If the app is closed, the tools answer `1Password desktop app is not running`, and if it is locked, `1Password is locked`.

To mount local `.env` files you need macOS or Linux; 1Password does not offer them on Windows.

## Install

In wai: Extensions, install from folder, pick this folder, and review the consent:

- `process`: each session's agent starts `1password-mcp`.

Nothing is enabled before you consent.

## Using it

- The first time an agent touches an Environment, 1Password asks you to approve it (Touch ID or your account password). After that it does not ask again until 1Password locks.
- The server can take a few seconds to answer its first request while it connects to the app.
- A mounted `.env` file is a named pipe that 1Password fills on each read. Once you have unlocked it, any process can read it until 1Password locks or you turn the file off. Mounted files are not tracked by Git.
- To run a program with an Environment's values without writing them anywhere, use the 1Password CLI (`op` 2.41 or later): `op run --environment <environment ID> -- <command>`.
