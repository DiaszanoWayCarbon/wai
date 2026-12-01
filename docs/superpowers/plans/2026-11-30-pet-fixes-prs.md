# Pet Fixes PRs Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On the owner's yes, the pet opens a background wai session that fixes one of their PRs needing attention, then reports in a bubble and in a new card section (wai-bichinho 0.12.0, built, not released).

**Architecture:** A new `fix.go` keeps the fixes in the house state (`State.Fixes`, the last per PR) and drives one fix session at a time through the calls the `@` chat already uses (`sessions/open`, `sessions/read`, `sessions/show`, `sessions/cancel`, `event/turn_ended`, `sessions/list`). Every change runs on the serve goroutine. Calls about a fix carry `pendingCall.fix` (the PR's URL), so `answered` routes them to the fix code before the chat's.

**Tech Stack:** Go 1.23 (no `omitzero`), the wai extension API 1.15 (unchanged).

**Spec:** docs/superpowers/specs/2026-11-30-pet-fixes-prs-design.md

## Global Constraints

- wai-bichinho 0.12.0; the API stays 1.15; only `extensions/wai-bichinho` changes. **Do not release**: the owner reviews the spec first.
- A fix starts only on the owner's yes: the card's Fix button (with a confirm) or the `fix_pr` tool. The brief tells the agent to call it only for a PR the owner asked to fix.
- Fixable PRs are only those in `s.prs` with `attention(reason)`.
- One fix at a time. At most 3 a local day, counted once `sessions/open` succeeded.
- The fix prompt forbids merge, deploy, force-push, deleting a branch and removing a feature. It says "when unsure, stop and explain" and "do not use the bichinho tools".
- Only the first turn of the fix session counts. Later turns belong to the owner.
- Bubbles are pt-BR; the card is English (the 0.10.0 and 0.11.0 rulings).
- Copy (pt-BR, exact):
  - refusal while running: `já estou corrigindo o PR %s`
  - over the day's limit: `já corrigi 3 PRs hoje; amanhã eu corrijo mais`
  - not fixable: `%s não é um PR seu que precisa de conserto`
  - report: `Corrigi o PR %s: %s` / `Não consegui corrigir o PR %s: %s`
  - waiting on the owner: `A correção do PR %s precisa de você.`
  - the offer appended to `pr_fix`: `Quer que eu corrija? Me chame no cartão ou com @%s.`
- `%s` for a PR is `prName(url)`: `repo#N` from `https://github.com/<owner>/<repo>/pull/<N>`, else the URL.
- Commits use `chore:`, with no scope and no Co-Authored-By.

## Review Focus

1. Two yeses while `sessions/open` is still in flight (a double click, or the card and `@` at once): the second is refused, and only one session opens. (Task 1, `TestFixOneAtATime`.)
2. Cancel while `sessions/open` is in flight: the session that opens later is cancelled at once and the fix stays cancelled. (Task 2, `TestCancelWhileOpening`.)
3. The owner takes over the fix session after the report: their turns give no report, and the session counts as theirs again (states, XP). (Task 2, `TestOnlyTheFirstTurnReports`.)
4. The pet restarts mid-fix: a fix whose session is gone is cancelled on the first `sessions/list`, which frees the one-at-a-time limit, and a live session still reports. (Task 2, `TestRestartMidFix`.)
5. The digest never reads the pet's fix prompt as the owner's words. (Task 2, `TestDigestSkipsFixSessions`.)

---

### Task 1: Fixes, the start and its limits, `fix_pr`

**Files:**
- Create: `extensions/wai-bichinho/fix.go`, `extensions/wai-bichinho/fix_test.go`
- Modify: `pet.go` (State), `chat.go` (`pendingCall`, `answered`, `brief`), `tools.go` (`bridged`), `mcp.go` (tool list), `mcp_test.go` (pinned tool list)

**Interfaces:**
- Produces:
  ```go
  type Fix struct {
      URL     string    `json:"url"`
      Reason  string    `json:"reason"`
      Agent   string    `json:"agent,omitempty"`
      Session string    `json:"session,omitempty"`
      State   string    `json:"state"` // running | fixed | failed | cancelled
      Report  string    `json:"report,omitempty"` // the report's first line
      Started time.Time `json:"started"`
  }
  // State: Fixes []Fix `json:"fixes,omitempty"` (kept across pets, newest last, one per URL, at most maxFixes = 20),
  //        FixDay string `json:"fix_day,omitempty"`, FixesToday int `json:"fixes_today,omitempty"`
  // pendingCall: fix string // the PR whose fix the call is about
  func prName(url string) string
  func (st *State) fixing() *Fix                    // the running one, or nil
  func (st *State) fixOf(url string) *Fix           // the last fix of url, or nil
  func fixPrompt(url, reason string) string
  func (s *server) startFix(url string) error       // checks, records the fix as running (no session yet), sends sessions/open with pendingCall{fix: url}, saves
  func (s *server) fixAnswered(call pendingCall, m message) // every answer to a call with fix != ""
  func (s *server) endFix(f *Fix, state, report string, bubble bool) // sets state and report, says the report bubble, notes the diary, drops fix_needs, saves
  ```

- [ ] **Step 1: Write the failing tests** in `fix_test.go`. Use the helper `fixable(t) *harness` = `petted(t)` with `s.prs = {"https://github.com/o/inventories/pull/812": "ci_failed", "https://github.com/o/wai/pull/430": "conflict", "https://github.com/o/front/pull/77": "approved"}`, and `opened(h, url, agent, session)`, which answers the last `sessions/open` the pet wrote (find it in the harness output by method, answer by its id).
  - `TestPrName`: `https://github.com/o/inventories/pull/812` → `inventories#812`; `https://example.com/x` → itself.
  - `TestFixPromptSaysTheRules`: for `ci_failed` the prompt contains the URL, `gh pr checks`, `git worktree`, `Never merge, deploy, force-push, delete a branch or remove a feature`, `stop and explain`, `Do not use the bichinho tools`, `Não consegui` and `Parei`. For `conflict` it contains `merge the base branch in; never rebase`. For `changes_requested` it contains `review`.
  - `TestStartFixRefusals`:
    - `startFix` of the approved PR → error `front#77 não é um PR seu que precisa de conserto`.
    - an unknown URL → the same kind of error.
    - no `sessions/open` was written.
  - `TestFixOneAtATime` (Review Focus 1):
    - `startFix(812)` → nil. One `sessions/open` with `background: true`, `send: true` and a prompt starting with `fixPrompt`'s text; the fix is `running` with an empty session.
    - `startFix(430)` before the answer → `já estou corrigindo o PR inventories#812`; still one `sessions/open`.
    - `opened` → the fix has its agent and session, `FixesToday == 1`, and the diary's last note is `started fixing PR inventories#812`.
  - `TestThreeFixesADay`:
    - Three fixes, each opened and then ended with `endFix(…, "fixed", "ok", false)` → `FixesToday == 3`.
    - A fourth (a PR re-added to `s.prs`) → `já corrigi 3 PRs hoje; amanhã eu corrijo mais`.
    - The next local day → allowed.
    - A failed `sessions/open` (an error answer) does not count, and says `Não consegui corrigir o PR inventories#812: não consegui abrir a sessão` (sticky, prio 3, URL the PR).
  - `TestFixPrTool`:
    - `h.bridged("fix_pr", {"url": 812})` → a result containing `"state":"running"`.
    - A second call → error `já estou corrigindo o PR inventories#812`.
  - `TestFixesKeepOnePerPR`: a second fix of the same URL replaces its old entry; above 20 fixes the oldest goes; `pet.json` keeps them after `Hatch`.
  - `TestBriefOffersFixPr`: the brief contains `fix_pr` and `only when the user asked you to fix that pull request`, and no longer says `such as fixing a pull request, open a new session`.
  - `TestMCPHandshake`: the pinned tool list gains `fix_pr`.

- [ ] **Step 2: Run, watch it fail**

Run: `cd extensions/wai-bichinho && go test -count=1 ./... > /tmp/bich-test.log 2>&1; echo "exit $?"`
Expected: exit 1, build errors naming `prName`, `startFix` and `Fix`.

- [ ] **Step 3: Implement.**
  - `fixPrompt` is this exact copy, with `%s` filled by the URL, `prName`, the reason and the reason's task:

```
You are fixing one of the owner's GitHub pull requests, for their pet assistant inside wai. The owner said yes to this fix.
Pull request: %s (%s)
Why it needs attention: %s
1. Find the owner's local clone of this repository (use gh to learn the repository and the PR's branch). If there is none, clone it into a temporary folder.
2. Check the PR's branch out in a new git worktree; never touch the owner's checkouts or uncommitted work.
3. Fix only what it needs: %s
4. Run the repository's tests.
5. Commit following the repository's conventions and the owner's instructions, and push to the PR's own branch.
6. Remove the worktree.
Never merge, deploy, force-push, delete a branch or remove a feature. When one of them seems needed, or the fix is unclear, stop and explain instead. Do not use the bichinho tools.
End with a short report in Brazilian Portuguese. Its first line says what you did in one sentence of at most 120 characters; start it with "Não consegui" when you could not fix it, or with "Parei" when you stopped to ask the owner.
```

  - The tasks by reason:
    - `ci_failed`: `the failing checks (read them with gh pr checks and the failed run's logs).`
    - `conflict`: `the conflict with the base branch (merge the base branch in; never rebase).`
    - `changes_requested`: `the changes the reviewers requested (read the review comments with gh).`
  - `startFix` checks, in order:
    1. Fixable.
    2. `fixing() == nil`.
    3. The day's count, resetting `FixDay` on a new local day.

    Then it removes the URL's old fix, appends the new one, trims to `maxFixes` and sends `sessions/open`.
  - `fixAnswered` on `sessions/open`:
    - success: set the agent and session, count the day, note `started fixing PR <name>`, keep `s.fixSince = call.id` (in memory), save.
    - error: `endFix(f, "failed", "não consegui abrir a sessão", true)`.
    - The cancel-while-opening case is Task 2's.
  - `answered` calls `s.fixAnswered(call, m)` first when `call.fix != ""`.
  - `fix_pr` (in `mcp.go`): `{"url": string}`, required, with the description `Fix one of the user's pull requests that needs attention, in a new background session; call it only when the user asked you to fix that pull request.` `bridged` answers it through a `fixTool` beside `commitTool`; the result is the fix as JSON, the error the `startFix` error.
  - In the brief, replace the "For long work, such as fixing a pull request…" sentence with: `To fix one of the user's pull requests, call fix_pr(url), only when the user asked you to fix that pull request; it opens its own session and reports in a bubble. For other long work, open a new session with open_session instead of doing it here, so you stay free to answer.` Also add `fix_pr` to the tool list.

- [ ] **Step 4: Run the suite and gofmt**

Run: Step 2's command, then `gofmt -l .`
Expected: exit 0; gofmt prints nothing.

- [ ] **Step 5: Commit**

```bash
git add extensions/wai-bichinho
git commit -m "chore: let the pet start a fix session for the owner's PR on their yes"
```

### Task 2: The fix session's life

**Files:**
- Modify: `fix.go`, `fix_test.go`, `main.go` (`handle`: `event/turn_ended`, `event/session_state`; `tick`), `chat.go` (`answered`'s `sessions/list`, `clickShow`), `dream.go`

**Interfaces:**
- Consumes: Task 1's `Fix`, `fixing`, `endFix`, `fixAnswered`, `pendingCall.fix`, `s.fixSince`.
- Produces: `func (s *server) fixOwn(agent, session *string) bool` (the running fix's session); `func (s *server) cancelFix(url string)`; `func (s *server) fixTurnEnded(reason string)`.

- [ ] **Step 1: Write the failing tests** in `fix_test.go`:
  - `TestFixReport`:
    - `turn_ended` `end_turn` for the fix session → one `sessions/read` with `limit` 500 and `pendingCall.fix`.
    - Its answer with items `[user prompt, agent "Ajustei o teste quebrado e fiz push.\n\nDetalhes…"]` → fix `fixed`, `Report == "Ajustei o teste quebrado e fiz push."`.
    - The bubble is `Corrigi o PR inventories#812: Ajustei o teste quebrado e fiz push.`: kind `fix_done`, prio 3, sticky, URL the PR.
    - The diary's last note is `fixed PR inventories#812`, and no XP was given.
    - A first line starting `Não consegui` or `Parei` → `failed`, bubble `Não consegui corrigir o PR inventories#812: <line>`, note `could not fix PR inventories#812`.
    - Reason `max_tokens` reads too.
    - Reason `refusal` → `failed`, report `o agente parou (refusal)`, with a bubble.
    - Reason `cancelled` → `cancelled`, no bubble.
    - A read that errors → `failed`, report `não consegui ler o relatório`, with a bubble.
  - `TestOnlyTheFirstTurnReports` (Review Focus 3): after the report, another `turn_ended` for that session gives no `fix_done` and gives the usual turn XP. Its `session_state` goes into `s.states`.
  - `TestFixNeedsYou`:
    - `session_state` `needs_you` for the running fix → not in `s.states`, and the line `A correção do PR inventories#812 precisa de você.`: kind `fix_needs`, prio 3, sticky, `Show`. No `needs_you` line.
    - Clicking it → `sessions/show` of the fix session.
    - Back to `working` → the `fix_needs` line is dropped.
  - `TestCancelFix`: the action `fix-cancel-<url>` → `sessions/cancel` of the fix session, fix `cancelled`, no bubble. The later `turn_ended` `cancelled` changes nothing.
  - `TestCancelWhileOpening` (Review Focus 2): cancel before `sessions/open` answers → fix `cancelled`. The answer then makes the pet send `sessions/cancel` for the new session; the fix stays `cancelled` and `FixesToday` stays 0.
  - `TestRestartMidFix` (Review Focus 4):
    - A `pet.json` with a running fix (agent `claude`, session `s9`), loaded by a new harness.
    - The `initialize` `sessions/list` without `s9` → `cancelled`, no bubble, and `startFix` works again.
    - With `s9` listed → still running, and a `turn_ended` `end_turn` for it reports.
  - `TestSessionGoneMidFix`: a later `sessions/list` (its call id above `fixSince`) without the session → `cancelled`, no bubble. While a fix runs, `tick` asks `sessions/list` every `listEvery` ticks even when `s.states` is empty.
  - `TestDigestSkipsFixSessions` (Review Focus 5): the digest's `sessions/list` includes the fix session (running, or an ended fix still in `Fixes`) → no `sessions/read` for it, and nothing from it reaches the dream prompt.

- [ ] **Step 2: Run, watch it fail**

Run: Task 1's Step 2 command.
Expected: exit 1, build errors naming `fixOwn` and `cancelFix`.

- [ ] **Step 3: Implement.**
  - `handle`:
    - `event/turn_ended`: `fixOwn` → `fixTurnEnded`, then return before `TurnEnded`.
    - `event/session_state`: `fixOwn` → `needs_you` says `fix_needs`, any other state drops it. Nothing goes into `s.states`.
  - `fixTurnEnded`:
    - `end_turn` and `max_tokens` read the session.
    - `cancelled` → `endFix(…, "cancelled", "", false)`.
    - Anything else → `endFix(…, "failed", "o agente parou (<reason>)", true)`.
  - `fixAnswered` on `sessions/read`: the last `agent` item with text. Its `firstLine` is the report; `failed` when it starts with `Não consegui` or `Parei`. No agent text counts as a failed read.
  - `fixAnswered` on `sessions/open` for a fix no longer running: send `sessions/cancel` to the new session; do not count it.
  - `fixAnswered` on `sessions/show` and `sessions/cancel` errors: ignore them.
  - `cancelFix`: when the fix has a session, send `sessions/cancel` (`pendingCall{fix: url}`); then `endFix(…, "cancelled", "", false)`.
  - The `fix-cancel-` prefix in `act` calls `cancelFix`. The `fix-start-`/`fix-show-` prefixes are Task 3's.
  - `answered`'s `sessions/list`:
    - Leave the running fix's session out of `states`.
    - A running fix whose session is missing → `endFix(…, "cancelled", "", false)`. That counts only when `call.id > s.fixSince` or the session is empty. `fixSince` is 0 after a restart.
  - `tick`: ask `sessions/list` when `len(s.states) > 0 || s.st.fixing() != nil`.
  - `clickShow`: a `fix_needs` line shows the running fix's session.
  - `dream.go`: skip sessions that any `Fixes` entry names: no read and no cursor.

- [ ] **Step 4: Run the suite, `-race` on the fix tests, gofmt**

Run: Step 2's command; `go test -race -count=1 -run Fix ./...`; `gofmt -l .`
Expected: exit 0; ok; nothing.

- [ ] **Step 5: Commit**

```bash
git add extensions/wai-bichinho
git commit -m "chore: report the pet's PR fix and let the owner cancel or take it over"
```

### Task 3: The offer, the card's Fixes section, README and 0.12.0

**Files:**
- Modify: `main.go` (`gotPRs`'s `pr_fix`, `cardTree`, `act`), `fix.go`, `fix_test.go`, `README.md`, `wai-extension.toml`, `mcp.go` (`petVersion`)

**Interfaces:**
- Consumes: Task 1's `startFix`, `fixOf`, `prName`; Task 2's `cancelFix`.

- [ ] **Step 1: Write the failing tests:**
  - `TestPrFixOffers`: a PR turning `ci_failed` says a `pr_fix` line that ends with ` Quer que eu corrija? Me chame no cartão ou com @<mentionName>.` and is at most 140 runes. With a 140-rune pool line, the pool part is cut with `…` and the offer stays whole.
  - `TestCardFixes` (with `section`):
    - Empty: section `s-fix`, title `Fixes`, badge `0`, muted text `No PR needs a fix.`
    - Columns exactly `[{"title":"Pull request","width":120},{"title":"Status"},{"title":"","width":64},{"title":"","width":96}]`.
    - Row order: the running fix first, then the PRs needing attention by URL, then ended fixes of PRs no longer needing attention, newest first.
    - Status:
      - running: `fixing…`
      - attention: `CI failed` / `conflict` / `changes requested`; with an ended fix, followed by ` · ` and that fix's status
      - ended: `fixed: <report>` / `couldn't fix: <report>` / `cancelled`
    - Buttons:
      - running: `fix-cancel-<url>` `Cancel` and `fix-show-<url>` `Open session`
      - attention, not running: `fix-start-<url>` `Fix` with `confirm` `{"title":"Fix this PR?","text":"A background session fixes <name> and pushes to its branch. It never merges or deploys.","confirm_label":"Fix"}`, then `fix-show-<url>` `Open session` when an ended fix has a session, else `""`
      - ended: `""`, then `fix-show-<url>` `Open session`
    - Badge = the PRs needing attention.
    - The section sits right after `s-todo`.
    - `fix-start-<url>` starts a fix.
    - A refused start says its error in a `fix_refused` bubble: prio 2, not sticky.
    - `fix-show-<url>` sends `sessions/show` for that fix's session with `pendingCall.fix`, and a failed show does not retry the chat's.
- [ ] **Step 2: Run, watch it fail**

Run: Task 1's Step 2 command.
Expected: exit 1, `TestCardFixes` FAIL `no section s-fix`, and `TestPrFixOffers` FAIL.

- [ ] **Step 3: Implement** the offer (in `gotPRs`, where `pr_fix` is said):

  ```go
  cut(pick, maxBubble-len(offer)-1) + " " + offer
  ```

  Measure `offer` in runes. Then add the section, the `fix-start-`/`fix-show-` actions, and in the README:
  - a **Fixes** bullet after **PRs**:
    - the offer
    - Fix (with its confirm) or `@<name> corrige o PR …`
    - the background session you can watch and take over
    - the report bubble
    - one at a time, at most 3 a day
    - the section
  - `fix_pr` in the MCP paragraph
  - a "**What a fix may do.**" paragraph:
    - your default agent, in a new git worktree of your clone (or a temporary clone)
    - it pushes to the PR's own branch only
    - it never merges, deploys, force-pushes, deletes a branch or removes a feature
    - it stops and explains when unsure
    - your agent's permission prompts still apply, and the pet tells you when the fix waits for you
  - `version = "0.12.0"` and `const petVersion = "0.12.0"`.

- [ ] **Step 4: Run the suite and gofmt**

Run: as Task 1's Step 4.
Expected: exit 0, including `TestVersionMatchesTheManifest`; gofmt prints nothing.

- [ ] **Step 5: Commit**

```bash
git add extensions/wai-bichinho
git commit -m "chore: offer PR fixes in the pet's bubble and card, wai-bichinho 0.12.0"
```

## Not released

After the final review is clean, the branch keeps 0.12.0 unreleased. The owner reviews the spec, then it ships the 0.11.0 way.
