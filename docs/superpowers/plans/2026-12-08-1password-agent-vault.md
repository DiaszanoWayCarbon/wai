# 1Password agent vault Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The agent logs in to dev/staging sites by itself with disposable logins from a 1Password vault that only its service account token reaches, and extensions can declare settings that wai shows and stores.

**Architecture:** wai gains extension-declared settings (API 1.20): parsed from the manifest, non-secret values in `[extensions.settings.<id>]` of the user TOML, secrets in the OS credential store, delivered to the extension only over stdin (`initialize.settings`, `event/settings_changed`), with dynamic select options pushed by the extension (`settings/options`). wai-1password 0.2.0 becomes a Go process that holds the 1Password SDK client and serves a Unix socket in its data folder; its `mcp` mode is the agent's `vault` MCP server and relays each tool call to that socket.

**Tech Stack:** Rust (gpui, gpui-kit 0.9, serde/toml/toml_edit, `keyring` 3 on macOS/Windows), Go 1.23 with `github.com/1password/onepassword-sdk-go`.

**Spec:** `docs/superpowers/specs/2026-12-08-1password-agent-vault-design.md`

## Global Constraints

- Extension API becomes `"1.20"` (origin/development is at 1.19 on 2026-12-08). Before Task 1, run `git fetch origin development && git show origin/development:crates/wai-ext/src/manifest.rs | grep 'pub const API'`; if origin moved past 1.19, take the next free number and use it everywhere this plan says 1.20.
- The token never appears in argv, any environment variable, `settings.toml`, a log line, a toast, an error string sent to the agent, or a test fixture committed with a real value. It travels only over the extension's stdin.
- Secrets: service `wai`, account `<ext-id>/<key>`. No file fallback. Linux has no store in this plan (secret fields disabled, "No credential store on this system").
- Setting keys match `[a-z0-9_]+`, unique per extension; types are exactly `string`, `secret`, `select`.
- An extension receives only the settings it declared, and only while enabled.
- Consent line, exact: `Keeps the settings you enter, secrets included, and gives them to this extension`.
- Agent-facing errors, exact: `No vault: set one in Settings > 1Password or call create_vault`, `The token cannot create vaults`, `wai-1password is not running`.
- Settings notes, exact: `Connected`, `No token yet`, `Invalid token`, `1Password unreachable`.
- Commits: `feat:`/`fix:`/`test:`/`docs:` for wai, `chore:` for anything under `extensions/**`; no scope, no Co-Authored-By. Do not push to `main`, do not release, do not bump `extensions/index.toml`.
- Build this worktree in its own `target/` (never `wai/target`). Never quit or kill the running wai. On macOS, if tests hang, use `-- --test-threads=4`. Run `cargo fmt` before each commit.

## Review Focus

- **Two wai windows, one socket.** Each workspace runs its own wai-1password process; both want `<data>/vault.sock`. Expected: the second leaves a live owner alone and takes over within 5 s once the owner exits, so sessions in either window keep working. Test: `TestSecondServerTakesOverWhenFirstCloses` (Task 7).
- **Stale socket after a crash.** `vault.sock` left behind by a killed process. Expected: the next start removes it and listens. Test: `TestStaleSocketIsReplaced` (Task 7).
- **Token pasted with whitespace or a trailing newline.** Expected: stored trimmed; blank clipboard saves nothing. Test: `clean_secret_trims` (Task 3).
- **find_logins with a port, no scheme, or mixed case** (`localhost:3000`, `Staging.Example.com/login`). Expected: case-insensitive host match; an item URL with a port matches only that port, one without a port matches any. Test: `TestMatchHost` (Task 7).
- **The saved vault no longer exists** (deleted, or the token changed). Expected: the select keeps showing the saved value; tools answer `Vault <id> not found: pick one in Settings > 1Password`, never fall back to another vault. Tests: `dynamic_select_keeps_unknown_value` (Task 5), `TestMissingVaultIsAnError` (Task 7).
- **SDK error text carrying secrets into the note or the agent.** Expected: notes come only from the fixed list; tool errors are fixed sentences plus ids. Test: `TestNoteNeverEchoesError` (Task 7).

---

## File map

