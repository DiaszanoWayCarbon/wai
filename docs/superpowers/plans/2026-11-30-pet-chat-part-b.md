# Pet chat, part B: the pet's wai tools over MCP — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The pet's background session gets wai tools: it can list, read, open, prompt, show and cancel wai sessions, and read the user's PRs. No session the user starts gets those tools.

**Architecture:**
- wai (extension API 1.15) gets a new manifest flag, `contributes.mcp_servers` `own_sessions = true`.
  - Such a server goes only to sessions its extension opened with `sessions/open`.
  - Its env gets `WAI_EXT_DATA` and the new `WAI_EXT_INSTANCE`, the same values the extension's running process has.
- wai-bichinho 0.8.0 contributes its own binary in `mcp` mode as that server.
  - Each tool call goes over TCP on `127.0.0.1` to the running pet process, which makes the host call.
  - The port and a random token are in `<data>/mcp-<instance>.json`, readable only by the user.

**Tech Stack:** Rust (wai, wai-ext), Go 1.22, stdlib only (wai-bichinho).

**Spec:** `docs/superpowers/specs/2026-11-26-pet-chat-design.md`, section "Design: part B". Part A shipped in wai v0.29.0 and wai-bichinho 0.7.0.

## Global Constraints

- Work in the worktree `.claude/worktrees/pet-tools`, branch `feat/pet-tools`, made from `development`. Build in its own `target/`: never set `CARGO_TARGET_DIR` to `wai/target`.
- `cargo test -p wai` needs `cargo build --workspace --bins` first, because the fake agent and fake extension are binaries.
- Commit messages:
  - wai and wai-ext changes use `feat:`/`fix:`.
  - Extension changes (`extensions/**`) use `chore:`.
  - Plans use `docs:`.
  - No scope, no `Co-Authored-By` line.
- API values: `wai_ext::API = "1.15"`; the pet's manifest has `api = "1.15"` and `version = "0.8.0"`. The escritorio took 1.14. Before merging, check `crates/wai-ext/src/manifest.rs` on `origin/development`: if another session took 1.15, use the next number everywhere.
- Env names: `WAI_EXT_DATA` (exists today) and `WAI_EXT_INSTANCE` (new).
- The pet's MCP server: `name = "bichinho"`, `command = "bin/wai-bichinho"`, `args = ["mcp"]`, `own_sessions = true`.
- Tools, exactly: `list_sessions`, `read_session`, `open_session`, `prompt_session`, `show_session`, `cancel_session`, `my_prs`. None of them answers a permission or a question (spec anti-goal).
- The bridge listens on `127.0.0.1` only. The file is `<data>/mcp-<instance>.json` with `{"port": int, "token": string}` and mode `0600`; with no instance, it is `<data>/mcp.json`.
- wai-bichinho stays on the Go standard library: no new modules in `go.mod`.
- Never quit or kill the running wai. Never use bare `git stash`. Never pass `model: opus` to a subagent.

## Review Focus

1. **Two wai windows, each running its own pet.** A tool call from window A's pet session must reach window A's pet, not B's. `WAI_EXT_INSTANCE` names the file, and wai hands each extension process a different value. Pinned by `instances_differ` (Task 1) and `TestBridgeFileIsPerInstance` (Task 3).
2. **The answer to a bridged `sessions/open` mistaken for the chat's own session.** `answered()` routes by method today. A bridged reply must go back to the tool call and leave `s.chat` untouched. Pinned by `TestBridgedOpenIsNotTheChat` (Task 4).
3. **The pet restarted, or is not running, while its session lives.** The MCP server reads the file again on every call, so it reaches a restarted pet. With no pet it gives a tool error at once instead of hanging. Pinned by `TestCallPetRereadsTheFile` and `TestCallPetWithoutAPet` (Task 3).
4. **Another local process connects to the port.** A wrong token gets an error and never reaches the host. Pinned by `TestBridgeRefusesABadToken` (Task 3).
5. **The pet cancels or prompts its own session through the tools.** That would kill the turn it is answering in, or queue a message to itself. Both are refused with an error; reading and showing its own session stay allowed. Pinned by `TestToolsRefuseItsOwnSession` (Task 4).

