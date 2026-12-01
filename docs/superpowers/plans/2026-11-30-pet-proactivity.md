# Pet proactivity Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** wai-bichinho 0.11.0 reads the owner's Teams on its own (rounds), keeps their commitments, asks before closing one, and reminds them with sticky bubbles, a card section and two MCP tools.

**Architecture:** A round is one background `claude -p` on Sonnet 5.5 with only the Microsoft 365 connector's Teams read tools, started from `tick` like the persona lines and handed back to the serve loop on a channel like the digest. Commitments live in the house `State` next to the memories; every change goes through the serve goroutine (round result, MCP tool, card button).

**Tech Stack:** Go 1.23, `claude` CLI 2.1.x, the claude.ai Microsoft 365 connector.

**Spec:** `docs/superpowers/specs/2026-11-30-pet-proactivity-design.md`

## Measured before planning (the spec's "first task")

Run on 2026-11-30 with claude 2.1.332 from a temp dir, outputs reduced to counts:

- The spec's flags (`--tools ""`, the Teams tools in `--allowedTools`, `--permission-prompts none`, schema, `--max-budget-usd 0.50`) work against the real connector: a 2-day round found 1 commitment with every field, link and due date, but cost **$0.48** (110k tokens of context per request), too close to the cap.
- `--strict-mcp-config` and `--bare` drop the claude.ai connectors; `--exclude-dynamic-system-prompt-sections` and `disableAllHooks` save nothing.
- **`--restricted --tools ToolSearch` + `ENABLE_TOOL_SEARCH=true`**, with `ToolSearch` allowed and the system prompt telling it to load the Teams tools with one `select:` query: 8.5k tokens per request, the connector still works, the same 2-day round costs **$0.10** in 13 s. `--restricted` skips the owner's settings files (plugins, hooks), so none of their hooks run in the background. `ToolSearch` only loads tool definitions.

## Global Constraints

- Only `extensions/wai-bichinho` changes; extension API stays 1.15; version `0.11.0` in `wai-extension.toml` and `const petVersion` in `mcp.go`.
- Commits are `chore:` (extension), no scope, no Co-Authored-By.
- Round: `claude-sonnet-5-5`, `--effort low`, `--max-budget-usd 0.50`, run from the pet's data dir, timeout 5 min. At most 5 rounds a local day, every one that starts counts. A round starts when the pet is hatched and awake (an event in the last `sleepGap`), none is running, the last failure is older than `genBackoff`, and the local day changed since `RoundAt` or 2 h passed since it.
- Window: from the last successful round's start, never more than 7 days back; a failed round (error, timeout, budget, bad JSON) does not move it.
- Allowed tools, exactly: `ToolSearch` and `mcp__claude_ai_Microsoft_365__` + `get_me`, `chat_message_search`, `teams_list_chats`, `teams_list_teams`, `teams_list_channels`, `teams_list_channel_messages`. Never `read_resource` (it reaches email), email, calendar or SharePoint.
- Never store message bodies: `what` ≤ 80 runes, `who` ≤ 40, `due`/`said` as `YYYY-MM-DD` or empty, the link; anything `looksSecret` is dropped. A commitment with no link is dropped.
- Never mark done or drop without the owner's yes (a card button or `resolve_commitment`).
- Done and dropped commitments go 30 days after closing.
- Bubbles: priority 2, sticky, not chatter; at most one reminder per commitment per local day; at most 3 bubbles a round, the summary included.
- Copy: bubbles in Brazilian Portuguese, exactly as written below; the card in English (as the 0.10.0 "Memories" section).
- `gofmt -l .` prints nothing; tests: `cd extensions/wai-bichinho && go test -count=1 ./...`.

## Review Focus