| File | Responsibility |
|---|---|
| `crates/wai-ext/src/manifest.rs` | `SettingSpec` & co., parse and validate `contributes.settings`, `API = "1.20"` |
| `crates/wai-ext/src/host.rs` | `initialize.settings`, `ExtHandle::set_settings`, `settings/options` → `ExtEvent::SettingsOptions` |
| `crates/wai-settings/src/lib.rs`, `edit.rs` | `[extensions.settings.<id>]` read and `Change::ExtSetting` write |
| `crates/wai-settings/src/secrets.rs` (new) | `Secrets`: OS credential store, in-memory and missing variants, `clean_secret` |
| `crates/wai/src/ext_host.rs` | assemble per-extension settings, push changes, cache options, `WAI_EXT_DATA` on all process extensions' MCP servers, build `ExtPage`s |
| `crates/wai/src/extensions_view.rs` | consent line, delete secrets on uninstall |
| `crates/wai/src/settings_view.rs` | nav item and page per extension with settings |
| `crates/wai/src/workspace.rs` | route `SettingsEvent::ExtSetting`, pass TOML values to the host on load/reload |
| `docs/extensions.md`, `docs/user-guide.md` | API 1.20 settings, the 1Password section |
| `extensions/wai-1password/*.go`, `go.mod`, `wai-extension.toml`, `README.md` | the Go extension |
| `.github/workflows/ci.yml` | `go vet` / `go test` for wai-1password |

---

### Task 0: S0 spike with a real service account (throwaway, owner action)

**Files:**
- Create (outside the repo, not committed): `/tmp/wai-1p-spike/main.go`, `go.mod`
- Modify: `docs/superpowers/specs/2026-12-08-1password-agent-vault-design.md` (append `## S0 results`)

**Interfaces:**
- Produces: the exact SDK calls (package paths, method names, struct fields for websites, TOTP field and the code read) that Task 7's `sdkVault` uses, recorded in the spec's S0 results.

- [ ] **Step 1: Owner creates the service account.** In 1Password: Developer > Service accounts > "wai agent", **Can create vaults**, no vault access. If the account does not allow service accounts, stop here and report to the owner (the plan depends on it).
- [ ] **Step 2: Write the spike** using `onepassword.NewClient(ctx, onepassword.WithServiceAccountToken(os.Getenv("OP_SERVICE_ACCOUNT_TOKEN")), onepassword.WithIntegrationInfo("wai-1password spike", "v0"))`. It: lists vaults; creates vault `wai-spike`; creates a Login item with username, password, website `https://staging.example.com`, and a TOTP field with secret `JBSWY3DPEHPK3PXP`; lists items of the vault with their websites; gets the item and reads the TOTP field's current code; patches the password; prints only ids, titles, URLs, and `otp ok: <len(code)==6>`. Never print the password, the token or the code.
- [ ] **Step 3: Owner runs it** in their own terminal, so the token never reaches the agent: `read -s OP_SERVICE_ACCOUNT_TOKEN && export OP_SERVICE_ACCOUNT_TOKEN && go run .` in `/tmp/wai-1p-spike`. Expected: every step prints OK. Any failure (no vault create, no TOTP read): stop and report; Task 7's tools change.
- [ ] **Step 4: Record and commit.** Append `## S0 results` to the spec: plan check result, the SDK version, each call used, and anything that differed from the spec.

```bash
git add docs/superpowers/specs/2026-12-08-1password-agent-vault-design.md
git commit -m "docs: record the 1Password SDK spike results"
```

---

### Task 1: Manifest `contributes.settings`

**Files:**
- Modify: `crates/wai-ext/src/manifest.rs` (`API` at :131, `Contributes` at :90, `RawContributes` at :350, assembly at :615-654)
- Test: `crates/wai-ext/tests/manifest.rs` (replace `api_is_1_19` at :657)

**Interfaces:**
- Produces (all `pub`, `#[derive(Debug, Clone, PartialEq)]`, re-exported like `PanelSpec`):
  - `struct SettingSpec { key: String, kind: SettingKind, label: String, description: Option<String> }`
  - `enum SettingKind { String, Secret, Select(SelectOptions) }`
  - `enum SelectOptions { Dynamic, Static(Vec<SettingOption>) }`
  - `struct SettingOption { value: String, label: String }` (also `Serialize, Deserialize`: Task 2 reads it from JSON)
  - `Contributes.settings: Vec<SettingSpec>`
  - `impl Manifest { pub fn dynamic_selects(&self) -> impl Iterator<Item = &str> }`