---

### Task 1: wai-ext — `own_sessions`, `WAI_EXT_INSTANCE`, API 1.15

**Files:**
- Modify: `crates/wai-ext/src/manifest.rs`: `McpServerSpec` ~83, `RawMcp` ~333, the checks ~535, the build ~567, `API` ~96.
- Modify: `crates/wai-ext/src/host.rs`: `ExtHandle` ~451, `spawn` ~461, `Ext` ~564, `start` ~618.
- Modify: `crates/wai-ext/src/bin/wai-fake-ext.rs` ~145: the `initialize` report also carries `"env_ext_instance": std::env::var("WAI_EXT_INSTANCE").ok()`.
- Modify: `docs/extensions.md`.
- Test: `crates/wai-ext/tests/manifest.rs` and `crates/wai-ext/tests/host.rs`.

**Interfaces:**
- Produces:
  - `McpServerSpec.own_sessions: bool`. The manifest field is `own_sessions`, default `false`.
  - A manifest rule: `own_sessions = true` needs the `sessions:control` permission, else `ManifestError::MissingPermission(Permission::SessionsControl)`.
  - `ExtHandle::instance(&self) -> &str`, whose value is `"<wai pid>-<n>"`. `n` comes from a process-wide `AtomicU64`, so it differs per `spawn` and stays the same across that handle's restarts.
  - The extension process gets the env `WAI_EXT_INSTANCE` with that value.
  - `API = "1.15"`.

- [ ] **Step 1: Write the failing tests**
  - `tests/manifest.rs`:
    - `own_sessions_parses`:
      - A manifest with `permissions = ["process", "sessions:control"]` and `[[contributes.mcp_servers]] name="x" command="bin/x" own_sessions=true` gives `mcp_servers[0].own_sessions == true`.
      - Without the field it gives `false`.
    - `own_sessions_needs_sessions_control`: the same with `permissions = ["process"]` is `Err(ManifestError::MissingPermission(Permission::SessionsControl))`.
    - Rename `api_is_1_14` to `api_is_1_15`, with `API == "1.15"`, `with_api("1.15")` ok, and the error for `"1.16"`.
  - `tests/host.rs`:
    - In `initialize_roundtrip`:
      - `"api": "1.15"` in the expected params.
      - `assert_eq!(init["env_ext_instance"], handle.instance())`.
    - `instances_differ`: two `ExtHandle::spawn(&ext, ..)` of the same `Installed` have different `instance()`. Both start with `format!("{}-", std::process::id())`.

- [ ] **Step 2: Run them and see them fail**
  - Run: `cargo build -p wai-ext --bins && cargo test -p wai-ext own_sessions api_is_1_15 initialize_roundtrip instances_differ`
  - Expected: compile errors for `own_sessions` and `instance`.

- [ ] **Step 3: Implement**
  - The field, the rule (next to the existing `need(Permission::Process)?` for MCP servers) and the build mapping.
  - `fn next_instance() -> String` in `host.rs`. `spawn` calls it once, stores it in `ExtHandle` and passes it to `Ext::new`. `Ext.instance` goes to `.env("WAI_EXT_INSTANCE", &self.instance)` next to `WAI_EXT_DATA`.
  - `API = "1.15"`.
  - `docs/extensions.md`:
    - The header, the `initialize` example and "API 1.1 to 1.14" all become 1.15.
    - The `api` row starts "Set it to `"1.15"` when you use an MCP server's `own_sessions`, to `"1.14"` when …".
    - The `contributes.mcp_servers` row adds: "optional `own_sessions` (bool, API 1.15): only the sessions your extension opens with `sessions/open` get this server, not the user's sessions, nor loads or forks; it needs `sessions:control`".
    - Where MCP servers are described (~559), add: "An `own_sessions` server also gets `WAI_EXT_DATA` and `WAI_EXT_INSTANCE` in its env, the same values your process has, so it can find your running process (for example, through a file in your data folder named after the instance)".
    - Under **Data** (~135): "`WAI_EXT_INSTANCE` is a different value for each process wai starts for you (two wai windows run two). It stays the same when wai restarts that process. API 1.15".

