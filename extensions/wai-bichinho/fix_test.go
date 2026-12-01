package main

import (
	"fmt"
	"slices"
	"strings"
	"testing"
	"time"
)

const (
	pr812 = "https://github.com/o/inventories/pull/812"
	pr430 = "https://github.com/o/wai/pull/430"
	pr77  = "https://github.com/o/front/pull/77"
)

// fixable is a hatched pet that knows three PRs, two needing attention, with nothing said yet.
func fixable(t *testing.T) *harness {
	h := petted(t)
	h.s.prs = map[string]string{pr812: "ci_failed", pr430: "conflict", pr77: "approved"}
	h.s.talk.cur, h.s.talk.queue = nil, nil
	h.drain()
	return h
}

// fixOpened answers the sessions/open in msgs with the session.
func (h *harness) fixOpened(msgs []map[string]any, session string) []map[string]any {
	h.t.Helper()
	open := find(msgs, "sessions/open")
	if open == nil {
		h.t.Fatalf("no sessions/open in %v", msgs)
	}
	return h.reply(open, `{"agent":"claude","session":"`+session+`"}`)
}

// spoken is what the pet says or waits to say of a kind.
func spoken(h *harness, kind string) []line {
	var out []line
	for _, l := range append(derefLine(h.s.talk.cur), h.s.talk.queue...) {
		if l.Kind == kind {
			out = append(out, l)
		}
	}
	return out
}

func TestPrName(t *testing.T) {
	for in, want := range map[string]string{pr812: "inventories#812", "https://example.com/x": "https://example.com/x", "https://github.com/o/r/issues/3": "https://github.com/o/r/issues/3"} {
		if got := prName(in); got != want {
			t.Errorf("prName(%q) = %q, want %q", in, got, want)
		}
	}
}

func TestFixPromptSaysTheRules(t *testing.T) {
	p := fixPrompt(pr812, "ci_failed")
	for _, want := range []string{pr812, "inventories#812", "gh pr checks", "git worktree", "Never merge, deploy, force-push, delete a branch or remove a feature", "stop and explain", "Do not use the bichinho tools", "Não consegui", "Parei"} {
		if !strings.Contains(p, want) {
			t.Errorf("misses %q in:\n%s", want, p)
		}
	}
	if p := fixPrompt(pr430, "conflict"); !strings.Contains(p, "merge the base branch in; never rebase") {
		t.Errorf("conflict:\n%s", p)
	}
	if p := fixPrompt(pr812, "changes_requested"); !strings.Contains(p, "review comments") {
		t.Errorf("changes requested:\n%s", p)
	}
}

func TestStartFixRefusals(t *testing.T) {
	h := fixable(t)
	if err := h.s.startFix(pr77); err == nil || err.Error() != "front#77 não é um PR seu que precisa de conserto" {
		t.Errorf("approved: %v", err)
	}
	if err := h.s.startFix("https://github.com/o/x/pull/1"); err == nil || err.Error() != "x#1 não é um PR seu que precisa de conserto" {
		t.Errorf("unknown: %v", err)
	}
	if find(h.drain(), "sessions/open") != nil || len(h.s.st.Fixes) != 0 {
		t.Errorf("a refused fix opened a session: %v", h.s.st.Fixes)
	}
}

func TestFixOneAtATime(t *testing.T) {
	h := fixable(t)
	if err := h.s.startFix(pr812); err != nil {
		t.Fatal(err)
	}
	open := find(h.drain(), "sessions/open")
	if p := paramsOf(open); p["background"] != true || p["send"] != true || p["prompt"] != fixPrompt(pr812, "ci_failed") {
		t.Fatalf("open %v", p)
	}
	if f := h.s.st.fixing(); f == nil || f.URL != pr812 || f.Reason != "ci_failed" || f.Session != "" || !f.Started.Equal(h.now) {
		t.Fatalf("fixing %+v", f)
	}
	if err := h.s.startFix(pr430); err == nil || err.Error() != "já estou corrigindo o PR inventories#812" {
		t.Errorf("second yes while opening: %v", err)
	}
	if find(h.drain(), "sessions/open") != nil {
		t.Error("a second session opened")
	}
	h.reply(open, `{"agent":"claude","session":"f1"}`)
	f := h.s.st.fixing()
	if f == nil || f.Agent != "claude" || f.Session != "f1" || h.s.st.FixesToday != 1 {
		t.Fatalf("opened %+v today %d", f, h.s.st.FixesToday)
	}
	if d := h.s.st.Diary; len(d) == 0 || d[len(d)-1].Text != "started fixing PR inventories#812" {
		t.Errorf("diary %v", d)
	}
	if err := h.s.startFix(pr430); err == nil || err.Error() != "já estou corrigindo o PR inventories#812" {
		t.Errorf("second yes while running: %v", err)
	}
}