- [ ] **Step 1: Write the failing tests** in `crates/wai-ext/tests/manifest.rs`, using the existing `parse(t)` helper:
  - `settings_parse`: the spec's two-entry example (token secret, vault dynamic select) → `contributes.settings == vec![SettingSpec { key: "token", kind: SettingKind::Secret, label: "Service account token", description: Some(..) }, SettingSpec { key: "vault", kind: SettingKind::Select(SelectOptions::Dynamic), .. }]`.
  - `settings_static_options`: `options = [{ value = "a", label = "A" }]` → `Select(Static(vec![SettingOption { value: "a", label: "A" }]))`.
  - `settings_bad_key_rejected`: keys `"Token"`, `""`, `"a-b"` → `Err(ManifestError::Parse(m))` with `m` containing `invalid setting key`.
  - `settings_duplicate_key_rejected` → message contains `duplicate setting key "token"`.
  - `settings_unknown_type_rejected`: `type = "number"` → contains `unknown type "number" (expected string, secret or select)`.
  - `settings_options_only_on_select`: a `string` with `options` → contains `options are for select only`; a `select` without options or with `options = []` → contains `a select needs options`; `options = "other"` → contains `options must be "dynamic" or a list of {value, label}`.
  - `api_is_1_20`: `assert_eq!(API, "1.20")`.
- [ ] **Step 2: Run** `cargo test -p wai-ext --test manifest settings_ api_is` → FAIL (types missing).
- [ ] **Step 3: Implement.** `RawSetting { key, #[serde(rename = "type")] kind: String, label, description: Option<String>, options: Option<toml::Value> }` with `deny_unknown_fields`; `RawContributes.settings: Vec<RawSetting>` (`#[serde(default)]`); validate in the assembly step and return `ManifestError::Parse` with the messages above (each prefixed `setting {key:?}: ` except the key checks). No permission needed. Bump `API` to `"1.20"`. Add `settings: Vec::new()` wherever tests build `Contributes` literally only if `..Default::default()` is not already used.
- [ ] **Step 4: Run** `cargo test -p wai-ext` → PASS (all manifest tests, including fixtures).
- [ ] **Step 5: Commit**

```bash
cargo fmt && git add crates/wai-ext && git commit -m "feat: let extensions declare settings in the manifest"
```

---

### Task 2: Settings over the extension protocol

**Files:**
- Modify: `crates/wai-ext/src/host.rs` (`ExtEvent` :50, `Shared` :370, `ExtHandle::spawn` :479, `Ext::new` :601, session loop writing `initialize` ~1150-1272, `Ext::call` :715 next to `"mentions/set"` :829)
- Modify: `crates/wai/src/ext_host.rs:572` (pass `Value::Object(Default::default())` for now; Task 4 fills it)
- Test: `crates/wai-ext/tests/host.rs` (add a `settings` entry to the `installed()` helper at :20: one dynamic select `vault`, one secret `token`)

**Interfaces:**
- Consumes: `SettingOption`, `Manifest::dynamic_selects` (Task 1).
- Produces:
  - `ExtHandle::spawn(installed: &Installed, project: &Path, settings: serde_json::Value) -> (ExtHandle, Receiver<ExtEvent>)`
  - `ExtHandle::set_settings(&self, settings: Value)`: stores the value for every later `initialize` (restarts included) and, while the process runs, sends notification `event/settings_changed` with `{"settings": <value>}`.
  - `ExtEvent::SettingsOptions { key: String, options: Vec<SettingOption>, note: Option<String> }`
  - Ext → host request `settings/options`, params `{key, options: [{value, label}], note?}`, result `null`. No permission.

- [ ] **Step 1: Write the failing tests** (fake ext flags as documented at the top of `wai-fake-ext.rs`):
  - `initialize_carries_settings`: spawn with `json!({"token": "t", "vault": "v"})`; `reported(&rx, "initialize")["params"]["settings"] == json!({"token": "t", "vault": "v"})`.
  - `settings_changed_reaches_running_ext`: after `Ready`, `handle.set_settings(json!({"vault": "w"}))`; `reported(&rx, "event/settings_changed") == json!({"settings": {"vault": "w"}})`.
  - `restart_uses_latest_settings`: `--crash`; after the first `Ready`, `set_settings(json!({"vault": "w"}))`; the next `initialize` report has `settings == {"vault": "w"}`.
  - `settings_options_reaches_host`: `--call settings/options {"key":"vault","options":[{"value":"1","label":"Dev"}],"note":"Connected"}` → an `ExtEvent::SettingsOptions { key: "vault", options: vec![SettingOption { value: "1", label: "Dev" }], note: Some("Connected") }` and the reply has no error.
  - `settings_options_needs_a_dynamic_select`: keys `"token"` and `"nope"` → replies with `error.code == rpc::INVALID_PARAMS`, message `"nope" is not a dynamic select setting` (and the same shape for `token`); also 1001 options → `more than 1000 options`.