- [ ] **Step 4: Run them and see them pass**
  - Run: `cargo test -p wai-ext && cargo build -p wai`
  - Expected: all pass, and wai compiles.

- [ ] **Step 5: Commit**
  - Message: `feat: let an extension keep an MCP server for its own sessions (API 1.15)`.

---

### Task 2: wai — own servers go only to the extension's sessions

**Files:**
- Modify: `crates/wai/src/ext_host.rs`: `mcp_servers` ~450, a new `own_mcp_servers`, tests next to `mcp_servers_passed_to_new_session` ~960.
- Modify: `crates/wai/src/workspace.rs`: `start_session` ~2262, one statement.

**Interfaces:**
- Consumes (Task 1): `McpServerSpec.own_sessions` and `ExtHandle::instance()`.
- Produces:
  - `ExtHost::mcp_servers()` leaves out `own_sessions` servers. The registry, loads and forks keep using it.
  - `ExtHost::own_mcp_servers(&self, ext: &ExtId) -> Vec<McpServer>`: the `own_sessions` servers of the running extension `ext`. Their env is the manifest's `env` plus `("WAI_EXT_DATA", <installed.data>)` and `("WAI_EXT_INSTANCE", <handle.instance()>)`. An extension that is not running gives `[]`.
  - `start_session`: when `ext` is `Some`, the session's MCP list is the registry's list followed by `own_mcp_servers(ext)`.

- [ ] **Step 1: Write the failing test**
  - `own_mcp_servers_reach_only_the_extensions_sessions` in `ext_host.rs` tests, set up like `sessions_open_in_background`:
    - Manifest: id `opener`, `permissions = ["process", "sessions:control"]`, `[process] command = "bin/run"`. Two `[[contributes.mcp_servers]]`:
      - `name = "jira"`, `command = "bin/jira-mcp"`.
      - `name = "pet"`, `command = "bin/pet-mcp"`, `own_sessions = true`.
    - Calls: `--call 'sessions/open {"agent": "fake", "prompt": "go", "send": true, "background": true}'`, with `fake_settings("--echo-mcp")`.
    - The background session's last agent item is `format!("mcp:jira={},pet={}", dir.join("bin/jira-mcp").display(), dir.join("bin/pet-mcp").display())`.
    - `start_now` + `turn(&session, "hi", cx)` gives only `mcp:jira=…`.
    - `host.own_mcp_servers(&opener)[0].env` contains `("WAI_EXT_DATA", <the data dir>)` and a `WAI_EXT_INSTANCE` that is not empty.

- [ ] **Step 2: Run it and see it fail**
  - Run: `cargo build --workspace --bins && cargo test -p wai own_mcp_servers_reach_only`
  - Expected: compile error, `no method named own_mcp_servers`.

- [ ] **Step 3: Implement as the Interfaces say.** Share the `Installed` + `McpServerSpec` → `McpServer` mapping between both methods.

- [ ] **Step 4: Run them and see them pass**
  - Run: `cargo test -p wai > /tmp/pet-tools-wai.log 2>&1; tail -5 /tmp/pet-tools-wai.log`
  - Expected: `test result: ok` for every suite. `mcp_servers_passed_to_new_session` and `navegador_mcp_reaches_new_session` still pass.
  - Also run `cargo clippy --workspace --all-targets -- -D warnings` and expect it to be clean.

