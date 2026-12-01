# Pet Memory Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The pet keeps a memory bank of how the owner works: taught through `@` tools, digested from the owner's sessions while it sleeps, cleaned up, shown in the card. Ships as wai-bichinho 0.10.0.

**Architecture:** Memories live in `pet.json`'s house state (`State`), next to the diary. A new `memory.go` holds the store; the four MCP tools are answered by the pet itself in `bridged`, like `my_prs`. A new `dream.go` runs the digest on the sleep transition: `sessions/list` → one `sessions/read` per open session through `pending` → one background `claude -p` on Sonnet 5.5 → the result comes back on a channel to the serve loop, like the persona pools.

**Tech Stack:** Go 1.23, stdlib only; wai extension API 1.15 (unchanged).

**Spec:** `docs/superpowers/specs/2026-11-30-pet-memory-design.md`

## Global Constraints

- Digest: at most once per sleep, at most 6 a day (the pet's local day), `--max-budget-usd 0.10`, model `claude-sonnet-5-5`, `--safe-mode`, no tools, no saved session; 30 min backoff after a failure (`genBackoff`).
- Cleanup: unpinned memories untouched for 60 days go; then above 200 unpinned, the lowest scored (uses + reinforcements, oldest `Touched` first) go.
- `recall`: at most 10, each returned counts as a use; `list_memories` and the brief's pinned list do not count.
- Memories in Brazilian Portuguese; code, docs, card labels in English.
- Every change to memories happens on the serve goroutine.
- Never store secrets, tokens, passwords, emails or personal data.
- Extension commits are `chore:`; version 0.10.0 in `wai-extension.toml` and `mcp.go` `petVersion`; API stays "1.15".

## Review Focus

- A digest read that errors (session closed between list and read) must still count down, so the digest finishes and is not stuck busy forever.
- Memory ids are never reused after a delete and a reload (`NextMemory` persists), so `forget(id)` never hits the wrong memory.
- An add that looks like a secret (an email, a long letters-and-digits token) is dropped, from the digest and from `remember`.
- The input stays under its cap with a huge transcript, and the pet's own chat session contributes only the owner's messages.
- A new local day resets the 6-a-day count; the 7th sleep of a day reads nothing and runs nothing.

---

### Task 1: The memory store and its tools

**Files:**
- Create: `memory.go`, `memory_test.go`
- Modify: `pet.go` (`State` fields), `mcp.go` (`tools`), `tools.go` (`bridged` answers the four tools), `chat.go` (`brief`)

**Interfaces:**
- Produces, in `memory.go`:
  - `type Memory struct { ID int "id"; Text string "text"; Pinned bool "pinned,omitempty"; Source string "source" /* observed | taught */; Created, Touched time.Time "created","touched"; Uses, Reinforced int "uses,omitempty","reinforced,omitempty" }`
  - `State` gains `Memories []Memory "memories,omitempty"` and `NextMemory int "next_memory,omitempty"` (ids are `++NextMemory`, never reused).
  - `func (st *State) remember(text string, pinned bool, source string, now time.Time) (*Memory, error)` — trims and cuts to `maxMemoryLen = 160` runes; refuses empty text and `looksSecret`; a text equal to an existing one (case and spaces aside, `sameText`) reinforces it (`Reinforced++`, `Touched = now`, pins it if `pinned`) instead of adding.
  - `func (st *State) forget(id int) bool`, `func (st *State) pin(id int, pinned bool) bool`
  - `func (st *State) recall(query string, now time.Time) []Memory` — words of 3+ letters, lowercased; score = query words found in the memory; score 0 never returned; best first (ties: pinned, then more uses); at most 10; each returned gets `Uses++`, `Touched = now`.
  - `func (st *State) sortedMemories() []Memory` — pinned first, then `Uses+Reinforced` desc, then `Touched` desc.
  - `func (st *State) cleanMemories(now time.Time)` — constants `forgetAfter = 60 * 24 * time.Hour`, `maxUnpinned = 200`.
  - `func looksSecret(text string) bool` — true for a word with `@` and a `.` after it, or a word of 24+ characters mixing letters and digits.
- Tool results are JSON arrays of `{"id","text","pinned"}`; `remember` returns the stored memory; `forget` of an unknown id is an error "no memory <id>".

- [ ] **Step 1: Write the failing tests** in `memory_test.go`:
  - `TestRememberAddsOrReinforces`: `remember("Cria branches a partir de development", false, "taught", t0)` → id 1; `remember("  cria BRANCHES a partir de   development ", true, "observed", t1)` → same id, `Reinforced == 1`, `Pinned`, `Touched == t1`, `len(Memories) == 1`; a third distinct text → id 2.
  - `TestIdsAreNeverReused`: add 1, 2; `forget(2)`; add → id 3; after `json` round trip of `State`, add → id 4.
  - `TestSecretsAreRefused`: `remember` of `"meu email é ana@waycarbon.com"` and of `"token ghp_9aZk3LmQ8xT2vB7nC4dF1hJ6"` both error and store nothing; `"Usa o GitHub CLI"` is stored.
  - `TestRecallCountsUseAndCapsAtTen`: 12 memories containing "branch"; `recall("como faço branch?")` returns 10, each with `Uses == 1`; a memory without the word is not returned; `recall("")` returns none.
  - `TestCleanupKeepsPinned`: an unpinned memory touched 61 days ago goes, a pinned one 400 days ago stays; with 205 unpinned fresh ones, the 5 with the lowest score (oldest touch first among equals) go.
  - `TestHatchKeepsMemories`: after `st.Hatch` and `st.Use`, `Memories` is unchanged.
  - In `tools_test.go`, `TestMemoryTools`: via `h.bridged`, `remember {"text":"Abre PRs como draft","pinned":true}` → result has `"id":1`; `list_memories` lists it and leaves `Uses == 0`; `recall {"query":"PRs draft"}` returns it and `Uses == 1`; `forget {"id":1}` → ok, `forget {"id":9}` → error "no memory 9"; `pet.json` on disk holds the change after each call.
  - In `chat_test.go`, `TestBriefCarriesPinnedMemoriesAndTools`: with one pinned and one unpinned memory, `brief()` contains the pinned text, not the unpinned one, names `recall`, `remember`, `forget`, `list_memories`, and still ends with "The user's message:".
- [ ] **Step 2: Run** `go test ./...` — Expected: FAIL (undefined `remember`, `Memory`…).
- [ ] **Step 3: Implement** `memory.go`; the four tools in `mcp.go`'s `tools` (descriptions: recall "Look up what you know about how the user works; call it before answering anything about their habits or preferences.", remember "Remember something the user asked you to, as one short sentence in Brazilian Portuguese about them; pinned keeps it until they ask you to forget it.", forget "Forget a memory by id; only when the user asks.", list_memories "Everything you remember about the user, for when they ask what you know."); `bridged` answers them before the `hostMethod` lookup, saving after each change. The brief adds, before "The user's message:":
  ```
  What you remember about how the user works, kept until they say otherwise:
  - <each pinned text>            (or "none yet")
  You also have memory tools: recall(query) before answering anything about how the user works or what they like; remember(text, pinned) when they ask you to remember something ("lembra que…"; pinned for "lembra pra sempre…"); forget(id) only when they ask you to forget something; list_memories when they ask what you know about them. Never remember secrets, tokens, passwords or email addresses.
  ```
  and the tools line lists the four new tools.
- [ ] **Step 4: Run** `gofmt -l . ; go vet ./... && go test ./...` — Expected: no files listed, PASS.
- [ ] **Step 5: Commit** `chore: give the pet a memory bank with recall, remember and forget`

### Task 2: The digest while it sleeps

**Files:**
- Create: `dream.go`, `dream_test.go`
- Modify: `agent.go` (`claudeRunner(bin, dir, model string)`; `structured(out []byte) (json.RawMessage, error)` split out of `parseLines`), `main.go` (server fields, `initialize`, `render` sleep transition, serve loop case), `chat.go` (`answered` routes digest calls first), `pet.go` (`State` fields)

**Interfaces:**
- Consumes: Task 1's `remember`, `cleanMemories`, `sortedMemories`, `Memory.ID`.
- Produces:
  - `const dreamModel = "claude-sonnet-5-5"`, `maxDreams = 6`, `dreamRead = 200` (items read per session), `maxDreamInput = 20000` runes, `userCut = 500`, `agentCut = 160` runes.
  - `State` gains `Cursors map[string]int "cursors,omitempty"` (agent\x00session → transcript total at the last digest), `DreamDay string "dream_day,omitempty"` (`now.Format("2006-01-02")`, the time's own zone) and `Dreams int "dreams,omitempty"`.
  - server: `dream runner` (nil without claude), `dreamt chan dreamResult` (buffer 1), `dg struct{ busy bool; waiting int; input strings.Builder; next map[string]int }`, `dreamFailed time.Time`.
  - `pendingCall` gains `dream bool` and `key string`; for a digest read `text` carries the session's title.
  - `type dreamResult struct { add []string; reinforce []int; next map[string]int; err error }`
  - `func (s *server) fallAsleep(now time.Time)` — called by `render` when `asleep` turns true; runs `cleanMemories`, then starts the digest unless `dream == nil`, `dg.busy`, within `genBackoff` of `dreamFailed`, or `Dreams >= maxDreams` today; starts it with `request("sessions/list", nil, pendingCall{dream: true})`.
  - `func (s *server) gotDream(d dreamResult, now time.Time)` — serve goroutine only.
- Digest flow: the list answer requests `sessions/read {agent, session, limit: dreamRead}` per open session (`waiting = n`; none → digest ends, `busy = false`). Each read answer (an error counts down too) keeps items whose index (`total - len(items) + i`) is ≥ the cursor (all of them when `total < cursor`), records `next[key] = total`, and appends to `input`, while under `maxDreamInput`, a header `Session "<title>":` then one line per item: `Owner: <user text cut to userCut>`, `Agent: <agent text cut to agentCut>`, `Permission "<title>": <answered>`, `Question "<message>": <answered>` (waiting cards and other kinds skipped). For the pet's own chat session (`s.chat.own`) only `Owner:` lines. At zero waiting: empty input → `Cursors = next`, end; otherwise reset the day count if `DreamDay` changed, `Dreams++`, `save`, and run `dream(ctx, dreamSystem, prompt, dreamSchema)` in a goroutine with `genTimeout`, sending a `dreamResult` on `dreamt`. The prompt is the current memories as `#<id> <text>` lines (or "none"), a blank line, then `input`.
  - `dreamSystem` (exact): "You keep the memory of how the owner works, for their pet assistant inside wai, an editor for AI agent sessions. You get what changed in the owner's sessions since last time and the memories you already have, each with its id. Return as new memories the habits and preferences that show how the owner works: how they branch, commit, review, test and release, which repositories and tools they use, how they answer permissions. Each new memory is one short sentence in Brazilian Portuguese, at most 120 characters, about the owner, true beyond today: never a one-off task, never what an agent did on its own. Never store secrets, tokens, passwords, keys, email addresses, phone numbers, people's names or any other personal data, even when the owner pasted them. If a new memory says the same as an existing one, return that id to reinforce instead. Return the ids of existing memories this input confirms. When nothing shows how the owner works, return empty lists. At most 10 new memories."
  - `dreamSchema`: `{"type":"object","properties":{"add":{"type":"array","items":{"type":"string"}},"reinforce":{"type":"array","items":{"type":"integer"}}},"required":["add","reinforce"],"additionalProperties":false}`; `parseDream` keeps at most 10 adds.
  - `gotDream`: `busy = false`; an error sets `dreamFailed = now` and logs `wai-bichinho: dream:` to stderr, cursors unchanged; else unknown reinforce ids are ignored, known ones get `Reinforced++` and `Touched = now`, adds go through `remember(text, false, "observed", now)` (errors skipped), `Cursors = next`, `note("dreamt about the day")`, `cleanMemories`, `save`.

- [ ] **Step 1: Write the failing tests** in `dream_test.go`, with a helper that starts a harness with a pet, a fake `s.dream` recording `(system, prompt)` and returning a canned `structured_output`, and `sleep(h)` = `h.now = h.now.Add(sleepGap + time.Minute); h.s.render()`:
  - `TestSleepDigestsWhatChanged`: sleep → a `sessions/list`; reply `[{"agent":"claude","session":"a","title":"wai","state":"idle"}]` → a `sessions/read` for `a` with `limit` 200; reply items `user "uso branches de development"`, `agent <300 chars>`, `permission {"title":"Run git push","answered":"Allow once"}` with `total` 3 → the runner got a prompt containing `Owner: uso branches de development`, an `Agent:` line of at most 160 runes of text, `Permission "Run git push": Allow once`; canned `{"add":["Cria branches a partir de development"],"reinforce":[]}` → after `gotDream(<-s.dreamt)` one observed memory, `Cursors["claude\x00a"] == 3`, the diary's last note is "dreamt about the day", `pet.json` saved.
  - `TestDigestReadsOnlyPastTheCursor`: cursor 3, read answer `total` 5 with 5 items → only items 3 and 4 in the prompt; cursor 9, total 5 → all 5.
  - `TestNothingNewRunsNothing`: list with one session whose read is all before its cursor → runner never called, `Dreams` unchanged, `dg.busy` false.
  - `TestOwnChatGivesOnlyOwnerMessages`: the chat's own session in the list → its `Agent:` text absent from the prompt, its `Owner:` text present.
  - `TestReadErrorStillFinishes`: two sessions, one read fails (`h.fail`) → the runner runs with the other's input; with both failing, `dg.busy` is false after the second answer.
  - `TestSixDreamsADay`: with `Dreams = 6`, `DreamDay` today, sleep → no `sessions/list`; with `DreamDay` yesterday → a list, and after the run `Dreams == 1`.
  - `TestDreamFailureBacksOff`: runner error → no memory, cursors unchanged, `dreamFailed` set; wake (`h.action("card")`) and sleep within 30 min → no list; after 31 min → a list.
  - `TestInputIsCapped`: 200 user items of 500 runes → the prompt is at most `maxDreamInput` + the memories part (assert `utf8.RuneCountInString(prompt) < maxDreamInput+1000`).
  - `TestUnknownReinforceIdIgnored`: canned `{"add":[],"reinforce":[1,99]}` with memory 1 present → memory 1 `Reinforced == 1`, no panic.
  - `TestOnceASleep`: after a digest finishes, more renders while still asleep start no second list.
- [ ] **Step 2: Run** `go test ./...` — Expected: FAIL (undefined `fallAsleep`, `dreamt`…).
- [ ] **Step 3: Implement** as listed; `initialize` sets `s.run = claudeRunner(s.claude, dir, model)` and `s.dream = claudeRunner(s.claude, dir, dreamModel)`; `serve` gains `case d := <-s.dreamt: s.gotDream(d, s.now())`.
- [ ] **Step 4: Run** `gofmt -l . ; go vet ./... && go test ./...` — Expected: PASS.
- [ ] **Step 5: Commit** `chore: let the pet digest the owner's sessions into memories while it sleeps`

### Task 3: The card's Memories section, docs, 0.10.0

**Files:**
- Modify: `main.go` (`cardTree`, `act`), `README.md`, `wai-extension.toml` (`version = "0.10.0"`), `mcp.go` (`petVersion = "0.10.0"`)
- Test: `main_test.go`

**Interfaces:**
- Consumes: `sortedMemories`, `pin`, `forget`.
- Produces: actions `mem-pin-<id>` (toggles), `mem-del-<id>`.

- [ ] **Step 1: Write the failing test** `TestCardMemories`: a pet with memories (pinned "Abre PRs como draft", unpinned with 3 uses, unpinned with 0) → the card has a section `id "s-mem"`, title "Memories", badge "3", a table whose rows come pinned first then by uses, each row with the text, its uses, a button "Unpin"/"Pin" (`mem-pin-<id>`) and a "Forget" button (`mem-del-<id>`) with a `confirm`; `h.action("mem-pin-2")` pins it; `h.action("mem-del-1")` removes it and the badge reads "2". With no memories the section holds the muted text "Nothing yet. It learns while it sleeps, or ask @<name> to remember something." (with the pet's mention name).
- [ ] **Step 2: Run** `go test -run TestCardMemories ./...` — Expected: FAIL.
- [ ] **Step 3: Implement** the section after "Stats" (`open: false`); columns `Memory`, `Used` (width 48), two button columns (width 64). README: a **Memories** bullet (taught with `@<name> lembra que …` / `lembra pra sempre que …` / `esquece …`, "o que você sabe de mim?", learned while it sleeps, cleanup rules, the card section) and a privacy paragraph: while it sleeps it reads what changed in your open sessions (your messages, the permissions and questions you answered, the agents' replies cut short; only your messages from its own chat) and sends that with its current memories to Claude Sonnet 5.5 through `claude -p --safe-mode` with no tools, at most 6 times a day at $0.10 each; it is told never to keep secrets or personal data and drops anything that looks like an email or a token; memories live in `pet.json`, shared by all your pets. The MCP paragraph lists the four memory tools.
- [ ] **Step 4: Run** `gofmt -l . ; go vet ./... && go test ./...` — Expected: PASS (including `TestVersionMatchesTheManifest`).
- [ ] **Step 5: Commit** `chore: show the pet's memories in its card and release wai-bichinho 0.10.0`

### Task 4: Release wai-bichinho 0.10.0

Not TDD: follow `CLAUDE.md` (Release) and the memory notes on releasing from a worktree, as for 0.9.0.

- [ ] `git fetch origin && git log --oneline -5 origin/development`; merge `origin/development` if it moved.
- [ ] `git merge-base --is-ancestor origin/main HEAD && git merge-base --is-ancestor origin/development HEAD`, then `git push origin HEAD:development HEAD:main`.
- [ ] Tag and push `wai-bichinho-v0.10.0`; watch the `extensions` run to success.
- [ ] Replace the bichinho entry of `extensions/index.toml` with the release's `index-entry.toml` asset, commit `chore: list wai-bichinho 0.10.0 in the official index`, push to development and main the same way.
