package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
)

// walk calls f on every node of the tree, parents first.
func walk_(v any, f func(map[string]any)) {
	switch v := v.(type) {
	case map[string]any:
		f(v)
		for _, k := range []string{"children", "tabs", "items"} {
			walk_(v[k], f)
		}
	case []any:
		for _, e := range v {
			walk_(e, f)
		}
	}
}

func asJSON(tree any) any {
	b, _ := json.Marshal(tree)
	var v any
	json.Unmarshal(b, &v)
	return v
}

func byID(t *testing.T, tree node, id string) map[string]any {
	t.Helper()
	var found map[string]any
	walk_(asJSON(tree), func(n map[string]any) {
		if n["id"] == id && found == nil {
			found = n
		}
	})
	if found == nil {
		t.Fatalf("no node %q", id)
	}
	return found
}

func hasID(tree node, id string) bool {
	has := false
	walk_(asJSON(tree), func(n map[string]any) { has = has || n["id"] == id })
	return has
}

// buttons are the ids of the buttons under n, in order.
func buttons(n map[string]any) []string {
	var ids []string
	walk_(n, func(k map[string]any) {
		if k["type"] == "button" {
			ids = append(ids, k["id"].(string))
		}
	})
	return ids
}

// texts are the text of every text node under n.
func textsOf(n map[string]any) []string {
	var out []string
	walk_(n, func(k map[string]any) {
		if s, ok := k["text"].(string); ok {
			out = append(out, s)
		}
	})
	return out
}

func (h *harness) act(id string, values string) []map[string]any {
	return h.send(`{"jsonrpc":"2.0","id":5,"method":"panel/action","params":{"panel":"card","action_id":"` + id + `","values":` + values + `}}`)
}

func (h *harness) card() node { return h.s.cardTree(h.now) }

func TestCardHeader(t *testing.T) {
	h := petted(t)
	p := h.s.st.Pet
	p.Species, p.XP = "gotinha", xpFor(4)+10
	head := byID(t, h.card(), "head")
	txt := strings.Join(textsOf(head), "|")
	for _, want := range []string{p.Name, formOf(p).Name + " · Lv 4", fmt.Sprintf("10 / %d XP to Lv 5", xpFor(5)-xpFor(4))} {
		if !strings.Contains(txt, want) {
			t.Errorf("head lacks %q: %s", want, txt)
		}
	}
	if status := byID(t, h.card(), "status"); status["text"] != "Idle" {
		t.Errorf("status %v", status)
	}
	h.s.st.Owned = []Owned{{Agent: "claude", Session: "t1", Kind: "task", Title: "Revise o PR 12", State: "working"}}
	if status := byID(t, h.card(), "status"); status["text"] != "Working · Revise o PR 12" {
		t.Errorf("working %v", status)
	}
	h.s.st.Owned = nil
	h.s.lastEvent = time.Date(2026, 11, 16, 22, 20, 0, 0, time.UTC)
	h.now = time.Date(2026, 11, 16, 23, 0, 0, 0, time.UTC)
	if status := byID(t, h.card(), "status"); status["text"] != "Asleep since 22:40" {
		t.Errorf("asleep %v", status)
	}
}

func TestCardEggStillHasTabs(t *testing.T) {
	h := start(t, t.TempDir())
	tree := h.card()
	if txt := strings.Join(textsOf(byID(t, tree, "head")), "|"); !strings.Contains(txt, "Hatching…") {
		t.Errorf("head %s", txt)
	}
	for _, id := range []string{"tabs", "now", "memory", "creature", "hatch", "s-dex"} {
		byID(t, tree, id)
	}
	if hasID(tree, "ask-0") {
		t.Error("an egg cannot be asked")
	}
}

func TestCardAskSendsAMention(t *testing.T) {
	h := petted(t)
	byID(t, h.card(), "ask-0")
	if got := h.act("ask-0", `{"ask-0":"  "}`); find(got, "sessions/open") != nil || !hasID(h.card(), "ask-0") {
		t.Error("an empty ask sent something")
	}
	open := find(h.act("ask-0", `{"ask-0":"oi"}`), "sessions/open")
	if open == nil || !strings.HasSuffix(paramsOf(open)["prompt"].(string), "oi") || paramsOf(open)["send"] != true {
		t.Fatalf("open %v", open)
	}
	if !hasID(h.card(), "ask-1") || hasID(h.card(), "ask-0") {
		t.Error("the ask input kept its id")
	}
	if !h.s.chat.busy {
		t.Error("not asked")
	}
}