- [ ] **Step 5: Commit**
  - Message: `feat: pass an extension's own MCP servers only to the sessions it opens`.

---

### Task 3: wai-bichinho — the bridge and the MCP stdio server

The parts that run without the pet's `server`: the TCP bridge, both ends, and `wai-bichinho mcp`.

**Files:**
- Create: `extensions/wai-bichinho/bridge.go` and `bridge_test.go`.
- Create: `extensions/wai-bichinho/mcp.go` and `mcp_test.go`.

**Interfaces:**
- Produces:
  - `type bridgeCall struct { Tool string; Args json.RawMessage; reply chan<- bridgeReply }`.
  - `type bridgeReply struct { Result json.RawMessage \`json:"result,omitempty"\`; Error string \`json:"error,omitempty"\` }`.
  - `func bridgeFile(dir, instance string) string`: `<dir>/mcp-<instance>.json`, or `<dir>/mcp.json` when `instance == ""`.
  - `func listen(dir, instance string, calls chan<- bridgeCall) (net.Listener, error)`:
    - It listens on `127.0.0.1:0` and makes a token of 32 bytes from `crypto/rand`, hex-encoded.
    - It writes `{"port", "token"}` to `bridgeFile` with mode `0600`: a temp file in `dir`, then a rename.
    - It accepts in a goroutine. Per connection:
      - Read one JSON line `{"token", "tool", "args"}` within 10 s.
      - A token that does not match (`subtle.ConstantTimeCompare`) gets `{"error": "bad token"}`, and nothing goes to `calls`.
      - Otherwise send a `bridgeCall` with a `reply` channel of capacity 1. Wait up to `bridgeWait = 2 * time.Minute` and write the reply line. A timeout writes `{"error": "the pet did not answer in time"}`.
  - `func callPet(dir, instance, tool string, args json.RawMessage) (json.RawMessage, error)`:
    - It reads the file on every call and dials with a 2 s timeout.
    - It sends the line and reads one line back, with a deadline of `bridgeWait + 10*time.Second`.
    - A missing file or a refused dial is `errors.New("the pet is not running: open wai with the Bichinho enabled")`.
    - A reply `error` becomes `errors.New(reply.Error)`.
  - `const petVersion = "0.8.0"`.
  - `var tools []node`: one `{"name", "description", "inputSchema"}` per tool, in the Global Constraints order. The `inputSchema` types:
    - `list_sessions` and `my_prs`: `{"type":"object","properties":{}}`.
    - `read_session`: `agent`, `session` (string, required), `from`, `limit` (integer).
    - `open_session`: `prompt` (string), `send` and `background` (boolean), `agent` (string); none required.
    - `prompt_session`: `agent`, `session`, `text` (string, all required).
    - `show_session` and `cancel_session`: `agent` and `session` (string, required).
  - The descriptions are one line each, from the spec's tool list. `open_session`'s says it prefers this for long work (fixing a PR). `my_prs`'s says the list comes from the wai-waycarbon extension.
  - `func runMCP(in io.Reader, out io.Writer, call func(tool string, args json.RawMessage) (json.RawMessage, error))`: line-delimited JSON-RPC 2.0, handled one request at a time.
    - `initialize` answers `{"protocolVersion": <the client's protocolVersion>, "capabilities": {"tools": {}}, "serverInfo": {"name": "wai-bichinho", "version": petVersion}}`.
    - `ping` answers `{}`.
    - `tools/list` answers `{"tools": tools}`.
    - `tools/call {name, arguments}` calls `call`:
      - Success is `{"content": [{"type": "text", "text": <the result's JSON, or "ok" for null or empty>}]}`.
      - An error is the same with the error's text and `"isError": true`.
    - A message without an id (any notification) gets no answer. Any other request gets error `-32601` `Method not found`.
    - It returns at EOF.

