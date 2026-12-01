package main

import (
	"encoding/json"
	"fmt"
	"os"
	"strings"
	"testing"
	"time"
)

func TestRememberAddsOrReinforces(t *testing.T) {
	st := newState()
	m, err := st.remember("Cria branches a partir de development", false, "taught", t0)
	if err != nil || m.ID != 1 || m.Source != "taught" || !m.Created.Equal(t0) {
		t.Fatalf("first %+v %v", m, err)
	}
	t1 := t0.Add(time.Hour)
	m, err = st.remember("  cria BRANCHES a partir de   development ", true, "observed", t1)
	if err != nil || m.ID != 1 || m.Reinforced != 1 || !m.Pinned || !m.Touched.Equal(t1) || len(st.Memories) != 1 {
		t.Fatalf("again %+v %v %d", m, err, len(st.Memories))
	}
	if m, _ = st.remember("Abre PRs como draft", false, "taught", t1); m.ID != 2 {
		t.Errorf("third id %d", m.ID)
	}
	if _, err := st.remember("   ", false, "taught", t1); err == nil {
		t.Error("empty text stored")
	}
	long := strings.Repeat("á", 300)
	if m, _ = st.remember(long, false, "taught", t1); len([]rune(m.Text)) != maxMemoryLen {
		t.Errorf("long text kept %d runes", len([]rune(m.Text)))
	}
}

func TestIdsAreNeverReused(t *testing.T) {
	st := newState()
	st.remember("um", false, "taught", t0)
	st.remember("dois", false, "taught", t0)
	st.forget(2)
	if m, _ := st.remember("três", false, "taught", t0); m.ID != 3 {
		t.Fatalf("after forget id %d", m.ID)
	}
	raw, _ := json.Marshal(st)
	var back State
	json.Unmarshal(raw, &back)
	if m, _ := back.remember("quatro", false, "taught", t0); m.ID != 4 {
		t.Errorf("after reload id %d", m.ID)
	}
}

func TestSecretsAreRefused(t *testing.T) {
	st := newState()
	for _, s := range []string{"meu email é ana@waycarbon.com", "token ghp_9aZk3LmQ8xT2vB7nC4dF1hJ6"} {
		if _, err := st.remember(s, false, "taught", t0); err == nil {
			t.Errorf("stored %q", s)
		}
	}
	if len(st.Memories) != 0 {
		t.Fatalf("memories %v", st.Memories)
	}
	if _, err := st.remember("Usa o GitHub CLI", false, "taught", t0); err != nil {
		t.Error(err)
	}
}

func TestRecallCountsUseAndCapsAtTen(t *testing.T) {
	st := newState()
	for i := range 12 {
		st.remember(fmt.Sprintf("Cria a branch %d a partir de development", i), false, "observed", t0)
	}
	st.remember("Abre PRs como draft", false, "taught", t0)
	t1 := t0.Add(time.Hour)
	got := st.recall("como faço branch?", t1)
	if len(got) != 10 {
		t.Fatalf("recall gave %d", len(got))
	}
	for _, m := range got {
		if strings.Contains(m.Text, "draft") {
			t.Errorf("unrelated %q", m.Text)
		}
	}
	used := 0
	for _, m := range st.Memories {
		if m.Uses == 1 && m.Touched.Equal(t1) {
			used++
		}
	}
	if used != 10 {
		t.Errorf("%d memories counted a use", used)
	}
	if got := st.recall("", t1); len(got) != 0 {
		t.Errorf("empty query gave %d", len(got))
	}
}

func TestCleanupKeepsPinned(t *testing.T) {
	st := newState()
	now := t0
	st.remember("velha", false, "observed", now.Add(-61*24*time.Hour))
	st.remember("fixa", true, "taught", now.Add(-400*24*time.Hour))
	st.cleanMemories(now)
	if len(st.Memories) != 1 || st.Memories[0].Text != "fixa" {
		t.Fatalf("after age cleanup %v", st.Memories)
	}
	for i := range 205 {
		m, _ := st.remember(fmt.Sprintf("memória %d", i), false, "observed", now.Add(time.Duration(i)*time.Minute))
		if i >= 5 {
			m.Uses = 1
		}
	}
	st.cleanMemories(now.Add(time.Hour))
	if len(st.Memories) != 201 {
		t.Fatalf("kept %d", len(st.Memories))
	}
	for _, m := range st.Memories {
		for i := range 5 {
			if m.Text == fmt.Sprintf("memória %d", i) {
				t.Errorf("kept the low scored %q", m.Text)
			}
		}
	}
}

func TestHatchKeepsMemories(t *testing.T) {
	st := newState()
	st.remember("Abre PRs como draft", true, "taught", t0)
	st.Hatch(seeded(), t0)
	st.Eggs = 1
	st.Hatch(seeded(), t0)
	st.Use(st.Past[0].Born.UnixNano(), t0)
	if len(st.Memories) != 1 || st.Memories[0].Text != "Abre PRs como draft" {
		t.Errorf("memories %v", st.Memories)
	}
}

