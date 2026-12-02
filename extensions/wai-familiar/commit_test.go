package main

import (
	"encoding/json"
	"os"
	"slices"
	"strings"
	"testing"
	"time"
	"unicode/utf8"
)

// committed is a state with one open commitment, id 1, link https://teams/1.
func committed() *State {
	st := &State{}
	st.addCommitment("Mandar planilha", "Ana", "2026-11-17", "https://teams/1", "2026-11-15")
	return st
}

func TestAddCommitmentKeysOnLink(t *testing.T) {
	st := committed()
	if c := st.Commitments[0]; c.ID != 1 || c.State != "open" || c.Due != "2026-11-17" || c.Said != "2026-11-15" || c.Who != "Ana" {
		t.Fatalf("first %+v", c)
	}
	for _, bad := range [][5]string{
		{"De novo", "Ana", "", "https://teams/1", ""},
		{"Sem link", "Ana", "", "", ""},
		{"", "Ana", "", "https://teams/2", ""},
		{"Token ghp1234567890abcdefghijklmnop", "Ana", "", "https://teams/3", ""},
	} {
		if st.addCommitment(bad[0], bad[1], bad[2], bad[3], bad[4]) {
			t.Errorf("added %v", bad)
		}
	}
	st.Commitments[0].State = "done"
	if st.addCommitment("De novo", "Ana", "", "https://teams/1", "") {
		t.Error("added a done one's link again")
	}
	if !st.addCommitment(strings.Repeat("a", 100), "Bruno", "amanhã", "https://teams/4", "ontem") {
		t.Fatal("long one not added")
	}
	c := st.Commitments[1]
	if c.ID != 2 || utf8.RuneCountInString(c.What) != 80 || c.Due != "" || c.Said != "" {
		t.Errorf("long %+v", c)
	}
	closed := time.Date(2026, 9, 1, 0, 0, 0, 0, time.UTC)
	st.Commitments[0].Closed = &closed
	st.cleanCommitments(time.Date(2026, 11, 16, 12, 0, 0, 0, time.UTC))
	st.addCommitment("Outra", "Caio", "", "https://teams/5", "")
	if st.Commitments[len(st.Commitments)-1].ID != 3 {
		t.Errorf("id reused %+v", st.Commitments)
	}
}

func TestResolveAnswers(t *testing.T) {
	now := time.Date(2026, 11, 16, 12, 0, 0, 0, time.UTC)
	st := committed()
	if err := st.resolve(1, "not_yet", now); err == nil {
		t.Error("not_yet on an open one")
	}
	if err := st.resolve(1, "done", now); err != nil || st.Commitments[0].State != "done" || st.Commitments[0].Closed == nil || !st.Commitments[0].Closed.Equal(now) {
		t.Fatalf("done %v %+v", err, st.Commitments[0])
	}
	if err := st.resolve(1, "done", now); err == nil {
		t.Error("done twice")
	}
	if err := st.resolve(9, "done", now); err == nil || err.Error() != "no commitment 9" {
		t.Errorf("unknown %v", err)
	}
	st.addCommitment("Revisar PR", "Bruno", "", "https://teams/2", "")
	if err := st.resolve(2, "yes", now); err == nil {
		t.Error("answer yes")
	}
	st.giveEvidence(2, "abriu o PR", "https://github.com/o/r/pull/1")
	if err := st.resolve(2, "not_yet", now); err != nil {
		t.Fatal(err)
	}
	if c := st.Commitments[1]; c.State != "open" || c.Evidence != nil || len(c.Refused) != 1 || c.Refused[0] != "https://github.com/o/r/pull/1" {
		t.Errorf("not_yet %+v", c)
	}
	if err := st.resolve(2, "drop", now); err != nil || st.Commitments[1].State != "dropped" {
		t.Errorf("drop open %v %+v", err, st.Commitments[1])
	}
	st.addCommitment("Ligar", "Caio", "", "https://teams/3", "")
	st.giveEvidence(3, "ligou", "https://teams/30")
	if err := st.resolve(3, "drop", now); err != nil || st.Commitments[2].State != "dropped" {
		t.Errorf("drop asking %v %+v", err, st.Commitments[2])
	}
}

func TestEvidenceOnlyForOpen(t *testing.T) {
	st := committed()
	if !st.giveEvidence(1, "segue a planilha", "https://teams/10") {
		t.Fatal("open refused evidence")
	}
	if c := st.Commitments[0]; c.State != "asking" || c.Evidence == nil || c.Evidence.Text != "segue a planilha" || c.Evidence.Link != "https://teams/10" {
		t.Fatalf("asking %+v", c)
	}
	if st.giveEvidence(1, "outra", "https://teams/11") {
		t.Error("evidence while asking")
	}
	st.Commitments[0].State, st.Commitments[0].Evidence, st.Commitments[0].Refused = "open", nil, []string{"https://teams/10"}
	for _, ev := range [][2]string{{"segue", "https://teams/10"}, {"segue", ""}, {"senha ghp1234567890abcdefghijklmnop", "https://teams/12"}} {
		if st.giveEvidence(1, ev[0], ev[1]) {
			t.Errorf("took %v", ev)
		}
	}
	for _, state := range []string{"done", "dropped"} {
		st.Commitments[0].State = state
		if st.giveEvidence(1, "segue", "https://teams/13") {
			t.Errorf("evidence for %s", state)
		}
	}
	if st.giveEvidence(9, "segue", "https://teams/14") {
		t.Error("evidence for an unknown id")
	}
}

