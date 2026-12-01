package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
)

// rounder is a hatched pet whose rounds answer *out ("" fails) and keep their prompts.
func rounder(t *testing.T) (*harness, *[]string, *string) {
	h := petted(t)
	h.s.talk.cur, h.s.talk.queue = nil, nil
	prompts, out := &[]string{}, new(string)
	h.s.round = func(ctx context.Context, system, prompt, schema string) ([]byte, error) {
		if system != roundSystem || schema != roundSchema {
			t.Errorf("round asked with another system or schema")
		}
		*prompts = append(*prompts, prompt)
		if *out == "" {
			return nil, errors.New("exit status 1")
		}
		return []byte(*out), nil
	}
	return h, prompts, out
}

// rounded waits for the round's result and hands it to the pet.
func (h *harness) rounded() {
	h.t.Helper()
	select {
	case r := <-h.s.rounds:
		h.s.gotRound(r, h.now)
	case <-time.After(5 * time.Second):
		h.t.Fatal("no round result")
	}
}

// at moves the clock to t, with an event so the pet is awake.
func (h *harness) at(t time.Time) {
	h.now, h.s.lastEvent = t, t
}

func onDisk(t *testing.T, h *harness) State {
	t.Helper()
	raw, err := os.ReadFile(h.s.path)
	if err != nil {
		t.Fatal(err)
	}
	var st State
	json.Unmarshal(raw, &st)
	return st
}

const noneFound = `{"teams":true,"new":[],"evidence":[]}`

func TestRoundRunnerFlags(t *testing.T) {
	bin := filepath.Join(t.TempDir(), "claude")
	os.WriteFile(bin, []byte("#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done\necho \"ENABLE_TOOL_SEARCH=$ENABLE_TOOL_SEARCH\"\npwd -P\n"), 0o755)
	dir := t.TempDir()
	raw, err := roundRunner(bin, dir)(context.Background(), "SYS", "PROMPT", "SCHEMA")
	if err != nil {
		t.Fatal(err)
	}
	got := string(raw)
	phys, _ := filepath.EvalSymlinks(dir)
	for _, want := range []string{"-p\n--restricted\n", "--model\nclaude-sonnet-5-5\n", "--tools\nToolSearch\n",
		"--allowedTools\nToolSearch,mcp__claude_ai_Microsoft_365__get_me,mcp__claude_ai_Microsoft_365__chat_message_search,mcp__claude_ai_Microsoft_365__teams_list_chats,mcp__claude_ai_Microsoft_365__teams_list_teams,mcp__claude_ai_Microsoft_365__teams_list_channels,mcp__claude_ai_Microsoft_365__teams_list_channel_messages\n",
		"--permission-prompts\nnone\n", "--max-budget-usd\n0.50\n", "--json-schema\nSCHEMA\n", "--system-prompt\nSYS\n",
		"\nPROMPT\nENABLE_TOOL_SEARCH=true\n" + phys + "\n"} {
		if !strings.Contains(got, want) {
			t.Errorf("misses %q in:\n%s", want, got)
		}
	}
	for _, never := range []string{"--safe-mode", "read_resource"} {
		if strings.Contains(got, never) {
			t.Errorf("has %s", never)
		}
	}
	if !strings.Contains(roundSystem, `"select:`+strings.Join(teamsAllowed()[1:], ",")+`"`) {
		t.Errorf("the system prompt does not load the six tools:\n%s", roundSystem)
	}
}