- [ ] **Step 1: Write the failing tests**
  - `bridge_test.go`:
    - `TestBridgeRoundTrip`:
      - `listen(dir, "i1", calls)`, with a goroutine that answers `bridgeReply{Result: json.RawMessage("[]")}` to the call whose `Tool == "list_sessions"`.
      - `callPet(dir, "i1", "list_sessions", nil)` returns `[]` and no error.
      - On unix, `os.Stat(bridgeFile(dir, "i1")).Mode().Perm() == 0o600`.
    - `TestBridgeCarriesHostErrors`: the reply `{Error: "No open session claude s9"}` makes `callPet` return an error with that exact text.
    - `TestBridgeRefusesABadToken`:
      - Rewrite the file with the same port and the token `"bad"`.
      - `callPet` fails with `"bad token"`.
      - Nothing arrives on `calls` within 200 ms.
    - `TestCallPetWithoutAPet`: on an empty dir, and again after `ln.Close()`, the error starts with `"the pet is not running"` within 3 s.
    - `TestCallPetRereadsTheFile`: a second `listen` on the same dir and instance (a restarted pet) is the one `callPet` reaches. Close the first listener before the call.
    - `TestBridgeFileIsPerInstance`:
      - `listen(dir, "a", ca)` and `listen(dir, "b", cb)`.
      - `callPet(dir, "b", ...)` arrives on `cb`, not on `ca`.
      - `bridgeFile(dir, "")` ends in `mcp.json`.
  - `mcp_test.go`, driving `runMCP` with a `strings.Reader` of lines and a `bytes.Buffer`:
    - `TestMCPHandshake`, with the input lines `initialize {"protocolVersion":"2025-06-18"}`, `notifications/initialized`, `tools/list`, `ping` and `resources/list` (with an id):
      - Exactly 4 output lines.
      - `protocolVersion == "2025-06-18"`, `serverInfo.name == "wai-bichinho"`, `capabilities.tools` present.
      - The tool names are exactly the Global Constraints list, in order.
      - `ping` gives `{}`.
      - `resources/list` gives code `-32601`.
    - `TestMCPToolCall`:
      - A stub that records `(tool, args)` returns `{"x":1}`. `tools/call {"name":"read_session","arguments":{"agent":"claude","session":"s1"}}` gives the text `{"x":1}` and no `isError`. The stub saw `read_session` and those arguments.
      - A stub error `"No open session"` gives `isError: true` with that text.
      - A `null` result gives the text `"ok"`.

- [ ] **Step 2: Run them and see them fail**
  - Run: `cd extensions/wai-bichinho && go test ./...`
  - Expected: FAIL, with undefined `listen`, `callPet` and `runMCP`.

- [ ] **Step 3: Implement as the Interfaces say.**

- [ ] **Step 4: Run them and see them pass**
  - Run: `cd extensions/wai-bichinho && go test ./... && go vet ./... && gofmt -l .`
  - Expected: `ok`, no vet output, and no files listed.

- [ ] **Step 5: Commit**
  - Message: `chore: add the pet's MCP server and its bridge to the pet process`.

---

### Task 4: wai-bichinho 0.8.0 — the tools reach wai through the pet

**Files:**
- Create: `extensions/wai-bichinho/tools.go` and `tools_test.go`.
- Modify: `extensions/wai-bichinho/main.go`:
  - `server` gets the field `bridge chan bridgeCall`.
  - In `handle`, `initialize` starts the bridge, and `case ""` routes bridged replies.
  - `serve` reads `s.bridge`.
  - `main` gets the `mcp` mode.
- Modify: `extensions/wai-bichinho/chat.go`: `pendingCall` gets `reply chan<- bridgeReply`, and `brief()` gets the tools paragraph.
- Modify: `extensions/wai-bichinho/wai-extension.toml` and `README.md`.
- Modify: `crates/wai-ext/tests/manifest.rs` ~198, the pin of the pet's manifest.