1. A round in flight while the owner clicks "Done": its evidence for that id must be ignored, never reopening or re-asking a closed commitment. (Task 2, `TestGotRoundAddsAndAsks`.)
2. A commitment already late when found: it gets its reminder in the round that found it, once that day. (Task 3, `TestDueReminderOncePerDay`.)
3. A commitment resolved while its bubble is up or queued: the bubble goes. (Task 1, `TestResolvingDropsItsBubbles`.)
4. The pet restarted with a round in flight: the round already counts on disk and the window has not moved, so the next round reads the same messages and known links keep it from adding twice. (Task 2, `TestRoundSchedule`.)
5. Teams unreachable all day: one line a day, the window stays, no backoff, rounds keep their 2 h pace. (Task 3, `TestTeamsOffOncePerDay`.)

---

### Task 1: Commitments, their MCP tools and the brief

**Files:**
- Create: `extensions/wai-bichinho/commit.go`, `extensions/wai-bichinho/commit_test.go`
- Modify: `pet.go` (State), `mcp.go` (tools), `tools.go` (bridged), `chat.go` (brief)

**Interfaces:**
- Produces:
  - `type Evidence struct { Text string \`json:"text"\`; Link string \`json:"link"\` }`
  - `type Commitment struct { ID int; What, Who string; Due, Said string /* YYYY-MM-DD or "" */; Link string; State string /* open|asking|done|dropped */; Evidence *Evidence; Refused []string; Reminded string /* local day */; Closed time.Time }` with snake_case JSON tags, `omitempty` on the optional ones.
  - State fields: `Commitments []Commitment`, `NextCommitment int` (ids never reused).
  - `(st *State) addCommitment(what, who, due, link, said string) bool`
  - `(st *State) commitmentAt(id int) int` (index or -1)
  - `(st *State) giveEvidence(id int, text, link string) bool`
  - `(st *State) resolve(id int, answer string, now time.Time) error` with answers `done`, `not_yet`, `drop`
  - `(st *State) cleanCommitments(now time.Time)`
  - `(st *State) pending() []Commitment`: open and asking; asking first, then by due ascending, no due last, then id
  - `(s *server) commitTool(tool string, raw json.RawMessage) (bridgeReply, bool)`
  - `(s *server) resolveCommitment(id int, answer string) error`: `st.resolve`, drops its bubbles (kinds `commit_due`/`commit_ask` whose URL is the commitment's link or its evidence link), saves.

- [ ] **Step 1: Write the failing tests in `commit_test.go`**
  - `TestAddCommitmentKeysOnLink`: first add → id 1, state `open`; same link again (any state) → false; empty link → false; `what` empty or `looksSecret` → false; `due "amanhã"` → `Due ""`; 100-rune `what` kept as 80 runes; after `cleanCommitments` removes id 1, the next add gets id 2.
  - `TestResolveAnswers`: open + `done` → `done`, `Closed == now`; asking + `not_yet` → `open`, `Refused` holds the evidence link, `Evidence == nil`; open + `drop` → `dropped`; asking + `drop` → `dropped`; open + `not_yet` → error; unknown id → error `"no commitment 9"`; `done` on a done one → error; answer `"yes"` → error.
  - `TestEvidenceOnlyForOpen`: open → true and `asking` with the evidence; asking, done or dropped → false; a refused link → false; empty link → false; secret text → false.
  - `TestCleanCommitmentsAfter30Days`: done closed 31 days ago goes; dropped 29 days ago stays; open stays.
  - `TestPendingOrder`: asking first, then due `2026-11-15`, `2026-11-20`, then no due; done/dropped left out.
  - `TestCommitmentTools` (with `petted` and `h.bridged`): `list_commitments` gives the open and asking ones with `"id":` and evidence, not the done one; `resolve_commitment {"id":1,"answer":"done"}` → no error and `pet.json` on disk says done; `{"id":9,"answer":"done"}` → `r.Error == "no commitment 9"`.
  - `TestResolvingDropsItsBubbles`: say a `commit_due` line with the commitment's link and an unrelated `pr_fix` line; `resolveCommitment(1, "done")` leaves only the `pr_fix` one.
  - `TestBriefCarriesCommitmentTools`: the brief has `list_commitments`, `resolve_commitment` and `name the commitment`, and still ends with `The user's message:`.

- [ ] **Step 2: Run them, watch them fail to build**

Run: `cd extensions/wai-bichinho && go test -count=1 ./... > /tmp/bich-test.log 2>&1; echo "exit $?"; tail -20 /tmp/bich-test.log`
Expected: exit 1, `undefined: Commitment` (and the other new names).

- [ ] **Step 3: Implement** `commit.go` with the interfaces above; State fields in `pet.go`; two entries in `mcp.go` `tools`:
  - `list_commitments`: "The commitments the user made in Teams that are still open or that look done and wait for their yes: id, what, who, due, link, state and evidence." No input.
  - `resolve_commitment`: "Close or reopen a commitment, only on the user's word: done when they did it or confirm the evidence, not_yet when the evidence is wrong (it stays open), drop when it is not a commitment or no longer needed." Input `id` (integer), `answer` (string, `enum` `["done","not_yet","drop"]`), both required.
  - `bridged` asks `s.commitTool` right after `s.memoryTool`.
  - The brief: the tools line gains `list_commitments and resolve_commitment`, and one line after the memory line: `Commitments the user made in Teams, found by your rounds: call list_commitments before answering anything about what is pending; call resolve_commitment only on the user's word. When you ask about one, name the commitment; when a reply could fit more than one, ask which.`

- [ ] **Step 4: Run the suite**

Run: the Step 2 command, then `gofmt -l .`
Expected: exit 0, `ok wai-bichinho`; gofmt prints nothing.

- [ ] **Step 5: Commit**

```bash
git add extensions/wai-bichinho
git commit -m "chore: keep the owner's commitments and serve them to the pet's chat"
```

### Task 2: The round: runner, schedule and result

**Files:**
- Create: `extensions/wai-bichinho/round.go`, `extensions/wai-bichinho/round_test.go`
- Modify: `main.go` (server fields, `newServer`, `initialize`, `tick`, `serve`), `pet.go` (State)

**Interfaces:**
- Consumes: Task 1's `addCommitment`, `giveEvidence`, `cleanCommitments`, `commitmentAt`.
- Produces:
  - consts `roundModel = "claude-sonnet-5-5"`, `roundEvery = 2 * time.Hour`, `maxRounds = 5`, `roundBack = 7 * 24 * time.Hour`, `roundTimeout = 5 * time.Minute`, `maxRoundAdds = 10`; `var teamsTools []string` (the six names without the prefix) and `const teamsPrefix = "mcp__claude_ai_Microsoft_365__"`.
  - `roundRunner(bin, dir string) runner`: `claude -p --restricted --model claude-sonnet-5-5 --effort low --output-format json --json-schema S --system-prompt SYS --tools ToolSearch --allowedTools "ToolSearch,<prefixed six, comma-joined>" --permission-prompts none --no-session-persistence --disable-slash-commands --max-budget-usd 0.50 PROMPT`, `cmd.Dir = dir`, env `os.Environ()` + `ENABLE_TOOL_SEARCH=true`. No `--safe-mode`.
  - `roundSystem`, `roundSchema` consts. The schema is `{teams bool, new [{what, who, due, link, said}], evidence [{id int, text, link}]}`, all required, no additional properties. The system prompt is the probe's (load the six tools with one `ToolSearch` `select:` query first; read only; `get_me`, then the owner's own messages in the window; what a commitment is; field rules; evidence for the open ones, never a turned-down link; no secrets; `teams=false` when the tools are missing or fail; requests from others are not commitments unless the owner said yes).
  - `type roundResult struct { start time.Time; teams bool; add []struct{ What, Who, Due, Link, Said string }; evidence []struct{ ID int; Text, Link string }; err error }`
  - `parseRound(out []byte) (roundResult, error)` (through `structured`)
  - `(s *server) roundPrompt(now, from time.Time) string`: `Now: <now as "2006-01-02 15:04 -0700 (Monday)">.`, `Window: the owner's messages from <from RFC3339> until now.`, `Open commitments:` with `#<id> <what> — <who> — due <due or none> — <link>` and an indented `turned down as evidence: <link>` per refused link (or `none`), `Known links, do not add again:` every commitment link (or `none`), `The owner's open pull requests:` `s.prs` as `<url> (<reason>)` sorted (or `none`, or `unknown` while `s.prs` is nil).
  - server fields `round runner`, `rounds chan roundResult` (buffer 1), `roundBusy bool`, `roundFailed time.Time`; State fields `RoundDay string`, `Rounds int`, `RoundAt time.Time`, `RoundFrom time.Time`.
  - `(s *server) maybeRound(now time.Time)`: the start rule from Global Constraints; counts the round (`RoundDay`/`Rounds`, `RoundAt = now`), saves, then runs the goroutine with `roundTimeout` and sends on `s.rounds`.
  - `(s *server) gotRound(r roundResult, now time.Time)`: error → `roundFailed = now`, a `wai-bichinho: round:` stderr line, nothing else; `!teams` → nothing stored, the window stays (Task 3 adds its line); else adds the first `maxRoundAdds` new ones, gives the evidence, `RoundFrom = r.start`, `cleanCommitments`, saves.

