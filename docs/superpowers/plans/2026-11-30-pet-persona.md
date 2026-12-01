# Pet Persona Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn the Bichinho from a Tamagotchi into an assistant: care goes, the four stats become one role text that feeds both the pooled lines and the `@` chat brief, Chaos sets the chatter gap, and the lines run on Haiku 5.5.

**Architecture:** Go extension in `extensions/wai-bichinho`, single serve loop. `role(p)` in `agent.go` replaces the threshold `traits`; `persona(p)` = role + line rules; `brief()` in `chat.go` embeds the role. `speech` gets a `gap` field set from Chaos. A `LinesV` version on the state drops pre-0.9.0 pools on load.

**Tech Stack:** Go (stdlib only), `go test`.

**Spec:** `docs/superpowers/specs/2026-11-30-pet-assistant-persona-design.md`

## Global Constraints

- Only the extension changes: wai-bichinho 0.9.0, extension API stays 1.15.
- An existing `pet.json` still loads; `fed_at`, `love` and `loved_at` are ignored.
- Pooled lines model: `claude-haiku-5-5`.
- Chatter gap: 30 min at Chaos 1 to 3 min at Chaos 10 (linear: `30 - 3·(chaos-1)` minutes).
- Stats: Focus (high: only work, short, only what is needed; low: chats and drifts), Calm (high: calm when things go wrong; low: dramatic), Chaos (high: comments on everything, all the time; low: speaks when something happens), Charm (high: gentle; low: grumpy, never offensive).
- No baby talk at any level. The role changes tone and length, never content or correctness.
- Commits: `chore:` (extension), no scope, no Co-Authored-By.
- Run tests from `extensions/wai-bichinho`: `go test ./...`.

## Review Focus

- A `pet.json` from 0.8.0 with `fed_at`/`love`/`loved_at` and stored pets in `past` loads, switches and hatches without panics or care lines.
- Old pools (no `lines_v`) holding baby talk are never picked after the update, even before Claude answers.
- A stat of 1 or 10 and a middle value (5) all appear in the role as numbers; Chaos out of range never yields a negative or zero gap.
- The `@` chat brief still ends with "The user's message:" so the chat's prompt layout holds.
- No stray reference to the removed kinds (`pet`, `feed`, `full`, `hungry`, `lonely`) in the schema sent to Claude.

---

### Task 1: Care goes

**Files:**
- Modify: `pet.go` (Pet fields `FedAt`, `Love`, `LovedAt`, `StoredAt` and their uses; `Hunger`, `Affection`, `Pet`, `Feed`; consts `hungerHours`, `loveHours`, `petLove`; `Use`, `Hatch`, `store`)
- Modify: `main.go` (`mood`: no `hungry`/`sad`; `artMood`: no `sad`; `menu`: no pet/feed; `cardTree`: no Hunger/Love kv, no Pet/Feed buttons, hatch button stays; `render`: no hungry/lonely detection; `act`: no `pet`/`feed`; startup seeding of `s.hungry`/`s.lonely`; the `server` fields `hungry`, `lonely`; the header comment)
- Modify: `lines.go` (drop `pet`, `feed`, `full`, `hungry`, `lonely` from `fallback` and `kinds`)
- Modify: `chat.go` only if it references removed names
- Test: `main_test.go`, `agent_test.go` (rewrite `TestHungerLoveAndLevels` as `TestLevelsAndEggs` keeping its level/egg/xp asserts; delete `TestRelaunchWhileHungryAndLonelyIsQuiet`; fix uses of `fallback["pet"]`)

**Interfaces:**
- Produces: `Pet{Name, Species, Shiny, Born, XP, Stats}` with no care fields; `kinds` without the five care kinds.

- [ ] **Step 1: Write the failing tests** in `main_test.go`:

```go
func TestCareIsGone(t *testing.T) {
	dir := t.TempDir()
	body := `{"pet":{"name":"Bolota","species":"tatu","born":"2026-11-01T00:00:00Z","fed_at":"2026-11-01T00:00:00Z","love":0,"loved_at":"2026-11-01T00:00:00Z","stats":[5,5,5,5]},"eggs":1,"seen":{},"past":[{"name":"Velho","species":"tatu","born":"2026-10-01T00:00:00Z","fed_at":"2026-10-01T00:00:00Z","stored_at":"2026-10-02T00:00:00Z"}]}`
	os.WriteFile(filepath.Join(dir, stateFile), []byte(body), 0o600)
	h := start(t, dir)
	if h.s.st.Pet == nil || h.s.st.Pet.Name != "Bolota" {
		t.Fatal("pet lost")
	}
	h.now = h.now.Add(time.Minute)
	if m := h.s.mood(h.now); m != "idle" {
		t.Errorf("mood %q, want idle", m)
	}
	h.s.tick()
	h.s.tick()
	if len(h.s.st.Diary) != 0 || h.s.talk.cur != nil {
		t.Errorf("care spoke: diary %v cur %v", h.s.st.Diary, h.s.talk.cur)
	}
	b, _ := json.Marshal([]any{h.s.menu(), h.s.cardTree(h.now)})
	for _, bad := range []string{`"feed"`, `"id":"pet"`, `"Hunger"`, `"Love"`} {
		if strings.Contains(string(b), bad) {
			t.Errorf("menu or card still has %s", bad)
		}
	}
	for _, k := range kinds {
		if slices.Contains([]string{"pet", "feed", "full", "hungry", "lonely"}, k.Kind) {
			t.Errorf("kind %s still there", k.Kind)
		}
	}
	if !h.s.st.Use(h.s.st.Past[0].Born.UnixNano(), h.now) || h.s.st.Pet.Name != "Velho" {
		t.Error("switching to a stored pet failed")
	}
}
```

Note: `menu()` items use `"id":"pet"` only for the Pet action; the dock's pixels node also has `"id": "pet"` but lives in `dockTree`, not in `menu()`/`cardTree()`. If `cardTree` still emits a node with id `pet` for another reason, narrow the assert to buttons.

- [ ] **Step 2: Run** `go test -run TestCareIsGone ./...` — Expected: FAIL (mood `hungry`/`sad`, menu has `feed`).

- [ ] **Step 3: Remove care** as listed in Files. `Use` keeps only the swap (no clock shift); `store` no longer sets `StoredAt`. Keep the `hungry` art in `art.go` untouched (unused sprite path, not worth touching). Fix compile errors in tests as listed.

- [ ] **Step 4: Run** `go vet ./... && go test ./...` — Expected: PASS.

- [ ] **Step 5: Commit** `git commit -am "chore: drop the pet's feeding, petting, hunger and love"`

### Task 2: One role text from the stats

**Files:**
- Modify: `agent.go` (replace `traits` and the stat/level parts of `persona` with `role`; `request` keeps mood and diary, drops its own stats line)
- Modify: `chat.go` (`brief` embeds `role(p)`)
- Test: `agent_test.go` (replace `TestPersonaFollowsStats`)

**Interfaces:**
- Produces: `func role(p *Pet) string` — creature (nature, rarity pride, shiny vanity, as today), then "You are the owner's assistant inside wai; talk like an assistant, never in baby talk.", then each stat as `<Name> <n>/10` with both ends from Global Constraints, then the anti-goal sentence ("Your temperament changes your tone and length, never what is true: you still report every problem and still answer right."). `persona(p)` = `role(p)` + the existing Rules paragraph minus "Keep it friendly.".

- [ ] **Step 1: Write the failing tests:**

```go
func TestRoleCarriesEveryStatWithBothEnds(t *testing.T) {
	r := role(petWith([4]int{1, 5, 10, 7}, 0))
	for _, want := range []string{"Focus 1/10", "Calm 5/10", "Chaos 10/10", "Charm 7/10",
		"only work", "drifts", "dramatic", "comments on everything", "speaks when something happens", "gentle", "grumpy", "never offensive",
		"never what is true"} {
		if !strings.Contains(r, want) {
			t.Errorf("role misses %q:\n%s", want, r)
		}
	}
	for _, xp := range []int{0, 10000} {
		if p := persona(petWith([4]int{5, 5, 5, 5}, xp)); strings.Contains(p, "baby talk:") || strings.Contains(p, "1 to 3 words") {
			t.Errorf("xp %d persona still has levels' talk: %s", xp, p)
		}
	}
}

func TestBriefCarriesTheRole(t *testing.T) {
	h := petted(t)
	b := h.s.brief()
	if !strings.Contains(b, role(h.s.st.Pet)) || !strings.HasSuffix(b, "The user's message:") {
		t.Errorf("brief:\n%s", b)
	}
}
```

- [ ] **Step 2: Run** `go test -run 'TestRole|TestBrief' ./...` — Expected: FAIL (`role` undefined).