func TestRoundSchedule(t *testing.T) {
	h, prompts, out := rounder(t)
	*out = dreamOut(noneFound)
	first := h.now
	h.s.tick()
	if st := onDisk(t, h); st.Rounds != 1 || !st.RoundFrom.IsZero() {
		t.Fatalf("disk before the result: rounds %d from %v", st.Rounds, st.RoundFrom)
	}
	h.s.tick()
	h.rounded()
	if h.s.st.Rounds != 1 || len(*prompts) != 1 || !h.s.st.RoundFrom.Equal(first) {
		t.Fatalf("busy: rounds %d prompts %d from %v", h.s.st.Rounds, len(*prompts), h.s.st.RoundFrom)
	}
	h.at(first.Add(time.Hour))
	h.s.tick()
	if h.s.st.Rounds != 1 {
		t.Fatal("a round within 2 h")
	}
	h.at(first.Add(2 * time.Hour))
	h.s.tick()
	h.rounded()
	if h.s.st.Rounds != 2 {
		t.Fatal("no round after 2 h")
	}
	h.s.st.RoundAt = time.Date(2026, 11, 16, 23, 50, 0, 0, time.UTC)
	h.at(time.Date(2026, 11, 17, 0, 20, 0, 0, time.UTC))
	h.s.tick()
	h.rounded()
	if h.s.st.Rounds != 1 || h.s.st.RoundDay != "2026-11-17" {
		t.Fatalf("new day: rounds %d day %s", h.s.st.Rounds, h.s.st.RoundDay)
	}
	h.now = h.now.Add(3 * time.Hour) // no event: asleep
	h.s.tick()
	if h.s.st.Rounds != 1 {
		t.Fatal("a round while asleep")
	}
	h.s.st.Rounds = maxRounds
	h.at(h.now.Add(2 * time.Hour))
	h.s.tick()
	if h.s.st.Rounds != maxRounds {
		t.Fatal("a sixth round")
	}

	e := start(t, t.TempDir()) // no pet
	e.s.round = h.s.round
	e.s.tick()
	if e.s.st.Rounds != 0 {
		t.Error("a round with no pet")
	}
}

func TestRoundFailureKeepsWindowAndBacksOff(t *testing.T) {
	h, _, _ := rounder(t)
	failed := time.Date(2026, 11, 16, 23, 50, 0, 0, time.UTC)
	h.at(failed)
	h.s.tick()
	h.rounded()
	if !h.s.st.RoundFrom.IsZero() || !h.s.roundFailed.Equal(failed) {
		t.Fatalf("from %v failed %v", h.s.st.RoundFrom, h.s.roundFailed)
	}
	h.at(failed.Add(10 * time.Minute))
	h.s.tick()
	if h.s.st.RoundDay != "2026-11-16" {
		t.Fatal("a round within the backoff")
	}
	h.at(failed.Add(31 * time.Minute))
	h.s.tick()
	h.rounded()
	if h.s.st.RoundDay != "2026-11-17" || h.s.st.Rounds != 1 {
		t.Errorf("after the backoff: day %s rounds %d", h.s.st.RoundDay, h.s.st.Rounds)
	}
}

func TestRoundPromptWindowAndKnown(t *testing.T) {
	h, prompts, out := rounder(t)
	*out = dreamOut(noneFound)
	h.s.st.addCommitment("Mandar planilha", "Ana", "2026-11-17", "https://teams/1", "")
	h.s.st.Commitments[0].Refused = []string{"https://teams/9"}
	h.s.st.addCommitment("Ligar pro Caio", "Caio", "", "https://teams/2", "")
	h.s.st.resolve(2, "done", h.now)
	h.s.prs = map[string]string{"https://github.com/o/r/pull/1": "ci_failed"}
	h.s.tick()
	h.rounded()
	p := (*prompts)[0]
	for _, want := range []string{"Now: 2026-11-16 12:00 +0000 (Monday).", "Window: the owner's messages from 2026-11-09T12:00:00Z until now.",
		"#1 Mandar planilha — Ana — due 2026-11-17 — https://teams/1\n  turned down as evidence: https://teams/9",
		"Known links, do not add again:\nhttps://teams/1\nhttps://teams/2", "https://github.com/o/r/pull/1 (ci_failed)"} {
		if !strings.Contains(p, want) {
			t.Errorf("first prompt misses %q:\n%s", want, p)
		}
	}
	if strings.Contains(p, "#2 ") {
		t.Errorf("a done one is open:\n%s", p)
	}
	second := h.now.Add(2 * time.Hour)
	h.at(second)
	h.s.tick()
	h.rounded()
	if p := (*prompts)[1]; !strings.Contains(p, "from 2026-11-16T12:00:00Z until") {
		t.Errorf("second window:\n%s", p)
	}
	h.s.st.RoundFrom = second.AddDate(0, 0, -10)
	h.at(second.Add(2 * time.Hour))
	h.s.tick()
	h.rounded()
	if p := (*prompts)[2]; !strings.Contains(p, "from 2026-11-09T16:00:00Z until") {
		t.Errorf("clamped window:\n%s", p)
	}
}