func TestCleanCommitmentsAfter30Days(t *testing.T) {
	now := time.Date(2026, 11, 16, 12, 0, 0, 0, time.UTC)
	ago := func(days int) *time.Time { t := now.AddDate(0, 0, -days); return &t }
	st := &State{Commitments: []Commitment{
		{ID: 1, State: "done", Link: "a", Closed: ago(31)},
		{ID: 2, State: "dropped", Link: "b", Closed: ago(29)},
		{ID: 3, State: "open", Link: "c"},
	}}
	st.cleanCommitments(now)
	if len(st.Commitments) != 2 || st.Commitments[0].ID != 2 || st.Commitments[1].ID != 3 {
		t.Errorf("%+v", st.Commitments)
	}
}

func TestPendingOrder(t *testing.T) {
	st := &State{Commitments: []Commitment{
		{ID: 1, State: "open", Link: "a"},
		{ID: 2, State: "open", Due: "2026-11-20", Link: "b"},
		{ID: 3, State: "done", Due: "2026-11-01", Link: "c"},
		{ID: 4, State: "open", Due: "2026-11-15", Link: "d"},
		{ID: 5, State: "asking", Link: "e", Evidence: &Evidence{"x", "y"}},
		{ID: 6, State: "dropped", Link: "f"},
	}}
	var ids []int
	for _, c := range st.pending() {
		ids = append(ids, c.ID)
	}
	if want := []int{5, 4, 2, 1}; !slices.Equal(ids, want) {
		t.Errorf("order %v, want %v", ids, want)
	}
}

func TestCommitmentTools(t *testing.T) {
	h := petted(t)
	h.s.st.addCommitment("Mandar planilha", "Ana", "2026-11-17", "https://teams/1", "")
	h.s.st.addCommitment("Revisar PR", "Bruno", "", "https://teams/2", "")
	h.s.st.giveEvidence(2, "abriu o PR", "https://github.com/o/r/pull/1")
	h.s.st.addCommitment("Ligar pro Caio", "Caio", "", "https://teams/3", "")
	h.s.st.resolve(3, "done", h.now)
	_, reply := h.bridged("list_commitments", "")
	r := got(t, reply)
	for _, want := range []string{`"id":1`, "Mandar planilha", "abriu o PR", `"state":"asking"`} {
		if !strings.Contains(string(r.Result), want) {
			t.Errorf("list misses %s: %s", want, r.Result)
		}
	}
	if strings.Contains(string(r.Result), "Ligar pro Caio") {
		t.Errorf("list has a done one: %s", r.Result)
	}
	_, reply = h.bridged("resolve_commitment", `{"id":1,"answer":"done"}`)
	if r := got(t, reply); r.Error != "" {
		t.Fatalf("resolve %+v", r)
	}
	raw, err := os.ReadFile(h.s.path)
	if err != nil {
		t.Fatal(err)
	}
	var st State
	json.Unmarshal(raw, &st)
	if st.Commitments[0].State != "done" {
		t.Errorf("disk %+v", st.Commitments)
	}
	_, reply = h.bridged("resolve_commitment", `{"id":9,"answer":"done"}`)
	if r := got(t, reply); r.Error != "no commitment 9" {
		t.Errorf("resolve 9 %+v", r)
	}
}

func TestResolvingDropsItsBubbles(t *testing.T) {
	h := petted(t)
	h.s.st.addCommitment("Mandar planilha", "Ana", "2026-11-15", "https://teams/1", "")
	h.s.talk.cur, h.s.talk.queue = nil, nil
	h.s.talk.say(line{Kind: "commit_due", Text: "Atrasado: Mandar planilha (Ana).", Prio: 2, Sticky: true, URL: "https://teams/1", Commit: 1}, h.now, false)
	h.s.talk.say(line{Kind: "pr_fix", Text: "PR quebrado", Prio: 2, Sticky: true, URL: "https://github.com/o/r/pull/2"}, h.now, false)
	if err := h.s.resolveCommitment(1, "done"); err != nil {
		t.Fatal(err)
	}
	var left []string
	if c := h.s.talk.cur; c != nil {
		left = append(left, c.Kind)
	}
	for _, q := range h.s.talk.queue {
		left = append(left, q.Kind)
	}
	if len(left) != 1 || left[0] != "pr_fix" {
		t.Errorf("left %v", left)
	}
}

func TestBriefCarriesCommitmentTools(t *testing.T) {
	b := petted(t).s.brief()
	for _, want := range []string{"list_commitments", "resolve_commitment", "name the commitment"} {
		if !strings.Contains(b, want) {
			t.Errorf("brief misses %s:\n%s", want, b)
		}
	}
	if !strings.HasSuffix(b, "The user's message:") {
		t.Errorf("brief end:\n%s", b)
	}
}
