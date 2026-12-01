package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"strings"
	"testing"
	"time"
	"unicode/utf8"
)

// dreamer is a hatched pet whose digest runner keeps each prompt and answers out ("" fails).
func dreamer(t *testing.T, out string) (*harness, *[]string) {
	h, _ := withPet(t, `{}`)
	prompts := &[]string{}
	h.s.dream = func(ctx context.Context, system, prompt, schema string) ([]byte, error) {
		if system != dreamSystem || schema != dreamSchema {
			t.Errorf("digest asked with another system or schema")
		}
		*prompts = append(*prompts, prompt)
		if out == "" {
			return nil, errors.New("exit status 1")
		}
		return []byte(out), nil
	}
	return h, prompts
}

func dreamOut(structured string) string {
	return `{"type":"result","is_error":false,"result":"","structured_output":` + structured + `}`
}

// drain is what the pet wrote since the last call.
func (h *harness) drain() []map[string]any {
	var got []map[string]any
	for _, l := range strings.Split(strings.TrimSpace(h.out.String()), "\n") {
		var v map[string]any
		if json.Unmarshal([]byte(l), &v) == nil {
			got = append(got, v)
		}
	}
	h.out.Reset()
	return got
}

func (h *harness) sleep() []map[string]any {
	h.now = h.now.Add(sleepGap + time.Minute)
	h.s.render()
	return h.drain()
}

func (h *harness) wake() {
	h.s.lastEvent = h.now
	h.s.render()
	h.drain()
}

type sess struct {
	id, items string
	total     int
	fail      bool
}

// dreamOn sleeps and answers the digest's list with sessions and each read with its items.
func (h *harness) dreamOn(sessions ...sess) {
	h.t.Helper()
	list := find(h.sleep(), "sessions/list")
	if list == nil {
		h.t.Fatal("no sessions/list on falling asleep")
	}
	var l []string
	for _, x := range sessions {
		l = append(l, fmt.Sprintf(`{"agent":"claude","session":%q,"title":"title %s","state":"idle"}`, x.id, x.id))
	}
	reads := map[string]map[string]any{}
	for _, m := range h.reply(list, "["+strings.Join(l, ",")+"]") {
		if m["method"] == "sessions/read" {
			p := paramsOf(m)
			if p["limit"] != float64(dreamRead) {
				h.t.Errorf("read %v", p)
			}
			reads[p["session"].(string)] = m
		}
	}
	for _, x := range sessions {
		switch r := reads[x.id]; {
		case r == nil:
			h.t.Fatalf("no read for %s", x.id)
		case x.fail:
			h.fail(r)
		default:
			h.reply(r, fmt.Sprintf(`{"items":%s,"total":%d}`, x.items, x.total))
		}
	}
}

// dreamt waits for the runner's result and hands it to the pet.
func (h *harness) dreamt() {
	h.t.Helper()
	select {
	case d := <-h.s.dreamt:
		h.s.gotDream(d, h.now)
	case <-time.After(5 * time.Second):
		h.t.Fatal("no digest result")
	}
}

func user(text string) string  { return fmt.Sprintf(`{"kind":"user","text":%q}`, text) }
func agent(text string) string { return fmt.Sprintf(`{"kind":"agent","text":%q}`, text) }

func TestSleepDigestsWhatChanged(t *testing.T) {
	h, prompts := dreamer(t, dreamOut(`{"add":["Cria branches a partir de development"],"reinforce":[]}`))
	long := strings.Repeat("x", 300)
	items := "[" + user("uso branches de development") + "," + agent(long) + "," +
		`{"kind":"permission","request":"r1","title":"Run git push","options":[],"answered":"Allow once"}` + "," +
		`{"kind":"tool","title":"Read main.go","tool_kind":"read","status":"completed"}` + "]"
	h.dreamOn(sess{id: "a", items: items, total: 4})
	h.dreamt()
	p := (*prompts)[0]
	for _, want := range []string{`Session "title a":`, "Owner: uso branches de development", `Permission "Run git push": Allow once`} {
		if !strings.Contains(p, want) {
			t.Errorf("prompt misses %q:\n%s", want, p)
		}
	}
	if strings.Contains(p, strings.Repeat("x", agentCut+1)) || !strings.Contains(p, "Agent: "+strings.Repeat("x", agentCut-1)) || strings.Contains(p, "Read main.go") {
		t.Errorf("agent text not cut or tool item kept:\n%s", p)
	}
	st := h.s.st
	if len(st.Memories) != 1 || st.Memories[0].Source != "observed" || st.Cursors["claude\x00a"] != 4 {
		t.Fatalf("memories %v cursors %v", st.Memories, st.Cursors)
	}
	if st.Diary[len(st.Diary)-1].Text != "dreamt about the day" || st.Dreams != 1 || h.s.dg.busy {
		t.Errorf("diary %v dreams %d busy %v", st.Diary, st.Dreams, h.s.dg.busy)
	}
	raw, _ := os.ReadFile(h.s.path)
	if !strings.Contains(string(raw), "Cria branches a partir de development") {
		t.Error("not saved")
	}
}