- [ ] **Step 3: Implement `role`**, rewire `persona` and `brief` (the brief's first line becomes the role, then "You are feeling <mood>." and the rest unchanged).

- [ ] **Step 4: Run** `go test ./...` — Expected: PASS (update `TestPersonaUsesTheForm` only if its wording assert changed).

- [ ] **Step 5: Commit** `git commit -am "chore: give the pet one role from its stats, for lines and chat"`

### Task 3: Chaos sets the chatter gap, old pools go, Haiku, docs, 0.9.0

**Files:**
- Modify: `speech.go` (`chatterGap` const → `func chatterGap(chaos int) time.Duration`; `speech.gap` field used in `say`)
- Modify: `lines.go` (`sayURL` sets `s.talk.gap = chatterGap(p.Stats[2])` when a pet exists)
- Modify: `pet.go` (`State.LinesV int \`json:"lines_v,omitempty"\``; const `linesVersion = 2`)
- Modify: `main.go` `load` (pools with `LinesV != linesVersion` are dropped: `Lines = nil`, `LinesAt = time.Time{}`); `agent.go` `gotPools` sets `LinesV = linesVersion`; `model = "claude-haiku-5-5"` (drop the ponytail comment)
- Modify: `README.md` (drop **Care** and the frozen-hunger sentences; intro and **Talking** without hungry/lonely/petted/fed; a **Stats** bullet with the four meanings and that Chaos sets how often it chats, 30 min to 3 min; persona paragraph: Haiku 5.5, the stats also shape the `@` chat; no baby talk); `wai-extension.toml` `version = "0.9.0"`
- Test: `speech_test.go`, `agent_test.go`

**Interfaces:**
- Consumes: `Pet.Stats` order `[Focus, Calm, Chaos, Charm]` (`statNames`).
- Produces: `func chatterGap(chaos int) time.Duration`, clamped to Chaos 1..10; `speech.gap`.

- [ ] **Step 1: Write the failing tests:**

```go
func TestChatterGapFollowsChaos(t *testing.T) {
	for chaos, want := range map[int]time.Duration{1: 30 * time.Minute, 5: 18 * time.Minute, 10: 3 * time.Minute, 0: 30 * time.Minute, 11: 3 * time.Minute} {
		if got := chatterGap(chaos); got != want {
			t.Errorf("chatterGap(%d) = %v, want %v", chaos, got, want)
		}
	}
}

func TestOldPoolsAreDroppedOnLoad(t *testing.T) {
	dir := t.TempDir()
	body := `{"pet":{"name":"Bolota","species":"tatu","born":"2026-11-01T00:00:00Z","stats":[5,5,5,5]},"eggs":0,"seen":{},"lines":{"turn_done":["Nenê fez!"]},"lines_born":"2026-11-01T00:00:00Z","lines_at":"2026-11-16T11:59:00Z"}`
	os.WriteFile(filepath.Join(dir, stateFile), []byte(body), 0o600)
	h := start(t, dir)
	if got := h.s.pick("turn_done"); got == "Nenê fez!" {
		t.Error("old pool still picked")
	}
	calls := 0
	h.s.run = func(ctx context.Context, system, prompt, schema string) ([]byte, error) { calls++; return nil, errors.New("x") }
	h.s.maybeGenerate(h.now)
	<-h.s.gen
	if calls != 1 {
		t.Error("old pools did not ask for new ones")
	}
}
```

Also update `TestChatterLimitedAndQuietAsleep` to `sp := speech{gap: 15 * time.Minute}` (and `sl` likewise) and add to `TestPoolsRefreshOnLevelAndAge` (or a new test) that a successful `gotPools` stores `LinesV == linesVersion` and the pools then survive a reload.

- [ ] **Step 2: Run** `go test -run 'TestChatterGap|TestOldPools' ./...` — Expected: FAIL.

- [ ] **Step 3: Implement** as listed in Files.

- [ ] **Step 4: Run** `go vet ./... && go test ./...` — Expected: PASS. Then `grep -n "hungry\|lonely\|Feed\|petted\|baby" README.md lines.go agent.go chat.go` — Expected: no care or baby-talk mentions (art.go may still have `hungry`).

- [ ] **Step 5: Commit** `git commit -am "chore: release the assistant persona as wai-bichinho 0.9.0"`

### Task 4: Release wai-bichinho 0.9.0

Not TDD: follow `CLAUDE.md` (Release) and the memory notes on releasing from a worktree.

- [ ] `git fetch origin && git log --oneline -5 origin/development`; rebase or merge `origin/development` into the branch if it moved (extension-only conflicts expected none).
- [ ] `git merge-base --is-ancestor origin/main HEAD && git merge-base --is-ancestor origin/development HEAD`, then `GH_TOKEN=$(gh auth token -u Guilbritto) git push origin HEAD:development HEAD:main` (use the token via the credential the repo already uses if plain push works).
- [ ] Tag and push `wai-bichinho-v0.9.0`; watch `extension-release.yml` (`gh run watch`, then check every job's conclusion).
- [ ] Update `extensions/index.toml` for 0.9.0 (version, description, the four package URLs and sha256 from the release assets), commit `chore: list wai-bichinho 0.9.0 in the official index`, push to development and main the same way.