func TestCardNowNeedsYou(t *testing.T) {
	h := petted(t)
	h.s.prs = map[string]string{pr812: "ci_failed"}
	h.s.st.addCommitment("Mandar planilha", "Ana", "", "https://teams/1", "")
	h.s.st.Owned = []Owned{{Agent: "claude", Session: "t1", Kind: "task", Title: "Revisar", State: "needs_you", Waiting: "r1"}}
	tree := h.card()
	var ids []string
	for _, id := range buttons(byID(t, tree, "needs")) {
		if !strings.HasPrefix(id, "todo-drop-") {
			ids = append(ids, id)
		}
	}
	if want := []string{"fix-start-" + pr812, "todo-done-1", "owned-show-t1"}; !slices.Equal(ids, want) {
		t.Errorf("buttons %v, want %v", ids, want)
	}
	var tabs []any
	walk_(asJSON(tree), func(n map[string]any) {
		if n["id"] == "now" {
			tabs = append(tabs, n["badge"])
		}
	})
	if len(tabs) != 1 || tabs[0] != "3" {
		t.Errorf("now badge %v", tabs)
	}
	if hasID(tree, "quiet") {
		t.Error("quiet with needs")
	}
	show := find(h.act("owned-show-t1", `{}`), "sessions/show")
	if p := paramsOf(show); show == nil || p["session"] != "t1" || h.s.pending[int(show["id"].(float64))].owned != "claude\x00t1" {
		t.Errorf("show %v", show)
	}
	h.reply(show, `null`)
	if !h.s.st.Owned[0].Shown {
		t.Error("owned-show did not mark the session shown")
	}
}

func TestCardNowWorkingOn(t *testing.T) {
	h := petted(t)
	h.s.st.Owned = []Owned{{Agent: "claude", Session: "t1", Kind: "task", Title: "Migrar", State: "working"}}
	h.s.st.Fixes = []Fix{{URL: pr812, Agent: "claude", Session: "f1", State: "running", Started: h.now}}
	w := byID(t, h.card(), "working")
	if got, want := buttons(w), []string{"owned-show-t1", "fix-show-" + pr812, "fix-cancel-" + pr812}; !slices.Equal(got, want) {
		t.Errorf("buttons %v, want %v", got, want)
	}
	if hasID(h.card(), "needs") {
		t.Error("needs with nothing to answer")
	}
}

func TestCardLastAnswer(t *testing.T) {
	h := opened(t)
	if hasID(h.card(), "answer") {
		t.Error("answer before one came")
	}
	h.answer(`[{"kind":"agent","text":"**ok**\nmais"}]`)
	a := byID(t, h.card(), "answer")
	var md string
	walk_(a, func(n map[string]any) {
		if n["type"] == "markdown" {
			md = n["text"].(string)
		}
	})
	if md != "**ok**\nmais" || !slices.Contains(textsOf(a), "oi") || !slices.Equal(buttons(a), []string{"chat-show"}) {
		t.Errorf("answer %v", a)
	}
	show := find(h.act("chat-show", `{}`), "sessions/show")
	if p := paramsOf(show); show == nil || p["agent"] != "claude" || p["session"] != "s1" {
		t.Errorf("show %v", show)
	}
}

func TestCardQuietAndAsleep(t *testing.T) {
	h := petted(t)
	name := mentionName(h.s.st.Pet)
	tree := h.card()
	if q := byID(t, tree, "quiet"); q["text"] != "All clear. Ask "+name+" anything." {
		t.Errorf("quiet %v", q)
	}
	for _, id := range []string{"needs", "working", "answer"} {
		if hasID(tree, id) {
			t.Errorf("%s in an empty now", id)
		}
	}
	h.now = h.now.Add(time.Hour)
	if q := byID(t, h.card(), "quiet"); q["text"] != name+" is asleep. Ask and it wakes up." {
		t.Errorf("asleep %v", q)
	}
}