**Interfaces:**
- Consumes (Task 3): `bridgeCall`, `bridgeReply`, `listen`, `callPet`, `runMCP`, `petVersion`.
- Produces:
  - `func (s *server) bridged(b bridgeCall)` maps each tool to a host call, through `s.request(method, params, pendingCall{reply: b.reply})`:

    | tool | host method | params |
    |---|---|---|
    | `list_sessions` | `sessions/list` | none |
    | `read_session` | `sessions/read` | the arguments as given |
    | `open_session` | `sessions/open` | the arguments as given |
    | `prompt_session` | `sessions/prompt` | the arguments as given |
    | `show_session` | `sessions/show` | the arguments as given |
    | `cancel_session` | `sessions/cancel` | the arguments as given |
    | `my_prs` | none | answered at once |

    - Missing or `null` arguments are `{}`.
  - The errors `bridged` replies with at once, writing nothing to wai:
    - `read_session`, `prompt_session`, `show_session` and `cancel_session` without a non-empty `agent` and `session`: `"agent and session are required"`.
    - `prompt_session` and `cancel_session` on `s.chat`'s own session: `"that is your own session: answer here instead"`.
    - `my_prs` before the first `prs.mine` event (`s.prs == nil`): `"not known yet: the wai-waycarbon extension has not sent your PRs"`.
    - An unknown tool: `"unknown tool <name>"`.
  - `my_prs` answers `[{"url", "reason"}]`, sorted by URL.
  - In `handle` `case ""`: a pending call with `reply != nil` gets `bridgeReply{Result: m.Result}`, or `{Error: <m.Error's message>}`. It returns **before** `s.answered`, so `s.chat` never sees it.
  - `initialize`: when `s.bridge != nil`, call `listen(dir, os.Getenv("WAI_EXT_INSTANCE"), s.bridge)`. An error is logged to stderr as `wai-bichinho: bridge: <err>`, and the pet runs on without tools. Tests leave `s.bridge` nil, so `start()` opens no port.
  - `serve`: `case b := <-s.bridge: s.bridged(b)`.
  - `main`: when `len(os.Args) > 1 && os.Args[1] == "mcp"`, run `runMCP(os.Stdin, os.Stdout, …)`, whose `call` is `callPet(os.Getenv("WAI_EXT_DATA"), os.Getenv("WAI_EXT_INSTANCE"), tool, args)`, and return. Otherwise set `s.bridge = make(chan bridgeCall)` before `serve`.
  - `brief()` gets these lines before "The user's message:":
    - "You have wai tools (MCP server \"bichinho\"): list_sessions, read_session, open_session, prompt_session, show_session, cancel_session and my_prs."
    - "For long work, such as fixing a pull request, open a new session with open_session instead of doing it here, so you stay free to answer."
    - "You cannot answer another session's permission requests or questions: tell the user it needs them."

- [ ] **Step 1: Write the failing tests**
  - Put them in `tools_test.go`, with a helper `(h *harness) bridged(tool, args string) ([]map[string]any, chan bridgeReply)` that calls `h.s.bridged` with a fresh capacity-1 channel and collects what was written, as `send` does.
  - `TestBridgedCallsReachTheHost`:
    - `read_session {"agent":"claude","session":"s9","limit":5}` writes `sessions/read` with exactly those params.
    - `h.reply(call, '{"items":[],"total":0}')` puts that `Result` on the channel.
    - `list_sessions` writes `sessions/list`.
    - `open_session {"prompt":"fix","send":true}` writes `sessions/open` with `{"prompt":"fix","send":true}`.
    - `h.fail(call)` puts `Error == "No open session"`.
  - `TestBridgedOpenIsNotTheChat`:
    - With `opened(t)` (the chat is on `claude`/`s1`), bridge `open_session`.
    - Its reply `{"agent":"claude","session":"s2"}` reaches the channel.
    - `h.s.chat.session` is still `"s1"` and `h.s.chat.busy` is unchanged.
  - `TestToolsRefuseItsOwnSession`:
    - With `opened(t)`, `prompt_session` and `cancel_session` on `claude`/`s1` write nothing. The channel holds the "your own session" error.
    - `show_session` on `s1` writes `sessions/show`.
    - `cancel_session` on `s2` writes `sessions/cancel`.
  - `TestMissingTargetAndUnknownTool`:
    - `prompt_session {"text":"x"}` gets `"agent and session are required"`.
    - `nope` gets `"unknown tool nope"`.
    - Neither writes anything.
  - `TestMyPRs`:
    - Before any event, the "not known yet" error.
    - After `event/ext` `prs.mine` with two PRs, the result is both, sorted by URL, as `{"url","reason"}`.
  - `TestBriefNamesTheTools`: `h.s.brief()` contains `"open_session"` and `"new session"`.
  - `TestVersionMatchesTheManifest`: `wai-extension.toml` contains `version = "` + `petVersion` + `"`.
  - `crates/wai-ext/tests/manifest.rs`: the pet's manifest has one MCP server `bichinho`, with `command == "bin/wai-bichinho"`, `args == ["mcp"]` and `own_sessions == true`. Its permissions are unchanged.