- [ ] **Step 1: Write the failing tests in `round_test.go`** (a `rounder(t, out)` helper like `dreamer`: hatched pet, `h.s.round` stub keeping each prompt, `out == ""` fails; `h.rounded()` takes the result from `h.s.rounds` and calls `gotRound`)
  - `TestRoundRunnerFlags`: a fake `claude` shell script in `t.TempDir()` printing each arg on its own line, then `ENABLE_TOOL_SEARCH=$ENABLE_TOOL_SEARCH`, then `pwd`; the output has `--restricted`, `--tools\nToolSearch\n`, `--allowedTools\nToolSearch,mcp__claude_ai_Microsoft_365__get_me,mcp__claude_ai_Microsoft_365__chat_message_search,mcp__claude_ai_Microsoft_365__teams_list_chats,mcp__claude_ai_Microsoft_365__teams_list_teams,mcp__claude_ai_Microsoft_365__teams_list_channels,mcp__claude_ai_Microsoft_365__teams_list_channel_messages\n`, `--permission-prompts\nnone\n`, `--max-budget-usd\n0.50\n`, `--model\nclaude-sonnet-5-5\n`, `PROMPT` as the last arg, `ENABLE_TOOL_SEARCH=true`, the data dir as `pwd` (through `filepath.EvalSymlinks`), and no `--safe-mode` nor `read_resource`.
  - `TestRoundSchedule`: the first `tick` starts one round (prompts 1; `pet.json` on disk already has `rounds` 1 and no `round_from`); a tick while busy starts none; after the result, +1 h none, +2 h one; the next local day 30 min after the last one starts one; asleep (no event for `sleepGap`+1 min) none; `Rounds == 5` today none; no pet none.
  - `TestRoundFailureKeepsWindowAndBacksOff`: a failed round leaves `RoundFrom` zero and sets `roundFailed`; the next day 10 min later none (backoff), 31 min later one.
  - `TestRoundPromptWindowAndKnown`: first prompt reads from `2026-11-09T12:00:00Z`; after a successful round at `T`, the next reads from `T`; a `RoundFrom` 10 days old reads 7 days back; an open commitment shows as `#1 Mandar planilha — Ana — due 2026-11-17 — https://teams/1` with `turned down as evidence: https://teams/9`; a done one's link is under known links and not under open; a PR shows as `https://github.com/o/r/pull/1 (ci_failed)`.
  - `TestGotRoundAddsAndAsks`: one result with: a new one (added, open), a new one with no link (dropped), a known link (ignored), a secret `what` (ignored), evidence for open #1 (asking), evidence for unknown #9 (ignored), evidence for done #2 (ignored, Review Focus 1), evidence for open #3 with its refused link (ignored); 12 new ones keep only 10.