func TestCardToday(t *testing.T) {
	h := petted(t)
	st := &h.s.st
	st.RoundDay, st.Rounds, st.FixDay, st.FixesToday, st.DreamDay, st.Dreams = "2026-11-16", 2, "2026-11-16", 1, "2026-11-16", 3
	want := fmt.Sprintf("Today · Teams rounds 2/5 · fixes 1/%d · digests 3/6", fixesADay)
	if got := byID(t, h.card(), "today")["text"]; got != want {
		t.Errorf("today %v, want %v", got, want)
	}
	st.RoundDay = "2026-11-15"
	if got := byID(t, h.card(), "today")["text"]; !strings.Contains(got.(string), "rounds 0/5") {
		t.Errorf("another day %v", got)
	}
}

func TestCardMemory(t *testing.T) {
	h := petted(t)
	st := &h.s.st
	st.remember("Abre PRs como draft", true, "taught", h.now)
	st.remember("Usa o GitHub CLI", false, "observed", h.now)
	st.remember("Trabalha no wai à noite", false, "observed", h.now)
	tree := h.card()
	pinned := byID(t, tree, "pinned")
	b, _ := json.Marshal(pinned)
	if !strings.Contains(string(b), `{"id":"mem-pin-1","label":"Unpin"}`) || !strings.Contains(string(b), "Abre PRs como draft") {
		t.Errorf("pinned %s", b)
	}
	if l := byID(t, tree, "learned"); l["title"] != "Learned 2" {
		t.Errorf("learned %v", l)
	}
	mb, _ := json.Marshal(byID(t, tree, "learned"))
	if !strings.Contains(string(mb), `"id":"mem-del-2"`) || !strings.Contains(string(mb), `"danger":true`) || !strings.Contains(string(mb), `"confirm":{`) {
		t.Errorf("learned %s", mb)
	}
	byID(t, tree, "remember-0")
	h.act("remember-0", `{"remember-0":"usa pnpm"}`)
	if i := st.memoryAt(4); i < 0 || st.Memories[i].Pinned || st.Memories[i].Text != "usa pnpm" {
		t.Errorf("memories %+v", st.Memories)
	}
	if tree := h.card(); !hasID(tree, "remember-1") || hasID(tree, "remember-0") {
		t.Error("the remember input kept its id")
	}
	if h.act("remember-1", `{"remember-1":"meu email é ana@example.com"}`); st.memoryAt(5) >= 0 || len(spoken(h, "memory_refused")) != 1 {
		t.Errorf("secret kept or not refused: %+v", st.Memories)
	}
	raw, _ := os.ReadFile(h.s.path)
	if !strings.Contains(string(raw), "usa pnpm") {
		t.Error("remember not saved")
	}
}

func TestCardCreature(t *testing.T) {
	h := petted(t)
	h.s.st.Pet.Species, h.s.st.Pet.XP = "gotinha", xpFor(8)
	h.s.st.Past = []Pet{{Name: "Velho", Species: "gotinha", Born: h.now}}
	tree := h.card()
	l := lineByID("gotinha")
	if evo := textsOf(byID(t, tree, "evo")); len(evo) == 0 || evo[0] != "✓ "+l.Forms[0].Name {
		t.Errorf("evo %v", evo)
	}
	if n := len(byID(t, tree, "traits")["items"].([]any)); n != len(statNames) {
		t.Errorf("traits %d", n)
	}
	for _, id := range []string{"name", "rename", "hatch", "eggs"} {
		byID(t, tree, id)
	}
	for _, id := range []string{"s-dex-list", "s-past"} {
		if s := byID(t, tree, id); s["open"] != false {
			t.Errorf("%s %v", id, s)
		}
	}
	// The collection is a grid of thumbnails: seen forms in colour, the rest silhouettes.
	var grid []any
	for _, k := range byID(t, tree, "s-dex")["children"].([]any) {
		if k := k.(map[string]any); k["type"] == "row" {
			grid = k["children"].([]any)
		}
	}
	coloured, shadows := 0, 0
	for _, g := range grid {
		switch pal := g.(map[string]any)["palette"].([]any); {
		case len(pal) == 2 && pal[0] == "plate-ink" && strings.HasPrefix(pal[1].(string), "plate-"):
			coloured++
		case len(pal) == 1 && pal[0] == "dim":
			shadows++
		}
	}
	if seen := len(h.s.st.Seen); len(grid) != 40 || coloured != seen || shadows != 40-seen {
		t.Errorf("grid %d: %d coloured, %d silhouettes, %d seen", len(grid), coloured, shadows, seen)
	}
	if evo := byID(t, tree, "evo"); !strings.Contains(fmt.Sprint(evo), "plate-ink") {
		t.Errorf("the evolution row has art: %v", evo)
	}
	if b, _ := json.Marshal(byID(t, tree, "s-past")); !strings.Contains(string(b), `{"title":"Familiar"}`) {
		t.Errorf("past %s", b)
	}
}