- [ ] **Step 2: Run** `cargo test -p wai-ext --test host settings` → FAIL.
- [ ] **Step 3: Implement.** `Shared` gains `settings: Value`; the session loop inserts it into the `initialize` params at each start (`Ext.init` stays built once, without settings). `set_settings` updates `Shared` and sends only when `Shared.child.is_some()`. `Ext` keeps the manifest's dynamic select keys for the `settings/options` check. Never log `initialize` params or a `settings_changed` body.
- [ ] **Step 4: Run** `cargo test -p wai-ext` and `cargo build -p wai` → PASS / builds.
- [ ] **Step 5: Commit**

```bash
cargo fmt && git add crates/wai-ext crates/wai/src/ext_host.rs && git commit -m "feat: send extensions their settings and take their select options"
```

---

### Task 3: Storage — TOML values and the credential store

**Files:**
- Modify: `crates/wai-settings/src/lib.rs:129` (`ExtensionSettings`), `crates/wai-settings/src/edit.rs:8` (`Change`), `:111` (`write_change`)
- Create: `crates/wai-settings/src/secrets.rs`
- Modify: `crates/wai-settings/Cargo.toml`
- Test: the crate's existing edit/load tests, plus a `#[cfg(test)] mod tests` in `secrets.rs`

**Interfaces:**
- Produces:
  - `ExtensionSettings.settings: BTreeMap<String, BTreeMap<String, String>>` (ext id → key → value; `#[serde(default)]`)
  - `Change::ExtSetting { ext: String, key: String, value: Option<String> }`: sets or removes `extensions.settings.<ext>.<key>` in the user layer; removing the last key removes the empty table.
  - `pub struct Secrets` with `pub fn os() -> Self`, `pub fn memory() -> Self`, `pub fn missing() -> Self`, `pub fn available(&self) -> bool`, `pub fn get(&self, ext: &str, key: &str) -> Option<String>`, `pub fn set(&self, ext: &str, key: &str, value: &str) -> Result<(), String>`, `pub fn delete(&self, ext: &str, key: &str) -> Result<(), String>`. `impl gpui::Global` belongs in `crates/wai` (newtype or `impl Global` there), not in this crate.
  - `pub fn clean_secret(value: &str) -> Option<String>`

- [ ] **Step 1: Write the failing tests:**
  - `ext_settings_load`: TOML `[extensions.settings.wai-1password]\nvault = "abc"` → `settings.extensions.settings["wai-1password"]["vault"] == "abc"`.
  - `ext_setting_write_and_remove`: `Change::ExtSetting { ext: "wai-1password", key: "vault", value: Some("abc") }` on an empty file → reloads to `"abc"`; then `value: None` → the file has no `extensions.settings` table left.
  - `memory_secrets_roundtrip`: `set("x", "token", "s")`, `get == Some("s")`, `delete`, `get == None`.
  - `missing_store_refuses`: `Secrets::missing()` → `available() == false`, `set(..)` is `Err`, `get` is `None`.
  - `clean_secret_trims`: `clean_secret(" ops_x\n") == Some("ops_x")`, `clean_secret("  \n") == None`.
  - `#[ignore] keychain_roundtrip` (run by hand in Task 8): `Secrets::os()` set/get/delete on account `wai-test/probe`.
- [ ] **Step 2: Run** `cargo test -p wai-settings` → FAIL.
- [ ] **Step 3: Implement.** `keyring` only as `[target.'cfg(target_os = "macos")'.dependencies] keyring = { version = "3", features = ["apple-native"] }` and the Windows equivalent with `windows-native` (check the current 3.x feature names on docs.rs). `Secrets::os()` on Linux returns `missing()`; on macOS/Windows it probes once (`Entry::new("wai", "wai/probe")`, `get_password`: `Ok` or `NoEntry` → available) and caches each `get` in a `Mutex<HashMap>` that `set`/`delete` update, so the Keychain is read once per key per run.
- [ ] **Step 4: Run** `cargo test -p wai-settings` → PASS.
- [ ] **Step 5: Commit**