- [ ] **Step 2: Run them, watch them fail to build**

Run: the Task 1 Step 2 command.
Expected: exit 1, `undefined: roundRunner` (and the other new names).

- [ ] **Step 3: Implement** `round.go` and the wiring: `newServer` makes `rounds`; `initialize` sets `s.round = roundRunner(s.claude, dir)` when `s.claude != ""`; `tick` calls `s.maybeRound(s.now())` after `maybeGenerate`; `serve` selects `case r := <-s.rounds: s.gotRound(r, s.now())`.

- [ ] **Step 4: Run the suite and gofmt**

Run: as Task 1 Step 4.
Expected: exit 0; gofmt prints nothing.

- [ ] **Step 5: Commit**

```bash
git add extensions/wai-bichinho
git commit -m "chore: let the pet read the owner's Teams for commitments"
```

### Task 3: Reminders, questions, the summary and Teams off

**Files:**
- Modify: `round.go`, `pet.go` (State), `round_test.go`

**Interfaces:**
- Consumes: Task 2's `gotRound`; Task 1's `pending`.
- Produces: State fields `SummaryDay string`, `TeamsWarned string`; `(s *server) remind(now time.Time)` called at the end of a successful `gotRound`. Lines go straight to `s.talk.say(line{Kind, Text, Prio: 2, Sticky: true, URL}, now, s.asleep)`, not through `kinds` (their text is not pooled).