func TestCardTodoActions(t *testing.T) {
	h := petted(t)
	st := &h.s.st
	st.addCommitment("Mandar planilha", "Ana", "", "https://teams/1", "")
	st.giveEvidence(1, "segue a planilha", "https://teams/10")
	st.addCommitment("Revisar PR", "Bruno", "2026-11-16", "https://teams/2", "")
	st.addCommitment("Ligar pro Caio", "Caio", "", "https://teams/3", "")
	needs := byID(t, h.card(), "needs")
	if got, want := buttons(needs), []string{"todo-done-1", "todo-not_yet-1", "todo-done-2", "todo-drop-2", "todo-done-3", "todo-drop-3"}; !slices.Equal(got, want) {
		t.Errorf("buttons %v, want %v", got, want)
	}
	h.action("todo-not_yet-1")
	h.action("todo-done-2")
	h.action("todo-drop-3")
	raw, _ := os.ReadFile(h.s.path)
	var disk State
	json.Unmarshal(raw, &disk)
	for i, want := range []string{"open", "done", "dropped"} {
		if c := disk.Commitments[i]; c.State != want {
			t.Errorf("#%d on disk %s, want %s", c.ID, c.State, want)
		}
	}
	if c := disk.Commitments[0]; !slices.Equal(c.Refused, []string{"https://teams/10"}) {
		t.Errorf("refused %v", c.Refused)
	}
	if tree := h.card(); hasID(tree, "todo-done-2") || hasID(tree, "todo-drop-3") || !hasID(tree, "todo-done-1") {
		t.Error("the card still offers closed commitments")
	}
}