func TestGotRoundAddsAndAsks(t *testing.T) {
	h, _, out := rounder(t)
	st := &h.s.st
	st.addCommitment("Mandar planilha", "Ana", "2026-11-17", "https://teams/1", "")
	st.addCommitment("Ligar pro Caio", "Caio", "", "https://teams/2", "")
	st.addCommitment("Revisar doc", "Bia", "", "https://teams/3", "")
	st.Commitments[2].Refused = []string{"https://teams/39"}
	*out = dreamOut(`{"teams":true,
		"new":[{"what":"Revisar PR do inventário","who":"Bruno","due":"2026-11-20","link":"https://teams/4","said":"2026-11-16"},
			{"what":"Sem link","who":"Bruno","due":"","link":"","said":""},
			{"what":"De novo","who":"Ana","due":"","link":"https://teams/1","said":""},
			{"what":"Senha ghp1234567890abcdefghijklmnop","who":"Ana","due":"","link":"https://teams/5","said":""}],
		"evidence":[{"id":1,"text":"segue a planilha","link":"https://teams/10"},
			{"id":9,"text":"nada","link":"https://teams/90"},
			{"id":2,"text":"liguei","link":"https://teams/20"},
			{"id":3,"text":"revisei","link":"https://teams/39"}]}`)
	began := h.now
	h.s.tick()
	h.s.resolveCommitment(2, "done") // the owner answers while the round runs
	h.rounded()
	if len(st.Commitments) != 4 || st.Commitments[3].What != "Revisar PR do inventário" || st.Commitments[3].State != "open" {
		t.Fatalf("added %+v", st.Commitments)
	}
	for i, want := range []string{"asking", "done", "open"} {
		if c := st.Commitments[i]; c.State != want {
			t.Errorf("#%d %s, want %s", c.ID, c.State, want)
		}
	}
	if st.Commitments[1].Evidence != nil || !st.RoundFrom.Equal(began) {
		t.Errorf("closed one got evidence %+v / from %v", st.Commitments[1].Evidence, st.RoundFrom)
	}
	if onDisk(t, h).Commitments[0].State != "asking" {
		t.Error("not saved")
	}

	var many []string
	for i := range 12 {
		many = append(many, fmt.Sprintf(`{"what":"Coisa %d","who":"","due":"","link":"https://teams/1%02d","said":""}`, i, i))
	}
	*out = dreamOut(`{"teams":true,"new":[` + strings.Join(many, ",") + `],"evidence":[]}`)
	h.at(h.now.Add(2 * time.Hour))
	h.s.tick()
	h.rounded()
	if len(st.Commitments) != 14 {
		t.Errorf("a round added %d, want 10", len(st.Commitments)-4)
	}
}

// said is what the pet says about commitments and Teams, the bubble up first; it clears them.
func said(h *harness) []line {
	var out []line
	for _, l := range append([]line{}, h.s.talk.queue...) {
		out = append(out, l)
	}
	if c := h.s.talk.cur; c != nil {
		out = append([]line{*c}, out...)
	}
	out = slices.DeleteFunc(out, func(l line) bool { return !strings.HasPrefix(l.Kind, "commit_") && l.Kind != "teams_off" })
	h.s.talk.cur, h.s.talk.queue = nil, nil
	return out
}

func texts(ls []line) []string {
	var out []string
	for _, l := range ls {
		out = append(out, l.Text)
	}
	return out
}