func TestDigestReadsOnlyPastTheCursor(t *testing.T) {
	h, prompts := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	h.s.st.Cursors = map[string]int{"claude\x00a": 3, "claude\x00b": 9}
	five := func(s string) string {
		var it []string
		for i := range 5 {
			it = append(it, user(fmt.Sprintf("%s%d", s, i)))
		}
		return "[" + strings.Join(it, ",") + "]"
	}
	h.dreamOn(sess{id: "a", items: five("a"), total: 5}, sess{id: "b", items: five("b"), total: 5})
	h.dreamt()
	p := (*prompts)[0]
	for _, w := range []string{"Owner: a3", "Owner: a4", "Owner: b0", "Owner: b4"} {
		if !strings.Contains(p, w) {
			t.Errorf("misses %q", w)
		}
	}
	if strings.Contains(p, "Owner: a2") {
		t.Errorf("read before the cursor:\n%s", p)
	}
	if c := h.s.st.Cursors; c["claude\x00a"] != 5 || c["claude\x00b"] != 5 {
		t.Errorf("cursors %v", c)
	}
}

func TestWaitingCardHoldsTheCursor(t *testing.T) {
	h, _ := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	items := "[" + user("faz o deploy") + `,{"kind":"permission","request":"r1","title":"Run deploy","options":[],"answered":null}]`
	h.dreamOn(sess{id: "a", items: items, total: 2})
	h.dreamt()
	if c := h.s.st.Cursors["claude\x00a"]; c != 1 {
		t.Errorf("cursor %d, want the waiting card's index 1", c)
	}
}

func TestNothingNewRunsNothing(t *testing.T) {
	h, prompts := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	h.s.st.Cursors = map[string]int{"claude\x00a": 2, "claude\x00gone": 7}
	h.dreamOn(sess{id: "a", items: "[" + user("velho") + "," + user("velho") + "]", total: 2})
	if len(*prompts) != 0 || h.s.st.Dreams != 0 || h.s.dg.busy {
		t.Errorf("ran %d, dreams %d, busy %v", len(*prompts), h.s.st.Dreams, h.s.dg.busy)
	}
	if c := h.s.st.Cursors; len(c) != 1 || c["claude\x00a"] != 2 {
		t.Errorf("closed session's cursor not dropped: %v", c)
	}
}

func TestOwnChatGivesOnlyOwnerMessages(t *testing.T) {
	h, prompts := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	h.s.chat.agent, h.s.chat.session = "claude", "pet"
	items := "[" + user(h.s.brief()+"\n\nlembra que eu abro PR como draft") + "," + agent("Anotado, vou lembrar!") + "," + user("valeu") + "]"
	h.dreamOn(sess{id: "pet", items: items, total: 3})
	h.dreamt()
	p := (*prompts)[0]
	if !strings.Contains(p, "Owner: lembra que eu abro PR como draft") || !strings.Contains(p, "Owner: valeu") {
		t.Errorf("owner's messages missing:\n%s", p)
	}
	if strings.Contains(p, "Anotado") || strings.Contains(p, "MCP server") {
		t.Errorf("the pet's own words or brief in the digest:\n%s", p)
	}
}

func TestOwnChatKnownAfterRestart(t *testing.T) {
	h, prompts := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	open := find(h.mention("oi"), "sessions/open")
	h.reply(open, `{"agent":"claude","session":"old"}`)
	h.s.chat = chat{} // the extension restarts; wai keeps the session open
	h.s.load()
	items := "[" + user(h.s.brief()+"\n\noi") + "," + agent("Oi! Tudo certo por aqui.") + "]"
	h.dreamOn(sess{id: "old", items: items, total: 2})
	h.dreamt()
	if p := (*prompts)[0]; !strings.Contains(p, "Owner: oi") || strings.Contains(p, "Tudo certo") || strings.Contains(p, "MCP server") {
		t.Errorf("the pet's old chat digested as a stranger's:\n%s", p)
	}
}