- [ ] **Step 2: Run them and see them fail**
  - Run: `cd extensions/wai-bichinho && go test ./...`
  - Expected: FAIL, with undefined `bridged`.

- [ ] **Step 3: Implement as the Interfaces say.** Manifest:
  - `version = "0.8.0"` and `api = "1.15"`. The permissions stay as they are.
  - Add:
    ```toml
    [[contributes.mcp_servers]]
    name = "bichinho"
    command = "bin/wai-bichinho"
    args = ["mcp"]
    own_sessions = true
    ```
  - The description adds "and acts in wai through tools of its own".
  - README:
    - In "Talk to it", say what the tools are and that only the pet's session gets them.
    - In the privacy paragraph, say that its tools reach the pet over a local port guarded by a token in its data folder.

- [ ] **Step 4: Run them and see them pass**
  - Run: `cd extensions/wai-bichinho && go test ./... && go vet ./... && gofmt -l .`, then `cargo test -p wai-ext`.
  - Expected: all `ok`, and nothing printed by vet or gofmt.
  - Also run `cargo build --workspace --bins && cargo test -p wai bichinho` and expect the real-pet test to pass. It builds the pet with `go`.

- [ ] **Step 5: Commit**
  - Message: `chore: give the pet wai tools over its own MCP server`.

---

### Task 5: Release (stop and ask the owner first)

- [ ] **Step 1:** Rebase `feat/pet-tools` on `origin/development`, and check the API number (Global Constraints). Run `cargo build --workspace --bins && cargo test --workspace` and `go test ./...` in the pet. Both are green.
- [ ] **Step 2:** Try it in a local build (CLAUDE.md, "Install a local build"):
  - Install the pet from its folder.
  - `@<pet> quais sessões estão abertas?` gets an answer that comes from `list_sessions`.
  - A new session of the user's own has no `bichinho` tools.
- [ ] **Step 3:** **Ask the owner** before any merge or push. With their go:
  - Merge into `development`.
  - Run `git log --oneline -5 development` and check that only merged work goes out.
  - Run `git branch -f main development` (only when `main` is an ancestor) and push both.
  - Watch the release with `gh run watch <id> --exit-status`, using `GH_TOKEN=$(gh auth token -u Guilbritto)`.
  - The expected result is the wai minor release with API 1.15.
- [ ] **Step 4:** After that release is out, ship the pet as 0.7.0 was shipped:
  - Tag `wai-bichinho-v0.8.0` and push it.
  - Watch its workflow.
  - List it in `extensions/index.toml` as `chore: list wai-bichinho 0.8.0 in the official index`.
  - Push again.
- [ ] **Step 5:** Update the memory `bichinho-roadmap.md`: step 3 is done, with the versions. Step 4 (learning) comes next.