func TestDueReminderOncePerDay(t *testing.T) {
	h, _, out := rounder(t)
	*out = dreamOut(`{"teams":true,"new":[{"what":"Mandar planilha","who":"Ana","due":"2026-11-15","link":"https://teams/1","said":"2026-11-14"}],"evidence":[]}`)
	h.s.tick()
	h.rounded()
	got := said(h)
	if len(got) != 2 || got[0].Kind != "commit_summary" {
		t.Fatalf("said %q", texts(got))
	}
	if l := got[1]; l.Text != "Atrasado: Mandar planilha (Ana)." || l.URL != "https://teams/1" || !l.Sticky || l.Prio != 2 || l.Chatter {
		t.Errorf("late %+v", l)
	}
	*out = dreamOut(`{"teams":true,"new":[{"what":"Revisar PR","who":"","due":"2026-11-16","link":"https://teams/2","said":"2026-11-16"}],"evidence":[]}`)
	h.at(h.now.Add(2 * time.Hour))
	h.s.tick()
	h.rounded()
	if got := texts(said(h)); !slices.Equal(got, []string{"Pra hoje: Revisar PR."}) {
		t.Errorf("same day %q", got)
	}
	*out = dreamOut(noneFound)
	h.at(time.Date(2026, 11, 17, 9, 0, 0, 0, time.UTC))
	h.s.tick()
	h.rounded()
	if got := texts(said(h)); len(got) != 3 || got[1] != "Atrasado: Mandar planilha (Ana)." || got[2] != "Atrasado: Revisar PR." {
		t.Errorf("next day %q", got)
	}
}

func TestQuestionBubbleOpensTheEvidence(t *testing.T) {
	h, _, out := rounder(t)
	h.s.st.addCommitment("Mandar planilha", "Ana", "2026-11-16", "https://teams/1", "")
	*out = dreamOut(noneFound)
	h.s.tick()
	h.rounded()
	said(h) // the summary and "Pra hoje"
	*out = dreamOut(`{"teams":true,"new":[],"evidence":[{"id":1,"text":"segue a planilha","link":"https://teams/10"}]}`)
	h.at(h.now.Add(2 * time.Hour))
	h.s.tick()
	h.rounded()
	got := said(h)
	if len(got) != 1 || got[0].Kind != "commit_ask" || got[0].Text != "Parece feito: Mandar planilha (segue a planilha). É isso mesmo?" || got[0].URL != "https://teams/10" {
		t.Errorf("question %+v", got)
	}
}

func TestAtMostThreeBubblesARound(t *testing.T) {
	h, _, out := rounder(t)
	for i := range 5 {
		h.s.st.addCommitment(fmt.Sprintf("Coisa %d", i), "", "2026-11-16", fmt.Sprintf("https://teams/%d", i), "")
	}
	*out = dreamOut(noneFound)
	h.s.tick()
	h.rounded()
	if got := texts(said(h)); len(got) != 3 || got[1] != "Pra hoje: Coisa 0." || got[2] != "Pra hoje: Coisa 1." {
		t.Fatalf("first round %q", got)
	}
	for _, c := range h.s.st.Commitments[2:] {
		if c.Reminded != "" {
			t.Errorf("#%d reminded without a bubble", c.ID)
		}
	}
	h.at(h.now.Add(2 * time.Hour))
	h.s.tick()
	h.rounded()
	if got := texts(said(h)); !slices.Equal(got, []string{"Pra hoje: Coisa 2.", "Pra hoje: Coisa 3.", "Pra hoje: Coisa 4."}) {
		t.Errorf("second round %q", got)
	}
}

func TestSummaryAfterFirstRoundOfTheDay(t *testing.T) {
	h, _, out := rounder(t)
	h.s.st.addCommitment("Mandar planilha", "Ana", "2026-11-15", "https://teams/1", "")
	h.s.st.addCommitment("Revisar doc", "Bia", "", "https://teams/2", "")
	h.s.states["claude\x00s1"] = "needs_you"
	h.s.prs = map[string]string{"https://github.com/o/r/pull/1": "ci_failed", "https://github.com/o/r/pull/2": "approved"}
	*out = dreamOut(noneFound)
	h.s.tick()
	h.rounded()
	const want = "Resumo do dia — pendências: 2 (pra hoje ou atrasadas: 1) · sessões esperando você: 1 · PRs pra consertar: 1"
	if got := said(h); len(got) == 0 || got[0].Text != want || got[0].URL != "" {
		t.Fatalf("summary %q", texts(got))
	}
	h.at(h.now.Add(2 * time.Hour))
	h.s.tick()
	h.rounded()
	if got := said(h); len(got) != 0 {
		t.Errorf("second summary %q", texts(got))
	}
	*out = ""
	next := time.Date(2026, 11, 17, 9, 0, 0, 0, time.UTC)
	h.at(next)
	h.s.tick()
	h.rounded()
	if got := said(h); len(got) == 0 || got[0].Kind != "commit_summary" {
		t.Errorf("a failed round gave no summary %q", texts(got))
	}
	*out = dreamOut(noneFound)
	h.at(next.Add(roundEvery))
	h.s.tick()
	h.rounded()
	if got := said(h); len(got) != 0 {
		t.Errorf("second summary after the failure %q", texts(got))
	}
}

