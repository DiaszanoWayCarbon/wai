package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// rounder is a hatched pet whose rounds answer *out ("" fails) and keep their prompts.
func rounder(t *testing.T) (*harness, *[]string, *string) {
	h := petted(t)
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
