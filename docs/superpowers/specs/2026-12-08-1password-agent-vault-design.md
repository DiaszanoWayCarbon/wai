# 1Password agent vault — design

Date: 2026-12-08. Status: approved by the owner on 2026-12-08; plan in `docs/superpowers/plans/2026-12-08-1password-agent-vault.md`.

## Intent

The agent must log in to dev/staging sites in a session's browser on its own, without the owner stepping in. The credentials it uses are disposable (dev/staging, never production), so the agent may see them. What must hold is the boundary: the agent reaches **only** a vault meant for it, never the owner's other vaults.

Today wai-1password (0.1.0) is manifest-only: it contributes 1Password's Environments MCP server, which never returns secret values and cannot read vault items. It cannot do this.

## Goals

- The agent finds a login for the page it is on (by domain), reads its username, password and current one-time code, and types them with the browser tools it already has.
- The agent saves new disposable logins (accounts it creates on staging) and can create its own vault.
- Installing wai-1password adds a **1Password** item to Settings, where the owner sets the access token and picks the vault the agent uses.
- Extensions in general can declare settings that wai shows and stores (the VS Code `contributes.configuration` / Zed extension-settings model), so this is not a one-off.

## Non-goals

- Filling forms without the agent seeing the values (the "blind fill" through the CDP proxy's hold). Dropped: the vault is disposable by definition.
- A 1Password browser extension inside wai's browser (CEF off-screen rendering runs Alloy style, which has no Chrome extension support).
- Persisting browser logins across restarts (the owner is fine re-logging in).
- Changes to the Environments MCP server the extension already contributes.

## Anti-goals (failure even if it works)

- The agent can reach any vault other than the ones its token was granted (the owner's Private vault above all).
- The access token appears in a process's argv, an environment variable of the agent, `settings.toml`, a log, or a transcript.
- Scoping that wai alone enforces. The agent has a shell: anything wai filters, the agent can bypass by calling 1Password itself. The scope must be enforced by 1Password.

## Constraints and facts

- **Service accounts** are 1Password's scoped tokens: vault access and permissions are chosen at creation and cannot be changed later; they can never be granted the Personal/Private/Employee vault or the default Shared vault; they can create vaults only when given that permission. Rate limits apply. ([docs](https://developer.1password.com/docs/service-accounts/), [manage](https://developer.1password.com/docs/service-accounts/manage-service-accounts/))
- Which 1Password plans allow service accounts is not confirmed; on a company account an admin may have to allow them. **Verify in S0.**
- 1Password's Go SDK (`github.com/1password/onepassword-sdk-go`) authenticates with a service account token, so no `op` CLI install is needed. Vault create/list, item list/get/create and one-time codes must be **verified in S0**.
- Extensions only ship `[process].command`'s Go build plus the manifest (see wai-1password-shipped notes); an MCP server must be that same binary with an argument, as wai-familiar does (`bin/wai-familiar mcp`).
- MCP server definitions reach the agent on the agent CLI's command line (`claude --mcp-config {...env...}` is visible in `ps`). So nothing secret may go into an MCP server's `env` or `args`.
- Today only `own_sessions` MCP servers get `WAI_EXT_DATA` and `WAI_EXT_INSTANCE` (`crates/wai/src/ext_host.rs:486`).
- Settings live in layered TOML (`crates/wai-settings`); the Settings page has a static `Section` enum (`crates/wai/src/settings_view.rs:37`).

## Approaches

| | Approach | Trade-off |
|---|---|---|
| **A (chosen)** | wai-1password becomes a Go extension using the SDK with a service account token; wai gains generic extension-declared settings; Settings shows a section per extension that declares some | New extension API (1.20) to design and document; every later extension gets settings for free; no `op` install |
| B | wai core draws a hard-coded 1Password section when the extension is installed and shells out to `op` with the token | Less API work, but couples the core to one extension and needs the `op` CLI installed |
| Dropped | `op` CLI with desktop-app integration, vault filter in wai | The agent's shell can run `op` against any vault; only a Touch ID prompt stands in the way |

Owner picked A on 2026-12-08.

## Design

### 1. Extension settings (wai, API 1.20)

**Manifest.** A new `contributes.settings` array:

```toml
[[contributes.settings]]
key = "token"
type = "secret"            # string | secret | select
label = "Service account token"
description = "From 1Password > Developer > Service accounts. Only the vaults it was granted are reachable."

[[contributes.settings]]
key = "vault"
type = "select"
label = "Agent vault"
description = "The vault the agent reads and writes."
options = "dynamic"        # or a static array of {value, label}
```

`key` is `[a-z0-9_]+`, unique per extension. An unknown `type` is an invalid manifest. Needs no permission.

**Storage.**
- `string` and `select` values: the user settings layer, under `[extensions.settings.<ext-id>]`.
- `secret` values: the OS credential store (Keychain on macOS, Credential Manager on Windows), service `wai`, account `<ext-id>/<key>`. Never in `settings.toml`. Uninstalling the extension deletes them.

**Settings page.** One nav item per enabled extension that declares settings, under Extensions, titled with the extension's name and icon. Fields render with the existing Settings controls. A secret is never typed or shown on screen (gpui-kit has no masked input): it is saved with **Paste from clipboard**, then shows as `••••••••` with Replace (paste again) and Clear.

**Protocol.**

| Message | Direction | Shape |
|---|---|---|
| `initialize` | host → ext | gains `settings: {key: value}` (secrets included, as strings; unset keys absent) |
| `event/settings_changed` | host → ext, notification | `{settings: {...}}`, the full set, after any change |
| `settings/options` | ext → host, request | `{key, options: [{value, label}], note?: string}` → `null`. Only for `options = "dynamic"` selects, at most 1000 options; the extension sends it after `initialize` and after each `event/settings_changed`. `note` is one line shown under the field (status or error). Until it arrives, the select shows its current value only, with "Not available". (Pushed by the extension because wai ignores the answers to its own requests today, as with `mentions/set`.) |

Secrets travel only over the extension's stdin pipe, never argv or env.

- An extension receives only the settings it declared, and only while it is enabled (it has the owner's consent). The consent dialog adds a line when the manifest declares settings: *Keeps the settings you enter, secrets included, and gives them to this extension*.
- A change made while the extension is not running is saved and reaches it in the next `initialize`; `event/settings_changed` is sent only to a running process.
- No credential store available (Linux for now: wai uses Keychain on macOS and Credential Manager on Windows only): `secret` fields are disabled with "No credential store on this system". No file fallback.
- An older wai refuses the 1.20 manifest with the existing "needs a newer wai" message; nothing more is needed in the index.

**MCP servers.** Every MCP server of an extension with `[process]` gets `WAI_EXT_DATA` (today only `own_sessions` ones do), whether or not the process is running when the session starts, so it can find its process through a stable path in that folder.

### 2. wai-1password 0.2.0 (Go)

- `[process] command = "bin/wai-1password"`; permissions `["process", "network"]`; `api = "1.20"`.
- Keeps the existing `1password` (Environments) MCP server and its `[requires]` unchanged.
- **The process** holds the only SDK client, built from the `token` setting; rebuilt on `event/settings_changed`. It starts fine without a token (no client) and answers `settings/options` for `vault` with the vaults the token sees; `note` says "Connected", "No token yet" or the error ("Invalid token", "1Password unreachable"). It listens on a stable socket, `<data>/vault.sock` (mode 0600), so sessions opened before a restart still find it.
- **Vault in use:** the `vault` setting; when it is empty and the token sees exactly one vault, that one.
- **The MCP server** `bin/wai-1password mcp` (name `vault`, on every session) speaks MCP on stdio and relays each tool call to the process over the socket, connecting per call. It never holds the token. If the process is not running: tool error "wai-1password is not running".
- **Accepted exposure.** The agent's shell can reach the socket, and the credential-store entry is readable by the same user. Both are accepted: whatever they reach is the granted vault, which is disposable by definition. No socket auth, no store ACL beyond the OS default.

**Tools (agent-facing):**

| Tool | Input | Output |
|---|---|---|
| `find_logins` | `url` (or domain), optional | Logins in the vault whose website host equals the URL's host or is a parent of it: `id`, `title`, `username`, `urls`. Without `url`, all logins |
| `get_login` | `id` | `username`, `password`, `one_time_code` (current, if the item has one), `urls` |
| `save_login` | `title`, `url`, `username`, `password`, optional `totp_secret`, optional `id` | Creates the item in the vault, or updates it when `id` is given. Returns `id` |
| `create_vault` | `name` | Creates the vault (needs the token's "create vaults" permission). Returns its id. Becomes the vault in use when no vault is set and it is the only one |

`save_login` with `id` patches the fields given and leaves the rest. `find_logins` sorts by title. No audit log in wai: 1Password's own service-account activity log covers it.

Errors are plain sentences the agent can act on: "No vault: set one in Settings > 1Password or call create_vault", "The token cannot create vaults".

### 3. Owner setup (README and the Settings description)

1. In 1Password, Developer > Service accounts: create "wai agent" with **Can create vaults** and no vault access (or access to an existing staging vault only).
2. Paste the token in wai Settings > 1Password.
3. Ask the agent to create its vault, or pick the existing one in **Agent vault**.

## Slices

- **S0 spike (throwaway):** a Go program with the SDK and a real service account: list vaults, create a vault, create/list/get a login with a website and a TOTP, read the current code. Confirms the plan question and the SDK calls. Stop and report if any fails.
- **S1** wai: `contributes.settings` parsing, storage (TOML + credential store), `initialize.settings`, `event/settings_changed`, `settings/options`, instance env on all extension MCP servers. Docs in `docs/extensions.md`. Tests with `wai-fake-ext`.
- **S2** wai: the Settings section per extension.
- **S3** wai-1password 0.2.0: process, socket relay, MCP tools, README. Go tests against a fake vault client.
- **S4** end to end on this Mac: the agent logs in to a staging site from the vault.

## Left to the builder

Decided in the plan: `keyring` 3 on macOS/Windows, none on Linux; the socket is `vault.sock` opened relative to the data folder (macOS caps socket paths at 104 bytes; Go's AF_UNIX also works on Windows 10+), and a second process leaves a live owner alone and takes over once it exits; the Settings view keeps its `Section` enum and adds an optional extension page; the Go MCP server copies wai-familiar's `mcp.go`.

Still open: caching vault/item lists in the process (rate limits) — only if S4 shows it is needed.

## S0 results

Static check on 2026-12-08 (the live run with a real token is pending: the owner runs `/tmp/wai-1p-spike/spike` with `OP_SERVICE_ACCOUNT_TOKEN` set in their own terminal; it prints only ids, titles, URLs and `otp ok`).

- SDK `github.com/1password/onepassword-sdk-go` v0.5.0. Service accounts need no cgo (cgo only for desktop-app integration). The binary is ~29 MB (the SDK embeds its core).
- Client: `onepassword.NewClient(ctx, WithServiceAccountToken(t), WithIntegrationInfo(name, version))`; `client.Vaults()`, `client.Items()`.
- Vaults: `List(ctx) ([]VaultOverview{ID, Title})`, `Create(ctx, VaultCreateParams{Title}) (Vault, error)`.
- Items: `List(ctx, vaultID) ([]ItemOverview{ID, Title, Category, Websites})` (no username: one `Get` per item), `Get(ctx, vaultID, itemID) (Item, error)`, `Create(ctx, ItemCreateParams{Category: ItemCategoryLogin, VaultID, Title, Fields, Websites})`, `Put(ctx, Item)` (update a fetched item).
- Login fields: `{ID: "username", FieldType: Text}`, `{ID: "password", FieldType: Concealed}`, TOTP `{FieldType: Totp, Value: <secret or otpauth URI>}`; the current code is `field.Details.OTP().Code`. Websites: `Website{URL, Label, AutofillBehavior}`.
- Errors: `*RateLimitExceededError`, `*AuthExpiredError`; other failures (invalid token, network) are plain errors.