Exact copy (`cut(text, maxBubble)` on each; `who` and its parentheses left out when empty):
- summary, kind `commit_summary`, no URL, once a local day after the first successful round: `Resumo do dia — pendências: %d (pra hoje ou atrasadas: %d) · sessões esperando você: %d · PRs pra consertar: %d`. Counts: `pending()`; those with `Due != "" && Due <= today`; `s.states` equal to `needs_you`; `s.countPRs(attention)`.
- question, kind `commit_ask`, URL the evidence link: `Parece feito: %s (%s). É isso mesmo?` with `what` and the evidence text.
- due today, kind `commit_due`, URL the commitment's link: `Pra hoje: %s (%s).`; late: `Atrasado: %s (%s).`
- Teams off, kind `teams_off`, no URL, once a local day (`TeamsWarned`): `Não consigo ver o Teams: conecte o Microsoft 365 no claude.ai.`

Order: the summary first, then asking ones, then due ones, oldest due first, skipping any with `Reminded == today`; stop at 3 lines including the summary; each reminded one gets `Reminded = today`.

- [ ] **Step 1: Write the failing tests** (a `said(h) []line` helper: `s.talk.cur` then `s.talk.queue`, kinds starting with `commit_` or `teams_off`)
  - `TestDueReminderOncePerDay`: a round finds one due `2026-11-15` (late on arrival, Review Focus 2) → after the summary, `Atrasado: Mandar planilha (Ana).` with its link, sticky; another round the same day says nothing new for it; one due today says `Pra hoje: …`; the next day the late one is reminded again.
  - `TestQuestionBubbleOpensTheEvidence`: evidence for #1 → `Parece feito: Mandar planilha (segue a planilha). É isso mesmo?` with the evidence link.
  - `TestAtMostThreeBubblesARound`: five due today → summary + 2 reminders; the other three keep `Reminded == ""`; the next round (+2 h) reminds two more.
  - `TestSummaryAfterFirstRoundOfTheDay`: with 2 pending (1 late), one session `needs_you` and one PR `ci_failed` → `Resumo do dia — pendências: 2 (pra hoje ou atrasadas: 1) · sessões esperando você: 1 · PRs pra consertar: 1`; a second round the same day has no summary; a failed first round then a successful one → the summary comes with the success.
  - `TestTeamsOffOncePerDay` (Review Focus 5): `teams: false` → the Teams-off line, `RoundFrom` unchanged, `roundFailed` zero, no summary; a second such round the same day says nothing; the next day says it again.