func TestTeamsOffOncePerDay(t *testing.T) {
	h, _, out := rounder(t)
	*out = dreamOut(`{"teams":false,"new":[],"evidence":[]}`)
	h.s.tick()
	h.rounded()
	got := said(h)
	if len(got) != 2 || got[0].Text != "Não consigo ver o Teams: conecte o Microsoft 365 no claude.ai." || !got[0].Sticky || got[1].Kind != "commit_summary" {
		t.Fatalf("said %+v", got)
	}
	if !h.s.st.RoundFrom.IsZero() || !h.s.roundFailed.IsZero() {
		t.Errorf("from %v failed %v", h.s.st.RoundFrom, h.s.roundFailed)
	}
	h.at(h.now.Add(2 * time.Hour))
	h.s.tick()
	h.rounded()
	if got := said(h); len(got) != 0 || h.s.st.Rounds != 2 {
		t.Errorf("same day %q rounds %d", texts(got), h.s.st.Rounds)
	}
	h.at(time.Date(2026, 11, 17, 9, 0, 0, 0, time.UTC))
	h.s.tick()
	h.rounded()
	if got := said(h); len(got) != 2 || got[0].Kind != "teams_off" || got[1].Kind != "commit_summary" {
		t.Errorf("next day %q", texts(got))
	}
}

func TestRemindsWithoutTeams(t *testing.T) {
	h, _, out := rounder(t)
	h.s.st.addCommitment("Mandar planilha", "Ana", "2026-11-16", "https://teams/1", "")
	*out = dreamOut(`{"teams":false,"new":[],"evidence":[]}`)
	h.s.tick()
	h.rounded()
	if got := texts(said(h)); !slices.Contains(got, "Pra hoje: Mandar planilha (Ana).") || !slices.ContainsFunc(got, func(s string) bool { return strings.HasPrefix(s, "Resumo do dia") }) {
		t.Errorf("teams off %q", got)
	}
	h.s.st.addCommitment("Revisar PR", "", "2026-11-17", "https://teams/2", "")
	*out = "" // the round fails
	h.at(time.Date(2026, 11, 17, 9, 0, 0, 0, time.UTC))
	h.s.tick()
	h.rounded()
	if got := texts(said(h)); !slices.Contains(got, "Pra hoje: Revisar PR.") || !slices.Contains(got, "Atrasado: Mandar planilha (Ana).") {
		t.Errorf("failed round %q", got)
	}
}

func TestReminderLinksOnlyHTTPS(t *testing.T) {
	h, _, out := rounder(t)
	h.s.st.addCommitment("Mandar planilha", "", "", "https://teams/1", "")
	*out = dreamOut(`{"teams":true,"new":[{"what":"Abrir arquivo","who":"","due":"2026-11-16","link":"file:///etc/passwd","said":"2026-11-16"}],"evidence":[{"id":1,"text":"segue","link":"x-app://run"}]}`)
	h.s.tick()
	h.rounded()
	urls := map[string]string{}
	for _, l := range append(append([]line{}, h.s.talk.queue...), derefLine(h.s.talk.cur)...) {
		urls[l.Text] = l.URL
	}
	due, ask := "Pra hoje: Abrir arquivo.", "Parece feito: Mandar planilha (segue). É isso mesmo?"
	if u, ok := urls[due]; !ok || u != "" {
		t.Errorf("due %q ok %v in %q", u, ok, urls)
	}
	if u, ok := urls[ask]; !ok || u != "" {
		t.Errorf("ask %q ok %v in %q", u, ok, urls)
	}
	h.s.resolveCommitment(2, "done")
	h.s.resolveCommitment(1, "done")
	if got := texts(said(h)); slices.Contains(got, due) || slices.Contains(got, ask) {
		t.Errorf("resolved but still said %q", got)
	}
}

func derefLine(l *line) []line {
	if l == nil {
		return nil
	}
	return []line{*l}
}