func TestReadErrorStillFinishes(t *testing.T) {
	h, prompts := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	h.dreamOn(sess{id: "a", fail: true}, sess{id: "b", items: "[" + user("oi b") + "]", total: 1})
	h.dreamt()
	if len(*prompts) != 1 || !strings.Contains((*prompts)[0], "Owner: oi b") {
		t.Errorf("prompts %q", *prompts)
	}
	h.wake()
	h.dreamOn(sess{id: "a", fail: true}, sess{id: "b", fail: true})
	if h.s.dg.busy || len(*prompts) != 1 {
		t.Errorf("busy %v after both reads failed, prompts %d", h.s.dg.busy, len(*prompts))
	}
}

func TestSixDreamsADay(t *testing.T) {
	h, _ := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	h.s.st.DreamDay, h.s.st.Dreams = h.now.Format("2006-01-02"), maxDreams
	if find(h.sleep(), "sessions/list") != nil {
		t.Fatal("a 7th digest today")
	}
	h.wake()
	h.s.st.DreamDay = h.now.Add(-24 * time.Hour).Format("2006-01-02")
	h.dreamOn(sess{id: "a", items: "[" + user("oi") + "]", total: 1})
	h.dreamt()
	if h.s.st.Dreams != 1 || h.s.st.DreamDay != h.now.Format("2006-01-02") {
		t.Errorf("day %s dreams %d", h.s.st.DreamDay, h.s.st.Dreams)
	}
}

func TestDreamFailureBacksOff(t *testing.T) {
	h, _ := dreamer(t, "")
	h.s.st.Cursors = map[string]int{"claude\x00a": 0}
	h.dreamOn(sess{id: "a", items: "[" + user("oi") + "]", total: 1})
	h.dreamt()
	if len(h.s.st.Memories) != 0 || h.s.st.Cursors["claude\x00a"] != 0 || !h.s.dreamFailed.Equal(h.now) {
		t.Fatalf("after failure: memories %v cursors %v failed %v", h.s.st.Memories, h.s.st.Cursors, h.s.dreamFailed)
	}
	h.wake()
	if find(h.sleep(), "sessions/list") != nil {
		t.Error("digest within the backoff")
	}
	h.wake()
	h.now = h.now.Add(10 * time.Minute)
	if find(h.sleep(), "sessions/list") == nil {
		t.Error("no digest after the backoff")
	}
}

func TestInputIsCapped(t *testing.T) {
	h, prompts := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	var it []string
	for i := range 200 {
		it = append(it, user(fmt.Sprintf("%03d %s", i, strings.Repeat("y", 600))))
	}
	h.dreamOn(sess{id: "a", items: "[" + strings.Join(it, ",") + "]", total: 200})
	h.dreamt()
	p := (*prompts)[0]
	if n := utf8.RuneCountInString(p); n > maxDreamInput+1000 {
		t.Errorf("prompt has %d runes", n)
	}
	if strings.Contains(p, strings.Repeat("y", userCut)) {
		t.Error("owner's message not cut")
	}
	c := h.s.st.Cursors["claude\x00a"]
	if c == 0 || c >= 200 || strings.Contains(p, fmt.Sprintf("Owner: %03d", c)) || !strings.Contains(p, fmt.Sprintf("Owner: %03d", c-1)) {
		t.Errorf("cursor %d is not the first item left out", c)
	}
}

func TestUnknownReinforceIdIgnored(t *testing.T) {
	h, _ := dreamer(t, dreamOut(`{"add":[],"reinforce":[1,99]}`))
	h.s.st.remember("Abre PRs como draft", false, "taught", h.now)
	h.dreamOn(sess{id: "a", items: "[" + user("abre o PR") + "]", total: 1})
	h.dreamt()
	if m := h.s.st.Memories; len(m) != 1 || m[0].Reinforced != 1 {
		t.Errorf("memories %v", m)
	}
}

func TestOnceASleep(t *testing.T) {
	h, _ := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	h.dreamOn(sess{id: "a", items: "[" + user("oi") + "]", total: 1})
	h.dreamt()
	h.now = h.now.Add(time.Hour)
	h.s.render()
	if find(h.drain(), "sessions/list") != nil {
		t.Error("a second digest in the same sleep")
	}
}

func TestDreamCleansUp(t *testing.T) {
	h, _ := dreamer(t, dreamOut(`{"add":[],"reinforce":[]}`))
	h.s.st.remember("velha", false, "observed", h.now.Add(-61*24*time.Hour))
	h.sleep()
	if len(h.s.st.Memories) != 0 {
		t.Errorf("old memory kept %v", h.s.st.Memories)
	}
}