func TestMemoryTools(t *testing.T) {
	h := petted(t)
	onDisk := func() State {
		t.Helper()
		raw, err := os.ReadFile(h.s.path)
		if err != nil {
			t.Fatal(err)
		}
		var st State
		json.Unmarshal(raw, &st)
		return st
	}
	_, reply := h.bridged("remember", `{"text":"Abre PRs como draft","pinned":true}`)
	if r := got(t, reply); r.Error != "" || !strings.Contains(string(r.Result), `"id":1`) {
		t.Fatalf("remember %+v", r)
	}
	if st := onDisk(); len(st.Memories) != 1 || !st.Memories[0].Pinned {
		t.Fatalf("disk after remember %v", st.Memories)
	}
	_, reply = h.bridged("list_memories", "")
	if r := got(t, reply); !strings.Contains(string(r.Result), "Abre PRs como draft") || h.s.st.Memories[0].Uses != 0 {
		t.Errorf("list %s uses %d", r.Result, h.s.st.Memories[0].Uses)
	}
	_, reply = h.bridged("recall", `{"query":"PRs draft"}`)
	if r := got(t, reply); !strings.Contains(string(r.Result), "Abre PRs como draft") || h.s.st.Memories[0].Uses != 1 {
		t.Errorf("recall %s uses %d", r.Result, h.s.st.Memories[0].Uses)
	}
	if st := onDisk(); st.Memories[0].Uses != 1 {
		t.Errorf("disk after recall %v", st.Memories)
	}
	_, reply = h.bridged("forget", `{"id":9}`)
	if r := got(t, reply); r.Error != "no memory 9" {
		t.Errorf("forget 9 %+v", r)
	}
	_, reply = h.bridged("forget", `{"id":1}`)
	if r := got(t, reply); r.Error != "" {
		t.Errorf("forget 1 %+v", r)
	}
	if st := onDisk(); len(st.Memories) != 0 {
		t.Errorf("disk after forget %v", st.Memories)
	}
	_, reply = h.bridged("remember", `{"text":"meu email é ana@waycarbon.com"}`)
	if r := got(t, reply); r.Error == "" {
		t.Errorf("remembered an email %+v", r)
	}
}

func TestBriefCarriesPinnedMemoriesAndTools(t *testing.T) {
	h := petted(t)
	h.s.st.remember("Abre PRs como draft", true, "taught", t0)
	h.s.st.remember("Trabalha no wai à noite", false, "observed", t0)
	b := h.s.brief()
	for _, want := range []string{"Abre PRs como draft", "recall", "remember", "forget", "list_memories"} {
		if !strings.Contains(b, want) {
			t.Errorf("brief misses %q", want)
		}
	}
	if strings.Contains(b, "Trabalha no wai à noite") || !strings.HasSuffix(b, "The user's message:") {
		t.Errorf("brief:\n%s", b)
	}
}

// section is the card's section with id, as JSON.
func section(t *testing.T, h *harness, id string) map[string]any {
	t.Helper()
	b, _ := json.Marshal(h.s.cardTree(h.now))
	var tree map[string]any
	json.Unmarshal(b, &tree)
	for _, k := range tree["children"].([]any) {
		if k := k.(map[string]any); k["id"] == id {
			return k
		}
	}
	t.Fatalf("no section %s in %s", id, b)
	return nil
}

func TestCardMemories(t *testing.T) {
	h := petted(t)
	empty := section(t, h, "s-mem")
	if want := "Nothing yet. It learns while it sleeps, or ask @" + mentionName(h.s.st.Pet) + " to remember something."; empty["children"].([]any)[0].(map[string]any)["text"] != want {
		t.Errorf("empty section %v", empty)
	}
	st := &h.s.st
	st.remember("Trabalha no wai à noite", false, "observed", h.now)
	m, _ := st.remember("Usa o GitHub CLI", false, "observed", h.now)
	m.Uses = 3
	st.remember("Abre PRs como draft", true, "taught", h.now)
	sec := section(t, h, "s-mem")
	if sec["title"] != "Memories" || sec["badge"] != "3" || sec["open"] != false {
		t.Errorf("section %v", sec)
	}
	table := sec["children"].([]any)[0].(map[string]any)
	b, _ := json.Marshal(table["columns"])
	if string(b) != `[{"title":"Memory"},{"title":"Used","width":48},{"title":"","width":64},{"title":"","width":64}]` {
		t.Errorf("columns %s", b)
	}
	var texts []string
	for _, r := range table["rows"].([]any) {
		texts = append(texts, r.(map[string]any)["cells"].([]any)[0].(string))
	}
	if strings.Join(texts, "|") != "Abre PRs como draft|Usa o GitHub CLI|Trabalha no wai à noite" {
		t.Errorf("order %v", texts)
	}
	first, _ := json.Marshal(table["rows"].([]any)[0])
	for _, want := range []string{`"3"`, `{"id":"mem-pin-3","label":"Unpin","type":"button"}`, `"id":"mem-del-3"`, `"confirm":{`} {
		if second, _ := json.Marshal(table["rows"].([]any)[1]); want == `"3"` && !strings.Contains(string(second), want) {
			t.Errorf("uses missing in %s", second)
		} else if want != `"3"` && !strings.Contains(string(first), want) {
			t.Errorf("row lacks %s: %s", want, first)
		}
	}
	h.action("mem-pin-2")
	if !st.Memories[1].Pinned {
		t.Error("mem-pin-2 did not pin")
	}
	h.action("mem-pin-2")
	if st.Memories[1].Pinned {
		t.Error("mem-pin-2 did not unpin")
	}
	h.action("mem-del-1")
	if sec := section(t, h, "s-mem"); sec["badge"] != "2" || st.memoryAt(1) >= 0 {
		t.Errorf("after delete %v", sec)
	}
	raw, _ := os.ReadFile(h.s.path)
	if strings.Contains(string(raw), "Trabalha no wai") {
		t.Error("delete not saved")
	}
}