func TestThreeFixesADay(t *testing.T) {
	h := fixable(t)
	for i, url := range []string{pr812, pr430, pr812} {
		if err := h.s.startFix(url); err != nil {
			t.Fatalf("#%d: %v", i, err)
		}
		h.fixOpened(h.drain(), fmt.Sprint("f", i))
		h.s.endFix(h.s.st.fixing(), "fixed", "ok", false)
	}
	if h.s.st.FixesToday != 3 {
		t.Fatalf("today %d", h.s.st.FixesToday)
	}
	if err := h.s.startFix(pr430); err == nil || err.Error() != "já corrigi 3 PRs hoje; amanhã eu corrijo mais" {
		t.Errorf("fourth: %v", err)
	}
	h.at(time.Date(2026, 11, 17, 9, 0, 0, 0, time.UTC))
	if err := h.s.startFix(pr430); err != nil {
		t.Fatalf("next day: %v", err)
	}
	h.fail(find(h.drain(), "sessions/open"))
	if f := h.s.st.fixOf(pr430); f == nil || f.State != "failed" || f.Report != "não consegui abrir a sessão" {
		t.Errorf("failed open %+v", f)
	}
	if h.s.st.FixDay == "2026-11-17" && h.s.st.FixesToday > 0 {
		t.Errorf("a failed open counted: %d", h.s.st.FixesToday)
	}
	l := spoken(h, "fix_done")
	if len(l) != 1 || l[0].Text != "Não consegui corrigir o PR wai#430: não consegui abrir a sessão" || !l[0].Sticky || l[0].Prio != 3 || l[0].URL != pr430 || l[0].Chatter {
		t.Errorf("bubble %+v", l)
	}
}

func TestFixPrTool(t *testing.T) {
	h := fixable(t)
	_, reply := h.bridged("fix_pr", `{"url":"`+pr812+`"}`)
	if r := got(t, reply); r.Error != "" || !strings.Contains(string(r.Result), `"state":"running"`) {
		t.Errorf("first %+v %s", r, r.Result)
	}
	_, reply = h.bridged("fix_pr", `{"url":"`+pr430+`"}`)
	if r := got(t, reply); r.Error != "já estou corrigindo o PR inventories#812" {
		t.Errorf("second %+v", r)
	}
}

func TestFixesKeepOnePerPR(t *testing.T) {
	h := fixable(t)
	pull := func(i int) string { return fmt.Sprintf("https://github.com/o/r/pull/%d", i) }
	for i := range 22 {
		h.s.prs[pull(i)] = "conflict"
		h.s.st.FixDay = "" // the day's limit is TestThreeFixesADay's
		if err := h.s.startFix(pull(i)); err != nil {
			t.Fatal(err)
		}
		h.fixOpened(h.drain(), fmt.Sprint("f", i))
		h.s.endFix(h.s.st.fixing(), "fixed", "ok", false)
	}
	if n := len(h.s.st.Fixes); n != maxFixes || h.s.st.Fixes[0].URL != pull(2) {
		t.Fatalf("kept %d from %s", n, h.s.st.Fixes[0].URL)
	}
	h.s.st.FixDay = ""
	if err := h.s.startFix(pull(5)); err != nil {
		t.Fatal(err)
	}
	if n := len(slices.DeleteFunc(slices.Clone(h.s.st.Fixes), func(f Fix) bool { return f.URL != pull(5) })); n != 1 || h.s.st.Fixes[len(h.s.st.Fixes)-1].URL != pull(5) {
		t.Errorf("pull/5 kept %d times", n)
	}
	if st := onDisk(t, h); len(st.Fixes) != maxFixes || st.Fixes[len(st.Fixes)-1].State != "running" {
		t.Errorf("on disk %+v", st.Fixes)
	}
}

func TestBriefOffersFixPr(t *testing.T) {
	b := petted(t).s.brief()
	for _, want := range []string{"fix_pr", "only when the user asked you to fix that pull request"} {
		if !strings.Contains(b, want) {
			t.Errorf("misses %q", want)
		}
	}
	if strings.Contains(b, "such as fixing a pull request, open a new session") {
		t.Error("still sends fixes to open_session")
	}
}