```bash
cargo fmt && git add crates/wai-settings Cargo.lock && git commit -m "feat: store extension settings and secrets"
```

---

### Task 4: The host side in wai

**Files:**
- Modify: `crates/wai/src/ext_host.rs` (`mcp_server` :152, `Running` :161, `ExtHost` :181, `own_mcp_servers` :486, `start` :571, `apply` Mentions arm :662)
- Modify: `crates/wai/src/extensions_view.rs` (`consent` :299, `uninstall` :689)
- Modify: `crates/wai/src/workspace.rs` (`start_extensions` ~4036-4043; settings reload where `self.settings = new` ~741)
- Modify: the place wai sets its app globals (set `Secrets::os()`); tests set `Secrets::memory()`
- Test: `crates/wai/src/ext_host.rs` and `extensions_view.rs` test modules

**Interfaces:**
- Consumes: Tasks 1–3.
- Produces:
  - `ExtHost::set_ext_settings(&mut self, values: BTreeMap<String, BTreeMap<String, String>>, cx: &mut Context<Self>)`: stores the values; for each running extension, recomputes its settings and calls `handle.set_settings` only when they differ from the last sent (kept in `Running.settings: Value`).
  - `fn settings_of(i: &Installed, values: &BTreeMap<String, BTreeMap<String, String>>, secrets: &Secrets) -> Value`: only declared keys; string/select from `values`, secret from `secrets`; unset or empty keys absent. Used by `start` too.
  - `Running.options: HashMap<String, (Vec<SettingOption>, Option<String>)>`, set from `ExtEvent::SettingsOptions` the way the `Mentions` arm does (live status, `cx.notify()` on change).
  - In `crates/wai/src/settings_view.rs` (data only; Task 5 draws them): `pub struct ExtPage { pub id: ExtId, pub name: String, pub icon: Option<String>, pub dir: PathBuf, pub fields: Vec<ExtField>, pub store: bool }` and `pub struct ExtField { pub spec: SettingSpec, pub value: Option<String>, pub saved: bool, pub options: Option<(Vec<SettingOption>, Option<String>)> }`. A secret's value is never in `ExtField`: only `saved`.
  - `ExtHost::setting_pages(&self, secrets: &Secrets) -> Vec<ExtPage>`: one per enabled extension that declares settings, in `sync` order.
  - `mcp_server(i, m)` adds `("WAI_EXT_DATA", <data dir>)` whenever `i.manifest.process.is_some()`; `own_mcp_servers` then adds only `WAI_EXT_INSTANCE`.

- [ ] **Step 1: Write the failing tests:**
  - `process_extension_mcp_servers_get_data_dir`: an enabled extension with `[process]` and a non-`own_sessions` server, not running → `mcp_servers()` env contains `("WAI_EXT_DATA", <its data>)`; an MCP-only extension (no process) → no `WAI_EXT_DATA`. Keep the existing `own_sessions` env assert (~:1426) passing.
  - `settings_of_takes_declared_keys_only`: values `{vault: "v", x: "y"}`, `Secrets::memory()` with `token = "t"` → `json!({"vault": "v", "token": "t"})`; with no token stored → `json!({"vault": "v"})`.
  - `options_cached_from_extension`: apply `ExtEvent::SettingsOptions` → `setting_pages` shows them on the `vault` field.
  - `consent_says_settings` (extensions_view, like `consent_says`): a manifest with settings → the dialog contains the consent line from Global Constraints; without settings → it does not.
  - `uninstall_forgets_secrets`: `Secrets::memory()` holds `wai-1password/token`; uninstall → `get == None`.
- [ ] **Step 2: Run** `cargo test -p wai ext_host:: extensions_view::consent extensions_view::uninstall` → FAIL.
- [ ] **Step 3: Implement.** `start` spawns with `settings_of(...)`. The workspace calls `set_ext_settings(self.settings.extensions.settings.clone(), cx)` in `start_extensions` before `sync`, and again after each settings reload. Uninstall reads the manifest before `store.uninstall` and deletes each declared secret.
- [ ] **Step 4: Run** `cargo test -p wai` (macOS: `-- --test-threads=4` if it hangs) and `cargo clippy --workspace --all-targets -- -D warnings` → PASS.
- [ ] **Step 5: Commit**

```bash
cargo fmt && git add crates/wai && git commit -m "feat: give running extensions their settings and data folder"
```