func TestCardFixActions(t *testing.T) {
	const pr5, pr77 = "https://github.com/o/api/pull/5", "https://github.com/o/front/pull/77"
	h := petted(t)
	h.s.prs = map[string]string{pr812: "ci_failed", pr430: "conflict", pr77: "approved", pr5: "changes_requested"}
	h.s.st.Fixes = []Fix{
		{URL: pr430, Agent: "claude", Session: "f0", State: "failed", Report: "Não consegui mesclar.", Started: h.now.Add(-2 * time.Hour)},
		{URL: pr812, Agent: "claude", Session: "f1", State: "running", Started: h.now},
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
	if h.s.st.fixing() != nil {
		t.Error("fix-cancel left the fix running")
	}
	byID(t, h.card(), "fix-start-"+pr5)
	if find(h.action("fix-start-"+pr5), "sessions/open") == nil || h.s.st.fixing() == nil || h.s.st.fixing().URL != pr5 {
		t.Errorf("start %+v", h.s.st.fixing())
	}
}

func TestCardMemoryActions(t *testing.T) {
	h := petted(t)
	st := &h.s.st
	st.remember("Trabalha no wai à noite", false, "observed", h.now)
	st.remember("Usa o GitHub CLI", false, "observed", h.now)
	byID(t, h.card(), "mem-pin-2")
	h.action("mem-pin-2")
	if !st.Memories[1].Pinned {
		t.Error("mem-pin-2 did not pin")
	}
	byID(t, h.card(), "pinned")
	h.action("mem-pin-2")
	if st.Memories[1].Pinned {
		t.Error("mem-pin-2 did not unpin")
	}
	h.action("mem-del-1")
	if l := byID(t, h.card(), "learned"); l["title"] != "Learned 1" || st.memoryAt(1) >= 0 {
		t.Errorf("after delete %v", l)
	}
	raw, _ := os.ReadFile(h.s.path)
	if strings.Contains(string(raw), "Trabalha no wai") {
		t.Error("delete not saved")
	}
}

func TestCardDueLabels(t *testing.T) {
	h := petted(t)
	st := &h.s.st
	st.addCommitment("Late", "A", "2026-11-10", "https://teams/1", "")
	st.addCommitment("Today", "B", "2026-11-16", "https://teams/2", "")
	st.addCommitment("Future", "C", "2026-11-20", "https://teams/3", "")
	st.addCommitment("None", "D", "", "https://teams/4", "")
	got := strings.Join(textsOf(byID(t, h.card(), "needs")), "|")
	for _, want := range []string{"A late", "B today", "C Nov 20"} {
		if !strings.Contains(got, want) {
			t.Errorf("%q missing from %q", want, got)
		}
	}
	h.s.st.Pet.Stats[0] = 12
	h.card() // a stat above 10 must not panic
}

func TestBarItemCountsWhatNeedsYou(t *testing.T) {
	h := petted(t)
	items := func(msgs []map[string]any) (last map[string]any) {
		for _, m := range msgs {
			if m["method"] == "item/update" {
				last = m["params"].(map[string]any)
			}
		}
		return
	}
	if items(h.send(`{"jsonrpc":"2.0","method":"event/file_saved","params":{"path":"/x"}}`)) != nil {
		t.Fatal("nothing changed: no new item")
	}
	h.s.st.addCommitment("Mandar planilha", "Ana", "", "https://teams/1", "")
	h.s.st.addCommitment("Revisar PR", "Bruno", "", "https://teams/2", "")
	h.s.render()
	got := items(h.send(`{"jsonrpc":"2.0","method":"event/file_saved","params":{"path":"/x"}}`))
	if want := h.s.st.Pet.Name + " 2 need you"; got["item"] != "needs" || got["text"] != want || got["tone"] != "warning" {
		t.Fatalf("item = %v, want %q", got, want)
	}
	msgs := h.send(`{"jsonrpc":"2.0","id":3,"method":"item/action","params":{"item":"needs"}}`)
	if msgs[0]["id"] != 3.0 || msgs[1]["method"] != "panel/open" {
		t.Errorf("a click opens the card: %v", msgs)
	}
	h.action("todo-done-1")
	h.action("todo-done-2")
	if got := items(h.send(`{"jsonrpc":"2.0","method":"event/file_saved","params":{"path":"/x"}}`)); got != nil && got["text"] != nil {
		t.Errorf("nothing needs you: %v", got)
	}
}

// TestDumpTree writes the panels' trees to $WAI_DUMP_DIR for a screenshot (skipped without it).
func TestDumpTree(t *testing.T) {
	out := os.Getenv("WAI_DUMP_DIR")
	if out == "" {
		t.Skip("WAI_DUMP_DIR is not set")
	}
	h := petted(t)
	st := &h.s.st
	st.Pet.Name, st.Pet.Species, st.Pet.XP = "Gosma", "gotinha", xpFor(9)+40
	st.Eggs = 2
	for _, id := range []string{"gotinha", "gosma", "larvinha", "bug", "fagulha", "bit", "alevino", "bauzinho", "goblin", "grifinho", "drone", "dragaozinho", "fenix", "kraken"} {
		st.Seen[id] = id == "kraken"
	}
	st.Past = []Pet{{Name: "Velho", Species: "larvinha", Born: h.now, XP: 300}}
	st.addCommitment("Send the emissions export to Marina", "Marina Costa", "2026-11-10", "https://teams/1", "")
	st.addCommitment("Reply to Lucas about the staging deploy", "Lucas", "", "https://teams/2", "")
	st.remember("Answer in pt-BR, short", true, "taught", h.now)
	st.remember("Never touch main, always a worktree", true, "taught", h.now)
	st.remember("ext_host tests hang on macOS, use --test-threads=4", false, "observed", h.now)
	h.s.prs = map[string]string{"https://github.com/waycarbon/wai/pull/482": "changes_requested"}
	h.s.say("needs_you")
	h.s.render()
	write := func(name string, tree node) {
		b, _ := json.Marshal(tree)
		if err := os.WriteFile(filepath.Join(out, name), b, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write("familiar-dock.json", h.s.dockTree(h.now))
	for _, tab := range []string{"now", "memory", "creature"} {
		tree := h.card()
		for _, k := range tree["children"].([]node) {
			if k["type"] == "tabs" {
				k["value"] = tab
			}
		}
		write("familiar-card-"+tab+".json", tree)
	}
}
