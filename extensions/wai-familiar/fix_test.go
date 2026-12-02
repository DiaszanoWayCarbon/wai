package main

import (
	"encoding/json"
	"fmt"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
	"unicode/utf8"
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
	for _, want := range []string{pr812, "inventories#812", "gh pr checks", "git worktree", "Never merge, deploy, force-push, delete a branch or remove a feature", "stop and explain", "Do not use the familiar tools", "Não consegui", "Parei"} {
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

// fixRunning is a pet fixing inventories#812 in session f1, with nothing said yet.
func fixRunning(t *testing.T) *harness {
	h := fixable(t)
	if err := h.s.startFix(pr812); err != nil {
		t.Fatal(err)
	}
	h.fixOpened(h.drain(), "f1")
	return h
}

func (h *harness) state(session, state string) []map[string]any {
	h.t.Helper()
	return h.send(`{"jsonrpc":"2.0","method":"event/session_state","params":{"agent":"claude","session":"` + session + `","state":"` + state + `"}}`)
}

func (h *harness) click(id string) []map[string]any {
	return h.send(`{"jsonrpc":"2.0","id":6,"method":"panel/action","params":{"panel":"pet","action_id":"` + id + `","values":{"bubble":"click"}}}`)
}

func TestFixReport(t *testing.T) {
	const failed = "could not fix PR inventories#812"
	for _, c := range []struct {
		name, reason, items         string // items: "" for no read, "fail" fails it
		state, report, bubble, note string
	}{
		{"fixed", "end_turn", "[" + user("fix it") + "," + agent("Ajustei o teste quebrado e fiz push.\n\nDetalhes…") + "]",
			"fixed", "Ajustei o teste quebrado e fiz push.", "Corrigi o PR inventories#812: Ajustei o teste quebrado e fiz push.", "fixed PR inventories#812"},
		{"could not", "end_turn", "[" + agent("Não consegui rodar os testes.") + "]",
			"failed", "Não consegui rodar os testes.", "Não consegui corrigir o PR inventories#812: Não consegui rodar os testes.", failed},
		{"stopped", "max_tokens", "[" + agent("Parei: o conserto remove uma feature.") + `,{"kind":"tool","text":""}]`,
			"failed", "Parei: o conserto remove uma feature.", "Não consegui corrigir o PR inventories#812: Parei: o conserto remove uma feature.", failed},
		{"no agent text", "end_turn", "[" + user("fix it") + "]",
			"failed", "não consegui ler o relatório", "Não consegui corrigir o PR inventories#812: não consegui ler o relatório", failed},
		{"read error", "end_turn", "fail",
			"failed", "não consegui ler o relatório", "Não consegui corrigir o PR inventories#812: não consegui ler o relatório", failed},
		{"markdown could not", "end_turn", "[" + agent("## não consegui rodar os testes.") + "]",
			"failed", "não consegui rodar os testes.", "Não consegui corrigir o PR inventories#812: não consegui rodar os testes.", failed},
		{"cut by max_tokens", "max_tokens", "[" + agent("Ajustei metade dos testes") + "]",
			"failed", "Ajustei metade dos testes", "Não consegui corrigir o PR inventories#812: Ajustei metade dos testes", failed},
		{"refusal", "refusal", "",
			"failed", "o agente parou (refusal)", "Não consegui corrigir o PR inventories#812: o agente parou (refusal)", failed},
		{"cancelled", "cancelled", "", "cancelled", "", "", "started fixing PR inventories#812"},
	} {
		t.Run(c.name, func(t *testing.T) {
			h := fixRunning(t)
			xp := h.s.st.Pet.XP
			read := find(h.ended("f1", c.reason), "sessions/read")
			switch {
			case c.items == "":
				if read != nil {
					t.Fatalf("read on %s", c.reason)
				}
			case read == nil:
				t.Fatalf("no read on %s", c.reason)
			case c.items == "fail":
				h.fail(read)
			default:
				if p := paramsOf(read); p["agent"] != "claude" || p["session"] != "f1" || p["limit"] != 500.0 || h.s.pending[int(read["id"].(float64))].fix != pr812 {
					t.Errorf("read %v", p)
				}
				h.reply(read, `{"items":`+c.items+`,"total":9}`)
			}
			if f := h.s.st.fixOf(pr812); f.State != c.state || f.Report != c.report {
				t.Errorf("fix %+v", f)
			}
			l := spoken(h, "fix_done")
			if c.bubble == "" && len(l) != 0 || c.bubble != "" && (len(l) != 1 || l[0].Text != c.bubble || l[0].Prio != 3 || !l[0].Sticky || l[0].URL != pr812) {
				t.Errorf("bubble %+v", l)
			}
			if d := h.s.st.Diary; d[len(d)-1].Text != c.note {
				t.Errorf("diary %v", d)
			}
			if h.s.st.Pet.XP != xp || len(spoken(h, "turn_done")) != 0 {
				t.Errorf("the fix's turn counted as the owner's: xp %d → %d", xp, h.s.st.Pet.XP)
			}
		})
	}
}

func TestOnlyTheFirstTurnReports(t *testing.T) {
	h := fixRunning(t)
	h.reply(find(h.ended("f1", "end_turn"), "sessions/read"), `{"items":[`+agent("Ajustei.")+`],"total":1}`)
	h.s.talk.cur, h.s.talk.queue = nil, nil
	xp := h.s.st.Pet.XP
	if find(h.ended("f1", "end_turn"), "sessions/read") != nil || len(spoken(h, "fix_done")) != 0 {
		t.Error("a later turn reported again")
	}
	if h.s.st.Pet.XP == xp || h.s.st.fixOf(pr812).State != "fixed" {
		t.Errorf("a later turn: xp %d, fix %+v", h.s.st.Pet.XP, h.s.st.fixOf(pr812))
	}
	h.state("f1", "needs_you")
	if h.s.states["claude\x00f1"] != "needs_you" || len(spoken(h, "fix_needs")) != 0 {
		t.Errorf("states %v", h.s.states)
	}
}

func TestFixNeedsYou(t *testing.T) {
	h := fixRunning(t)
	h.state("f1", "needs_you")
	if _, in := h.s.states["claude\x00f1"]; in {
		t.Error("the fix session went into states")
	}
	l := spoken(h, "fix_needs")
	if len(l) != 1 || l[0].Text != "A correção do PR inventories#812 precisa de você." || l[0].Prio != 3 || !l[0].Sticky || !l[0].Show || len(spoken(h, "needs_you")) != 0 {
		t.Fatalf("lines %+v", append(derefLine(h.s.talk.cur), h.s.talk.queue...))
	}
	if c := h.s.talk.cur; c == nil || c.Kind != "fix_needs" {
		t.Fatalf("cur %+v", c)
	}
	show := find(h.click(h.s.talk.cur.ID), "sessions/show")
	if p := paramsOf(show); show == nil || p["agent"] != "claude" || p["session"] != "f1" {
		t.Fatalf("a click shows the fix session: %v", show)
	}
	h.fail(show)
	if !h.s.chat.showAt.IsZero() {
		t.Error("the fix's show retries as the chat's")
	}
	h.state("f1", "needs_you")
	h.state("f1", "working")
	if len(spoken(h, "fix_needs")) != 0 || h.s.st.fixing() == nil {
		t.Errorf("working again: %+v", spoken(h, "fix_needs"))
	}
}

func TestCancelFix(t *testing.T) {
	h := fixRunning(t)
	cancel := find(h.action("fix-cancel-"+pr812), "sessions/cancel")
	if p := paramsOf(cancel); cancel == nil || p["agent"] != "claude" || p["session"] != "f1" {
		t.Fatalf("cancel %v", cancel)
	}
	f := h.s.st.fixOf(pr812)
	if f.State != "cancelled" || len(spoken(h, "fix_done")) != 0 {
		t.Errorf("fix %+v, bubble %+v", f, spoken(h, "fix_done"))
	}
	h.fail(cancel)
	h.ended("f1", "cancelled")
	if f.State != "cancelled" || f.Report != "" || len(spoken(h, "fix_done")) != 0 {
		t.Errorf("after the turn: %+v", f)
	}
	if err := h.s.startFix(pr430); err != nil {
		t.Errorf("after a cancel: %v", err)
	}
}

func TestCancelWhileOpening(t *testing.T) {
	h := fixable(t)
	if err := h.s.startFix(pr812); err != nil {
		t.Fatal(err)
	}
	open := find(h.drain(), "sessions/open")
	if find(h.action("fix-cancel-"+pr812), "sessions/cancel") != nil {
		t.Error("cancelled a session not open yet")
	}
	f := h.s.st.fixOf(pr812)
	if f.State != "cancelled" {
		t.Fatalf("fix %+v", f)
	}
	cancel := find(h.reply(open, `{"agent":"claude","session":"f1"}`), "sessions/cancel")
	if p := paramsOf(cancel); cancel == nil || p["agent"] != "claude" || p["session"] != "f1" {
		t.Errorf("the late session is not cancelled: %v", cancel)
	}
	if f.State != "cancelled" || h.s.st.FixesToday != 0 || h.s.st.fixing() != nil {
		t.Errorf("fix %+v, today %d", f, h.s.st.FixesToday)
	}
}

func TestRestartMidFix(t *testing.T) {
	for _, c := range []struct {
		name, session, list string
		running             bool
	}{
		{"gone", "s9", `[]`, false},
		{"died opening", "", `[]`, false},
		{"alive", "s9", `[{"agent":"claude","session":"s9","state":"working"}]`, true},
	} {
		t.Run(c.name, func(t *testing.T) {
			old := fixable(t)
			if err := old.s.startFix(pr812); err != nil {
				t.Fatal(err)
			}
			if c.session != "" {
				old.fixOpened(old.drain(), c.session)
			}
			h := start(t, filepath.Dir(old.s.path))
			h.s.prs = map[string]string{pr812: "ci_failed", pr430: "conflict"}
			h.reply(find(h.init, "sessions/list"), c.list)
			f := h.s.st.fixOf(pr812)
			if f == nil || (f.State == "running") != c.running || len(spoken(h, "fix_done")) != 0 {
				t.Fatalf("fix %+v, bubble %+v", f, spoken(h, "fix_done"))
			}
			if !c.running {
				if f.State != "cancelled" {
					t.Errorf("fix %+v", f)
				}
				if err := h.s.startFix(pr430); err != nil {
					t.Errorf("after the restart: %v", err)
				}
				return
			}
			if _, in := h.s.states["claude\x00s9"]; in {
				t.Error("the fix session went into states")
			}
			h.reply(find(h.ended("s9", "end_turn"), "sessions/read"), `{"items":[`+agent("Ajustei.")+`],"total":1}`)
			if f.State != "fixed" || len(spoken(h, "fix_done")) != 1 {
				t.Errorf("fix %+v", f)
			}
		})
	}
}

func TestSessionGoneMidFix(t *testing.T) {
	h := fixable(t)
	stale := find(h.init, "sessions/list")
	if err := h.s.startFix(pr812); err != nil {
		t.Fatal(err)
	}
	open := find(h.drain(), "sessions/open")
	h.reply(stale, `[]`) // asked before the fix, answered while it opens
	if h.s.st.fixing() == nil {
		t.Fatal("a list answered while opening ended the fix")
	}
	h.reply(open, `{"agent":"claude","session":"f1"}`)
	if len(h.s.states) != 0 {
		t.Fatalf("states %v", h.s.states)
	}
	ticked := func() map[string]any {
		var list map[string]any
		for range listEvery {
			h.s.tick()
			if l := find(h.drain(), "sessions/list"); l != nil {
				list = l
			}
		}
		if list == nil {
			t.Fatal("no sessions/list while fixing")
		}
		return list
	}
	h.reply(ticked(), `[{"agent":"claude","session":"f1","state":"working"}]`)
	if _, in := h.s.states["claude\x00f1"]; in || h.s.st.fixing() == nil {
		t.Fatalf("listed: states %v, fixing %+v", h.s.states, h.s.st.fixing())
	}
	h.reply(ticked(), `[]`)
	if f := h.s.st.fixOf(pr812); f.State != "cancelled" || len(spoken(h, "fix_done")) != 0 {
		t.Errorf("gone: %+v", f)
	}
}

func TestDigestSkipsFixSessions(t *testing.T) {
	h, prompts := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	h.s.st.Fixes = []Fix{{URL: pr430, Agent: "claude", Session: "f0", State: "fixed"}, {URL: pr812, Agent: "claude", Session: "f1", State: "running"}}
	list := find(h.sleep(), "sessions/list")
	var reads []string
	for _, m := range h.reply(list, `[{"agent":"claude","session":"f0"},{"agent":"claude","session":"f1"},{"agent":"claude","session":"a"}]`) {
		if m["method"] == "sessions/read" {
			reads = append(reads, paramsOf(m)["session"].(string))
			h.reply(m, `{"items":[`+user("oi a")+`],"total":1}`)
		}
	}
	if !slices.Equal(reads, []string{"a"}) {
		t.Fatalf("reads %v", reads)
	}
	h.dreamt()
	if len(*prompts) != 1 || !strings.Contains((*prompts)[0], "Owner: oi a") {
		t.Errorf("prompts %q", *prompts)
	}
	for k := range h.s.st.Cursors {
		if strings.HasSuffix(k, "\x00f0") || strings.HasSuffix(k, "\x00f1") {
			t.Errorf("cursor %q", k)
		}
	}
}

func TestPrFixOffers(t *testing.T) {
	h := withHatched(t)
	offer := " Quer que eu corrija? Me chame no cartão ou com @" + mentionName(h.s.st.Pet) + "."
	h.send(prsEvent("approved"))
	h.send(prsEvent("ci_failed"))
	if l := spoken(h, "pr_fix"); len(l) != 1 || l[0].Text != fallback["pr_fix"][0]+offer {
		t.Fatalf("offer %+v", l)
	}
	h.s.st.Lines = map[string][]string{"pr_fix": {strings.Repeat("é", 140)}}
	h.send(prsEvent("approved", "conflict"))
	l := spoken(h, "pr_fix")
	if len(l) != 1 || l[0].URL != pull(2) {
		t.Fatalf("lines %+v", l)
	}
	if text := l[0].Text; utf8.RuneCountInString(text) != maxBubble || !strings.HasSuffix(text, "é…"+offer) {
		t.Errorf("long line %d runes: %q", utf8.RuneCountInString(text), text)
	}
}

func TestCardFixes(t *testing.T) {
	h := petted(t)
	empty := section(t, h, "s-fix")
	if empty["title"] != "Fixes" || empty["badge"] != "0" {
		t.Errorf("empty %v", empty)
	}
	if k := empty["children"].([]any)[0].(map[string]any); k["text"] != "No PR needs a fix." || k["muted"] != true {
		t.Errorf("empty text %v", k)
	}
	b, _ := json.Marshal(h.s.cardTree(h.now))
	var tree map[string]any
	json.Unmarshal(b, &tree)
	var ids []any
	for _, k := range tree["children"].([]any) {
		ids = append(ids, k.(map[string]any)["id"])
	}
	if i := slices.Index(ids, any("s-fix")); i < 1 || ids[i-1] != "s-todo" {
		t.Errorf("sections %v", ids)
	}
	const pr5, pr9 = "https://github.com/o/api/pull/5", "https://github.com/o/old/pull/9"
	h.s.prs = map[string]string{pr812: "ci_failed", pr430: "conflict", pr77: "approved", pr5: "changes_requested"}
	h.s.st.Fixes = []Fix{
		{URL: pr77, Agent: "claude", Session: "f7", State: "fixed", Report: "Ajustei o teste.", Started: h.now.Add(-3 * time.Hour)},
		{URL: pr430, Agent: "claude", Session: "f0", State: "failed", Report: "Não consegui mesclar.", Started: h.now.Add(-2 * time.Hour)},
		{URL: pr9, State: "cancelled", Started: h.now.Add(-time.Hour)},
		{URL: pr812, Agent: "claude", Session: "f1", State: "running", Started: h.now},
	}
	sec := section(t, h, "s-fix")
	if sec["badge"] != "3" {
		t.Errorf("badge %v", sec["badge"])
	}
	table := sec["children"].([]any)[0].(map[string]any)
	if b, _ := json.Marshal(table["columns"]); string(b) != `[{"title":"Pull request","width":120},{"title":"Status"},{"title":"","width":64},{"title":"","width":96}]` {
		t.Errorf("columns %s", b)
	}
	start := func(url, name string) string {
		return `{"confirm":{"confirm_label":"Fix","text":"A background session fixes ` + name + ` and pushes to its branch. It never merges or deploys.","title":"Fix this PR?"},"id":"fix-start-` + url + `","label":"Fix","type":"button"}`
	}
	show := func(url string) string { return `{"id":"fix-show-` + url + `","label":"Open session","type":"button"}` }
	want := []string{
		`["inventories#812","fixing…",{"id":"fix-cancel-` + pr812 + `","label":"Cancel","type":"button"},` + show(pr812) + `]`,
		`["api#5","changes requested",` + start(pr5, "api#5") + `,""]`,
		`["wai#430","conflict · couldn't fix: Não consegui mesclar.",` + start(pr430, "wai#430") + `,` + show(pr430) + `]`,
		`["old#9","cancelled","",""]`,
		`["front#77","fixed: Ajustei o teste.","",` + show(pr77) + `]`,
	}
	rows := table["rows"].([]any)
	if len(rows) != len(want) {
		t.Fatalf("rows %v", rows)
	}
	for i, r := range rows {
		if b, _ := json.Marshal(r.(map[string]any)["cells"]); string(b) != want[i] {
			t.Errorf("row %d\n got %s\nwant %s", i, b, want[i])
		}
	}

	h.action("fix-start-" + pr5)
	if l := spoken(h, "fix_refused"); len(l) != 1 || l[0].Text != "já estou corrigindo o PR inventories#812" || l[0].Prio != 2 || l[0].Sticky {
		t.Errorf("refused %+v", l)
	}
	showMsg := find(h.action("fix-show-"+pr430), "sessions/show")
	if p := paramsOf(showMsg); showMsg == nil || p["agent"] != "claude" || p["session"] != "f0" || h.s.pending[int(showMsg["id"].(float64))].fix != pr430 {
		t.Fatalf("show %v", showMsg)
	}
	h.fail(showMsg)
	if !h.s.chat.showAt.IsZero() {
		t.Error("the fix's show retries as the chat's")
	}
	h.action("fix-cancel-" + pr812)
	if find(h.action("fix-start-"+pr5), "sessions/open") == nil || h.s.st.fixing().URL != pr5 {
		t.Errorf("start %+v", h.s.st.fixing())
	}
}

// listTick ticks until the pet asks sessions/list.
func (h *harness) listTick() map[string]any {
	h.t.Helper()
	for range listEvery {
		h.s.tick()
		if l := find(h.drain(), "sessions/list"); l != nil {
			return l
		}
	}
	h.t.Fatal("no sessions/list")
	return nil
}

func TestFixEndedWhileThePetWasDown(t *testing.T) {
	for _, c := range []struct {
		name, state, report string
		read                bool
	}{
		{"idle", "idle", "Ajustei.", true},
		{"error", "error", "o agente parou (error)", false},
	} {
		t.Run(c.name, func(t *testing.T) {
			old := fixable(t)
			if err := old.s.startFix(pr812); err != nil {
				t.Fatal(err)
			}
			old.fixOpened(old.drain(), "s9")
			h := start(t, filepath.Dir(old.s.path))
			h.s.prs = map[string]string{pr812: "ci_failed"}
			list := `[{"agent":"claude","session":"s9","state":"` + c.state + `"}]`
			read := find(h.reply(find(h.init, "sessions/list"), list), "sessions/read")
			if (read != nil) != c.read {
				t.Fatalf("read %v", read)
			}
			if c.read {
				if p := paramsOf(read); p["session"] != "s9" || h.s.pending[int(read["id"].(float64))].fix != pr812 {
					t.Fatalf("read %v", p)
				}
				if find(h.reply(h.listTick(), list), "sessions/read") != nil {
					t.Fatal("a second read while the first is pending")
				}
				h.reply(read, `{"items":[`+agent("Ajustei.")+`],"total":1}`)
			}
			f := h.s.st.fixOf(pr812)
			if f.State == "running" || f.Report != c.report || len(spoken(h, "fix_done")) != 1 {
				t.Errorf("fix %+v, bubble %+v", f, spoken(h, "fix_done"))
			}
		})
	}
	t.Run("same run", func(t *testing.T) {
		h := fixRunning(t)
		if find(h.reply(h.listTick(), `[{"agent":"claude","session":"f1","state":"idle"}]`), "sessions/read") != nil || h.s.st.fixing() == nil {
			t.Fatal("an idle listing in the run that opened the session read a report")
		}
	})
}

func TestDigestSkipsEveryFixSession(t *testing.T) {
	h, prompts := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	h.s.prs = map[string]string{pr812: "ci_failed", pr430: "conflict"}
	h.drain()
	fix := func(url string) []map[string]any {
		t.Helper()
		if err := h.s.startFix(url); err != nil {
			t.Fatal(err)
		}
		return h.drain()
	}
	h.fixOpened(fix(pr812), "f1")
	h.s.cancelFix(pr812)
	h.fixOpened(fix(pr812), "f2") // the PR's second fix replaces the first in Fixes
	h.s.cancelFix(pr812)
	opening := fix(pr430)
	h.s.cancelFix(pr430)
	h.fixOpened(opening, "f3") // opened after its cancel
	h.drain()
	var reads []string
	for _, m := range h.reply(find(h.sleep(), "sessions/list"), `[{"agent":"claude","session":"f1"},{"agent":"claude","session":"f2"},{"agent":"claude","session":"f3"},{"agent":"claude","session":"a"}]`) {
		if m["method"] == "sessions/read" {
			reads = append(reads, paramsOf(m)["session"].(string))
			h.reply(m, `{"items":[`+user("oi a")+`],"total":1}`)
		}
	}
	if !slices.Equal(reads, []string{"a"}) {
		t.Fatalf("reads %v", reads)
	}
	h.dreamt()
	if len(*prompts) != 1 {
		t.Errorf("prompts %q", *prompts)
	}
}