---

### Task 5: The Settings page per extension

**Files:**
- Modify: `crates/wai/src/settings_view.rs` (`Section` :37, NAV :194, `SettingsData` :457, `SettingsEvent` :475, `SettingsView` :593, `page` :1548, `nav_item` :1667, nav render ~1760-1800)
- Modify: `crates/wai/src/workspace.rs` (`settings_data` :3717, `SettingsEvent` handling ~3858)
- Test: `crates/wai/src/settings_view.rs` test module (same style as `rows_list_builtins_and_user_agents`)

**Interfaces:**
- Consumes: `ExtPage`, `ExtField`, `ExtHost::setting_pages`, `set_ext_settings` (Task 4), `Secrets`, `clean_secret`, `Change::ExtSetting` (Task 3).
- Produces:
  - `SettingsData.ext_pages: Vec<ExtPage>`; `SettingsView.ext_page: Option<ExtId>` (shown instead of `section` when set).
  - `SettingsEvent::ExtSetting { ext: ExtId, key: String, value: Option<String> }`

UI decisions:
- Nav: one item per page, right after the Extensions item, with the extension's icon (same resolution the Extensions view uses: `svg_icon` or Lucide name) and name. Disabled or uninstalled extensions have no page.
- `string`: `Input`, saved on Enter or blur (as the Shell field).
- `select`: `Select` over the static options, or the pushed ones; the saved value is listed even when missing from the options. With no options yet, the select lists the saved value only and the note reads `Not available`. Otherwise the note under the field is the pushed `note`.
- `secret`: gpui-kit has no masked input, so the value is never typed on screen. Unsaved: a **Paste from clipboard** button (reads the clipboard, `clean_secret`, emits `ExtSetting`). Saved: `••••••••` with **Replace** (same as paste) and **Clear** (emits `value: None`). `store == false`: buttons disabled, description `No credential store on this system`.
- Workspace: secret keys go to `Secrets::set`/`delete` (a failure shows a fail toast without the value); other keys go to `write_setting(Change::ExtSetting { .. })`. Then `set_ext_settings(..)` and `sync_settings_view`.

- [ ] **Step 1: Write the failing tests:**
  - `ext_page_listed_after_extensions`: data with one `ExtPage` named `1Password` → the nav item labels read `…, "Extensions", "1Password", …`; a page list without it → no such item.
  - `secret_field_shows_mask_only`: `saved: true` → the page text contains `••••••••`, `Replace`, `Clear`; clicking Clear emits `SettingsEvent::ExtSetting { key: "token", value: None, .. }`.
  - `paste_saves_trimmed_secret` (workspace-level, `Secrets::memory()`): clipboard `" ops_x\n"`, click Paste → `Secrets.get("wai-1password", "token") == Some("ops_x")` and the TOML file has no `token` key.
  - `dynamic_select_keeps_unknown_value`: value `"v9"`, options `[{"1","Dev"}]`, note `Some("Connected")` → the select shows `v9`, the note `Connected`; options `None` → note `Not available`.
  - `no_store_disables_secret`: `store: false` → `No credential store on this system`, Paste disabled.
  - `select_change_reaches_extension` (workspace-level): choosing `1` writes `[extensions.settings.wai-1password] vault = "1"` and the host's last `set_ext_settings` values carry it (record calls under `#[cfg(test)]` like `ExtHost.sent`).
- [ ] **Step 2: Run** `cargo test -p wai settings_view::` → FAIL.
- [ ] **Step 3: Implement** as above.
- [ ] **Step 4: Run** `cargo test -p wai` and clippy → PASS.
- [ ] **Step 5: Commit**

```bash
cargo fmt && git add crates/wai && git commit -m "feat: show extension settings in Settings"
```

---

### Task 6: Document API 1.20