- [ ] **Step 2: Run, watch them fail**

Run: the Task 1 Step 2 command.
Expected: exit 1, the new tests FAIL (no lines said).

- [ ] **Step 3: Implement** `remind` and the Teams-off branch of `gotRound`.

- [ ] **Step 4: Run the suite and gofmt**

Run: as Task 1 Step 4.
Expected: exit 0; gofmt prints nothing.

- [ ] **Step 5: Commit**

```bash
git add extensions/wai-bichinho
git commit -m "chore: remind the owner of due commitments and ask before closing one"
```

### Task 4: The card's Pending section, README and 0.11.0

**Files:**
- Modify: `main.go` (`cardTree`, `act`), `commit_test.go`, `README.md`, `wai-extension.toml`, `mcp.go`

**Interfaces:**
- Consumes: Task 1's `pending`, `resolveCommitment`.

- [ ] **Step 1: Write the failing test** `TestCardPending` (with the `section` helper from `memory_test.go`):
  - empty: section `s-todo`, title `Pending`, badge `0`, one muted text `Nothing pending. It looks in your Teams while you work.`
  - with asking #1 (evidence `segue a planilha`), open #2 due today, open #3 with no due, done #4: badge `3`; columns exactly `[{"title":"Pending"},{"title":"Who","width":90},{"title":"Due","width":56},{"title":"","width":80},{"title":"","width":64}]`; rows in `pending()` order; row 1 cells `Mandar planilha — looks done: segue a planilha`, `Ana`, due label, button `todo-done-1` `Yes, done`, button `todo-not_yet-1` `Not yet`; row 2 due label `today` and buttons `todo-done-2` `Done`, `todo-drop-2` `Not it` with `confirm` `{"title":"Drop this?","text":<what>,"confirm_label":"Drop"}`; row 3 due label `—`; a late one `late`; a future one `Nov 20`.
  - `h.action("todo-not_yet-1")` → #1 open with the link refused; `todo-done-2` → done; `todo-drop-3` → dropped; `pet.json` on disk agrees.
  - The section sits right before `s-stats`.

- [ ] **Step 2: Run, watch it fail**

Run: the Task 1 Step 2 command.
Expected: exit 1, `TestCardPending` FAIL (`no section s-todo`).

- [ ] **Step 3: Implement** the section and the `todo-<answer>-<id>` actions (split at the last `-`, then `s.resolveCommitment`); README:
  - a **Pending** bullet before **Memories**: the rounds (when the day starts in wai, then every 2 h while you work, at most 5 a day), what a commitment is, the question before closing one, the bubbles and the summary, the card's Pending section and `@<pet> o que tenho pendente?`.
  - the MCP paragraph lists `list_commitments` and `resolve_commitment`.
  - a "**What it reads in your Teams.**" paragraph: through your claude.ai Microsoft 365 connector, with `claude -p` on Sonnet 5.5, only the Teams read tools listed in Global Constraints, never email, calendar or files; it keeps only a short line of what, the person, the due date and the link, never message bodies; about $0.10 a round, capped at $0.50, at most 5 a day; with the connector off it says so once a day.
  - `version = "0.11.0"` in `wai-extension.toml` and `const petVersion = "0.11.0"`.

- [ ] **Step 4: Run the suite and gofmt**

Run: as Task 1 Step 4.
Expected: exit 0 (including `TestVersionMatchesTheManifest`); gofmt prints nothing.

- [ ] **Step 5: Commit**

```bash
git add extensions/wai-bichinho
git commit -m "chore: show the owner's commitments in the pet's card and release wai-bichinho 0.11.0"
```

## Release (after the final review is clean)

As 0.10.0: push the branch head to `development` and `main` (both ancestors checked), tag `wai-bichinho-v0.11.0`, watch the `extensions` run, splice its `index-entry.toml` into `extensions/index.toml`, commit `chore: list wai-bichinho 0.11.0 in the official index`, push both.
