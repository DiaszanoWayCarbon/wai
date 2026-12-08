# wai-1password

Gives your agents two things:

- **A vault of their own** (`vault` MCP server): logins for dev and staging sites that the agent reads and writes itself, so it can sign in without asking you. See [The agent's vault](#the-agents-vault).
- **[1Password Environments](https://www.1password.dev/environments/)** (`1password` MCP server): the names of your secrets, never their values. See below.

## Environments

The manifest contributes the [1Password Environments MCP server](https://www.1password.dev/environments/mcp-server), which ships inside the 1Password desktop app, to every session wai starts:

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

In wai: Extensions > **Available** > **1Password** > **Install**, and review the consent. To install your own build instead, run `go build -o bin/wai-1password .` in this folder, then Extensions > ⋯ > **Install from folder…** and pick it. The consent lists:

- `process`: wai runs `bin/wai-1password`, and each session's agent starts `1password-mcp` and `bin/wai-1password mcp`.
- `network`: the program talks to 1Password's servers.
- Keeps the settings you enter, secrets included, and gives them to this extension.

Nothing is enabled before you consent.

## Using it

- The first time an agent touches an Environment, 1Password asks you to approve it (Touch ID or your account password). After that it does not ask again until 1Password locks.
- The server can take a few seconds to answer its first request while it connects to the app.
- A mounted `.env` file is a named pipe that 1Password fills on each read. Once you have unlocked it, any process can read it until 1Password locks or you turn the file off. Mounted files are not tracked by Git.
- To run a program with an Environment's values without writing them anywhere, use the 1Password CLI (`op` 2.41 or later): `op run --environment <environment ID> -- <command>`.

## The agent's vault

The agent gets a 1Password vault that holds only disposable credentials: dev and staging logins, never production. It reads passwords and one-time codes from it, and saves the logins it creates. It reaches that vault through a 1Password [service account](https://developer.1password.com/docs/service-accounts/), so it never sees your other vaults.

### Setup

You need wai 0.42.0 or later.

#### 1. Create a service account

A service account is a key inside your own 1Password account, a personal one included when your plan offers service accounts. It reaches only the vaults you grant it. Your own sign-in would hand the extension your whole account, so wai does not take it.

The desktop app cannot create one: use 1Password.com or the 1Password CLI. Either way the token is shown once, and the service account's permissions cannot change later (to change them, revoke it and create another).

**On 1Password.com:**

1. Sign in, then Developer > Directory > **Other** (under Infrastructure Secrets Management) > **Create a Service Account**.
2. Name it `wai agent`, turn on **Can create vaults**, and grant no vault (or only an existing staging vault).
3. **Create Account**, then copy the token.

If 1Password.com shows no Developer section or no service accounts, your plan does not offer them.

**With the 1Password CLI (macOS):**

1. Install the CLI:
   ```sh
   brew install 1password-cli
   ```
2. In the 1Password app, Settings > Developer: turn on **Integrate with 1Password CLI**, so `op` signs in as you (Touch ID).
3. Create the service account, its token going straight to the clipboard without being printed:
   ```sh
   op service-account create "wai agent" --can-create-vaults --raw | pbcopy
   ```

Run it in a plain terminal, never in an agent's session: the agent reads its terminal's output, and the token would reach the model.

**To give it a vault you already have** (a dev vault, say), grant it when you create the service account: its vault access cannot be added later. On 1Password.com, pick the vault in step 2; with the CLI, add `--vault`:

```sh
op service-account create "wai agent" --can-create-vaults --vault "Dev:read_items,write_items" --raw | pbcopy
```

1Password does not let a service account into your built-in Personal, Private or Employee vault, or the default Shared vault. The agent reads every login in the vaults it gets, so they must hold only disposable credentials. To swap an existing service account for a new one, paste the new token with **Replace**, then revoke the old one on 1Password.com (Developer > Directory, then the service account).

#### 2. Paste the token

In wai, Settings > 1Password > **Paste from clipboard**. wai keeps the token in the system's credential store (Keychain on macOS, Credential Manager on Windows; Linux has none, so the field is disabled there). Then copy something else, so the token does not stay on the clipboard.

The note under **Agent vault** says `Connected`, `No token yet`, `Invalid token` or `1Password unreachable`.

#### 3. Give the agent its vault

Start a new session: one started before the extension was enabled does not have the `vault` tools. Ask the agent to create its vault (for example "create your 1Password vault, named wai agent"; it then shows up under **Agent vault**), or pick an existing vault in **Agent vault**. When **Agent vault** is empty and the token sees exactly one vault, the agent uses that one, so a token that sees no other vault needs nothing more.

#### 4. Check

With the agent using the vault, this prints nothing (the token is in no command line):

```sh
ps aux | grep '[o]ps_'
```

### Tools

| Tool | Input | Output |
|---|---|---|
| `find_logins` | `url` (or a domain), optional | The logins whose website is that host or a parent of it (`app.staging.example.com` finds `staging.example.com`), sorted by title: `id`, `title`, `username`, `urls`. Without `url`, all of them. No passwords |
| `get_login` | `id` | `username`, `password`, `urls`, and `one_time_code` (the current code) when the login has one |
| `save_login` | `title`, `url`, `username`, `password`, `totp_secret`, `id` | Creates a login (`title` required), or with `id` changes only the fields given. Returns its `id` |
| `create_vault` | `name` | Creates a vault (the token needs **Can create vaults**). Returns its `id` |

Errors are sentences the agent can act on, such as `No vault: set one in Settings > 1Password or call create_vault`, `The token cannot create vaults` or `wai-1password is not running`. They never carry 1Password's own error text. 1Password's service-account activity log records what the agent did.

### How it works, and what it exposes

- The token reaches only `bin/wai-1password`, the extension's process, over its stdin. It is never in a command line, an environment variable, `settings.toml` or a log.
- The process holds the only 1Password client. The `vault` MCP server, started in each session, relays every tool call to it over `vault.sock` in the extension's data folder (mode 0600). If the process is not running, the tools answer `wai-1password is not running`.
- **Accepted exposure:** the agent's shell can reach that socket, and the credential-store entry is readable by your user. Both reach only the vaults the service account was granted, which hold only disposable credentials. That is why the vault must never hold a production password.