**Files:**
- Modify: `docs/extensions.md` (## The manifest, ### Host → extension :159, ### Extension → host :183, ## Installing and consent :99, ## Security model :596), `docs/user-guide.md`

- [ ] **Step 1:** Document `[[contributes.settings]]` (fields, key rule, types, options, the errors from Task 1), `initialize.settings`, `event/settings_changed`, `settings/options` (ext → host, after `initialize` and after each `settings_changed`, only for dynamic selects, at most 1000 options), where values and secrets live, the consent line, `WAI_EXT_DATA` on every MCP server of a process extension, and "API 1.20". Security model: secrets reach only the declaring, enabled extension, over stdin only. User guide: Settings > <extension> page.
- [ ] **Step 2: Commit**

```bash
git add docs && git commit -m "docs: document extension settings (API 1.20)"
```

---

### Task 7: wai-1password 0.2.0 (Go)

**Files** (all in `extensions/wai-1password/`):
- Create: `go.mod` (module `wai-1password`, go 1.23, SDK version from Task 0), `main.go` (protocol loop, settings, `mcp` mode switch), `vault.go` (`Vaults` interface, `sdkVault`, `notes`), `tools.go` (tool logic, host matching), `sock.go` (socket server with takeover, per-call client), `mcp.go` (stdio MCP server: copy wai-familiar's `runMCP`/`object` shape; each extension is its own module)
- Create tests: `tools_test.go`, `sock_test.go`, `main_test.go`
- Modify: `wai-extension.toml`, `README.md`, `.github/workflows/ci.yml` (add `go vet ./... && go test ./...` for `extensions/wai-1password`, unix-only like wai-escritorio)

**Interfaces:**
- Consumes: the wire protocol from Tasks 2 and 4 (`initialize.settings`, `event/settings_changed`, `settings/options`, `WAI_EXT_DATA`).
- Produces:
  - `type Vaults interface { List(ctx) ([]VaultInfo, error); Create(ctx, name string) (VaultInfo, error); Logins(ctx, vault string) ([]Login, error); Get(ctx, vault, id string) (Login, error); Save(ctx, vault string, l Login) (string, error) }`; `sdkVault` (real) and `fakeVault` (tests).
  - `type Login struct { ID, Title, Username, Password, OneTimeCode, TOTPSecret string; URLs []string }`
  - `func matchHost(query, itemURL string) bool`
  - `func note(err error, hasToken bool) string`: one of the four exact notes.
  - Relay wire: one JSON line `{"tool": string, "args": object}` → one JSON line `{"result": any}` or `{"error": string}`.
  - Manifest: `version = "0.2.0"`, `permissions = ["process", "network"]`, `api = "1.20"`, `[process] command = "bin/wai-1password"`, the two settings from the spec, a new `[[contributes.mcp_servers]] name = "vault" command = "bin/wai-1password" args = ["mcp"]`; the `1password` server and `[requires]` unchanged.

Decisions:
- Socket: both sides `chdir` into `WAI_EXT_DATA` and use the relative name `vault.sock`, because macOS caps socket paths at 104 bytes. Listener mode 0600. At start: if dialing `vault.sock` succeeds, another live process owns it, so retry every 5 s; otherwise remove the file and listen. Closing removes the file only if it still owns it.
- Vault in use: the `vault` setting. When empty and `List` returns exactly one vault, use it. Empty with zero or several vaults → `No vault: set one in Settings > 1Password or call create_vault`. Set but not in `List` → `Vault <id> not found: pick one in Settings > 1Password`.
- `find_logins`: filter `Logins` by `matchHost`, sort by title, return `id, title, username, urls`. `matchHost`: parse both (prefix `https://` when there is no scheme), lowercase hosts, the item host equals the query host or is a parent of it (`a.b.com` matches item `b.com`). An item URL with a port matches only that port. `// ponytail: no url = every login, one Get per item if the SDK overview lacks usernames; cache if S4 hits rate limits.`
- `save_login` with `id`: only the given fields change. `create_vault`: a permission error from the SDK → `The token cannot create vaults`. It becomes the vault in use only when no vault is set and it is the only one.
- After `initialize` and after each `event/settings_changed`: rebuild the client from `token` (none when empty), then call `settings/options` for `vault` with `List`'s vaults and `note(err, token != "")`. All SDK errors map to the fixed notes; tool errors are fixed sentences plus ids, never `err.Error()` text from the SDK.

- [ ] **Step 1: Write the failing tests:**
  - `TestMatchHost` (table): `("https://staging.example.com/login", "https://staging.example.com")` true; `("Staging.Example.com/login", "https://staging.example.com")` true; `("app.staging.example.com", "https://staging.example.com")` true; `("example.com", "https://staging.example.com")` false; `("localhost:3000", "http://localhost:3000")` true; `("localhost:4000", "http://localhost:3000")` false; `("localhost:4000", "http://localhost")` true.
  - `TestFindLoginsSortedByTitle`, `TestFindLoginsWithoutURLListsAll`, `TestGetLoginReturnsCode`, `TestSaveLoginPatchesOnlyGivenFields`, `TestCreateVaultWithoutPermission` (→ `The token cannot create vaults`), `TestNoVault` (zero and two vaults → the exact sentence), `TestSingleVaultIsUsed`, `TestMissingVaultIsAnError` (→ `Vault v9 not found: pick one in Settings > 1Password`), all against `fakeVault`.
  - `TestNoteNeverEchoesError`: `note(errors.New("ops_secret_token_text"), true)` is one of the four notes and does not contain `ops_`; `note(nil, false) == "No token yet"`.
  - `TestRelayRoundtrip`: a server in `t.TempDir()` with `fakeVault`; the client's `find_logins` returns the fake's logins; with no server → `wai-1password is not running`.
  - `TestStaleSocketIsReplaced`: create a plain file `vault.sock`, then start → a call works.
  - `TestSecondServerTakesOverWhenFirstCloses`: server A listening, start B (does not take over, A still answers); close A → within 6 s a call is answered by B.
  - `TestInitializeAndOptions` (main_test, piping JSON-RPC lines like wai-familiar's tests): `initialize` with `settings: {}` → answers, then sends `settings/options` with `key: "vault"`, empty options, `note: "No token yet"`.
  - `TestSocketMode0600` (unix): the socket file's mode is `0600`.
- [ ] **Step 2: Run** `cd extensions/wai-1password && go test ./...` → FAIL.
- [ ] **Step 3: Implement** per the decisions. `sdkVault` uses exactly the calls recorded in Task 0.
- [ ] **Step 4: Run** `go vet ./... && go test ./...` → PASS. Then `go build -o bin/wai-1password .` and check `wai-index-check` (or the existing manifest check) accepts `wai-extension.toml`.
- [ ] **Step 5: README:** the three-step owner setup from the spec's §3, the tools, the accepted exposure (the agent's shell reaches the socket and the stored token; both reach only the granted vault).
- [ ] **Step 6: Commit**

```bash
git add extensions/wai-1password .github/workflows/ci.yml && git commit -m "chore: give the agent its own 1Password vault (wai-1password 0.2.0)"
```

---

### Task 8: End to end on this Mac (S4)

**Files:** none committed, except fixes found here (each in its own `fix:`/`chore:` commit).

- [ ] **Step 1: Keychain check:** `cargo test -p wai-settings -- --ignored keychain_roundtrip` → PASS (macOS may prompt once).
- [ ] **Step 2: Build in the background** in this worktree: `export PATH="$HOME/.cargo/bin:$PATH"; CI=true cargo packager --release`; check `plutil -extract CFBundleShortVersionString raw target/release/wai.app/Contents/Info.plist`.
- [ ] **Step 3: Install** per CLAUDE.md (`rsync -a --delete target/release/wai.app/ ~/Applications/wai.app/`); confirm the inode changed and the running wai is alive. Never kill it; the owner restarts.
- [ ] **Step 4: Install the local extension** (`go build -o bin/wai-1password .`, install it from the folder as wai's docs describe for local extensions) and check the consent dialog shows the settings line.
- [ ] **Step 5: Owner:** Settings > 1Password → Paste the token. Expected: note `Connected`. Agent: `create_vault` "wai agent dev", then the select lists it.
- [ ] **Step 6: Agent flow:** `save_login` for a staging site's disposable account, open the site in the session browser, `find_logins` by its URL, `get_login`, fill and submit with the browser tools; logged in. Also check `ps -ax -o args | grep -c ops_` finds nothing and `grep -r ops_ ~/.config/wai` (or wai's settings dir) finds nothing.
- [ ] **Step 7:** Note any Keychain prompt after the reinstall (unsigned build changes the code identity) in the handoff; `cargo clean` at the end.

---

## Self-review notes

- Spec coverage: manifest (T1), storage (T3), page (T5), protocol (T2), consent and uninstall (T4), no store (T3/T5), older wai (existing `TooOld`, T1 bumps API), `WAI_EXT_DATA` (T4), extension process/socket/tools/errors/notes (T7), owner setup (T7 README), S0 (T0), S4 (T8).
- Deviations from the first draft of the spec, already written into it: `settings/options` is pushed by the extension (host → extension request answers are ignored by `host.rs` today); secrets are pasted from the clipboard (gpui-kit has no masked input); Linux has no credential store yet.
