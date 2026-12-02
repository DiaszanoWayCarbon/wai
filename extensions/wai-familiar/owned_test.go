package main

import (
	"fmt"
	"os"
	"reflect"
	"strings"
	"testing"
	"time"
)

// task is a hatched pet that opened task session t1 through open_session.
func task(t *testing.T) *harness {
	h := petted(t)
	msgs, reply := h.bridged("open_session", `{"prompt":"Revise o PR 12\nmais detalhes","send":true}`)
	h.reply(find(msgs, "sessions/open"), `{"agent":"claude","session":"t1"}`)
	if r := got(t, reply); r.Error != "" {
		t.Fatalf("open %+v", r)
	}
	h.drain()
	return h
}

func (h *harness) event(method, params string) []map[string]any {
	h.t.Helper()
	return h.send(`{"jsonrpc":"2.0","method":"` + method + `","params":` + params + `}`)
}

func closeOf(msgs []map[string]any, session string) map[string]any {
	for _, m := range msgs {
		if p := paramsOf(m); m["method"] == "sessions/close" && p["session"] == session {
			return m
		}
	}
	return nil
}

func TestOwnsBridgedSessions(t *testing.T) {
	h := petted(t)
	dir := h.s.path
	msgs, reply := h.bridged("open_session", `{"prompt":"Revise o PR 12\nmais detalhes"}`)
	h.reply(find(msgs, "sessions/open"), `{"agent":"claude","session":"t1"}`)
	if r := got(t, reply); r.Error != "" || string(r.Result) != `{"agent":"claude","session":"t1"}` {
		t.Errorf("reply %+v", r)
	}
	o := h.s.st.Owned
	if len(o) != 1 || o[0].Agent != "claude" || o[0].Session != "t1" || o[0].Kind != "task" || o[0].Title != "Revise o PR 12" || o[0].Opened != h.now {
		t.Fatalf("owned %+v", o)
	}
	if b, _ := os.ReadFile(dir); !strings.Contains(string(b), `"owned"`) {
		t.Errorf("pet.json lacks owned: %s", b)
	}
	if len(h.s.st.Chats) != 0 {
		t.Errorf("chats %v", h.s.st.Chats)
	}
}

func TestOwnsFixSessions(t *testing.T) {
	h := fixable(t)
	h.s.startFix(pr812)
	h.fixOpened(h.drain(), "f1")
	o := h.s.st.ownedOf("claude", "f1")
	if o == nil || o.Kind != "fix" || o.Title != "inventories#812" || o.Done {
		t.Fatalf("owned %+v", h.s.st.Owned)
	}

	h.s.endFix(h.s.st.fixing(), "fixed", "ok", false)
	h.s.startFix(pr430)
	open := find(h.drain(), "sessions/open")
	h.action("fix-cancel-" + pr430)
	h.reply(open, `{"agent":"claude","session":"f2"}`)
	if o := h.s.st.ownedOf("claude", "f2"); o == nil || !o.Done || o.Title != "wai#430" {
		t.Errorf("late session %+v", h.s.st.Owned)
	}
}

func TestOwnedNeedsBubbleShowsTheSession(t *testing.T) {
	h := task(t)
	h.event("event/permission_requested", `{"agent":"claude","session":"t1","request":"r1","title":"Rodar testes?"}`)
	l := spoken(h, "task_needs")
	if len(l) != 1 || l[0].Text != "preciso de você: Rodar testes?" || l[0].Key != "claude\x00t1" || !l[0].Show {
		t.Fatalf("bubble %+v", l)
	}
	if o := h.s.st.ownedOf("claude", "t1"); o.Waiting != "r1" || o.idle() {
		t.Errorf("owned %+v", o)
	}
	show := find(h.click(h.s.talk.cur.ID), "sessions/show")
	if !reflect.DeepEqual(paramsOf(show), map[string]any{"agent": "claude", "session": "t1"}) {
		t.Fatalf("show %v", show)
	}
	h.reply(show, `null`)
	if !h.s.st.ownedOf("claude", "t1").Shown {
		t.Error("not shown")
	}
}

func TestOwnedResolvedDropsTheBubble(t *testing.T) {
	h := task(t)
	h.event("event/question_requested", `{"agent":"claude","session":"t1","request":"r1","message":"Qual?"}`)
	h.event("event/question_resolved", `{"agent":"claude","session":"t1","request":"r2"}`)
	if len(spoken(h, "task_needs")) != 1 {
		t.Error("another request dropped it")
	}
	h.event("event/question_resolved", `{"agent":"claude","session":"t1","request":"r1"}`)
	if len(spoken(h, "task_needs")) != 0 || h.s.st.ownedOf("claude", "t1").Waiting != "" {
		t.Errorf("bubble %v owned %+v", spoken(h, "task_needs"), h.s.st.Owned)
	}
}

func TestTaskReportThenClose(t *testing.T) {
	h := task(t)
	read := find(h.ended("t1", "end_turn"), "sessions/read")
	if p := paramsOf(read); p["session"] != "t1" || p["limit"] != 20.0 {
		t.Fatalf("read %v", read)
	}
	msgs := h.reply(read, `{"items":[{"kind":"user","text":"x"},{"kind":"agent","text":"Feito: 3 comentários\nresto"}],"total":2}`)
	l := spoken(h, "task_done")
	if len(l) != 1 || l[0].Text != `Terminei "Revise o PR 12": Feito: 3 comentários` || l[0].More != "resto" || !l[0].Sticky || l[0].Prio != 3 {
		t.Fatalf("bubble %+v", l)
	}
	cl := closeOf(msgs, "t1")
	if cl == nil || paramsOf(cl)["agent"] != "claude" {
		t.Fatalf("no close in %v", msgs)
	}
	h.reply(cl, `null`)
	if len(h.s.st.Owned) != 0 {
		t.Errorf("owned %+v", h.s.st.Owned)
	}
}

func TestTaskReportWithoutText(t *testing.T) {
	h := task(t)
	read := find(h.ended("t1", "end_turn"), "sessions/read")
	h.reply(read, `{"items":[],"total":0}`)
	if l := spoken(h, "task_done"); len(l) != 1 || l[0].Text != `Terminei "Revise o PR 12".` {
		t.Errorf("bubble %+v", l)
	}
}

func TestShownSessionIsNeverClosed(t *testing.T) {
	h := task(t)
	h.s.st.Owned[0].Shown = true
	msgs := h.ended("t1", "end_turn")
	read := find(msgs, "sessions/read")
	msgs = append(msgs, h.reply(read, `{"items":[{"kind":"agent","text":"ok"}],"total":1}`)...)
	if closeOf(msgs, "t1") != nil {
		t.Errorf("closed a shown session: %v", msgs)
	}
	if !h.s.st.Owned[0].Done {
		t.Error("report not recorded")
	}
}

func TestFixReportClosesItsSession(t *testing.T) {
	h := fixable(t)
	h.s.startFix(pr812)
	h.fixOpened(h.drain(), "f1")
	h.event("event/session_state", `{"agent":"claude","session":"f1","state":"idle"}`)
	h.s.endFix(h.s.st.fixing(), "fixed", "ok", true)
	if cl := closeOf(h.drain(), "f1"); cl == nil {
		t.Error("no close")
	}
	if len(spoken(h, "fix_done")) != 1 || len(spoken(h, "task_done")) != 0 {
		t.Errorf("bubbles %v", h.s.talk)
	}
}

func TestCapClosesTheOldestIdle(t *testing.T) {
	h := petted(t)
	for i := 0; i < 6; i++ {
		o := h.s.st.own("claude", fmt.Sprint("t", i), "task", "x", h.now.Add(time.Duration(i)*time.Minute))
		o.State = "idle"
		if i == 0 {
			o.Waiting = "r1"
		}
	}
	h.drain()
	h.s.ownedOpened(9, "claude", "new", "task", "n")
	var closes []string
	for _, m := range h.drain() {
		if m["method"] == "sessions/close" {
			closes = append(closes, paramsOf(m)["session"].(string))
		}
	}
	if !reflect.DeepEqual(closes, []string{"t1"}) {
		t.Errorf("closed %v", closes)
	}
	h.s.tidyOwned()
	if find(h.drain(), "sessions/close") != nil {
		t.Error("closed again while the close is pending")
	}
}

func TestCloseSessionTool(t *testing.T) {
	h := task(t)
	msgs, reply := h.bridged("close_session", `{"agent":"claude","session":"t1"}`)
	cl := find(msgs, "sessions/close")
	if cl == nil {
		t.Fatalf("msgs %v", msgs)
	}
	h.reply(cl, `null`)
	if r := got(t, reply); r.Error != "" || len(h.s.st.Owned) != 0 {
		t.Errorf("reply %+v owned %v", r, h.s.st.Owned)
	}
	msgs, reply = h.bridged("close_session", `{"agent":"claude","session":"zz"}`)
	if len(msgs) != 0 || got(t, reply).Error != "you can close only the sessions you opened" {
		t.Errorf("foreign close %v", msgs)
	}
}

func TestCloseErrorsKeepOrDropTheOwned(t *testing.T) {
	h := task(t)
	msgs, reply := h.bridged("close_session", `{"agent":"claude","session":"t1"}`)
	h.send(fmt.Sprintf(`{"jsonrpc":"2.0","id":%v,"error":{"code":-32000,"message":"Session claude t1 is busy"}}`, find(msgs, "sessions/close")["id"]))
	if r := got(t, reply); r.Error != "Session claude t1 is busy" || len(h.s.st.Owned) != 1 {
		t.Errorf("busy: %+v %v", r, h.s.st.Owned)
	}
	msgs, _ = h.bridged("close_session", `{"agent":"claude","session":"t1"}`)
	h.send(fmt.Sprintf(`{"jsonrpc":"2.0","id":%v,"error":{"code":-32000,"message":"No session claude t1"}}`, find(msgs, "sessions/close")["id"]))
	if len(h.s.st.Owned) != 0 {
		t.Errorf("owned %v", h.s.st.Owned)
	}
}

func TestListPrunesGoneOwned(t *testing.T) {
	h := petted(t)
	h.s.st.Owned = []Owned{{Agent: "claude", Session: "t1", Kind: "task", State: "idle"}}
	h.s.reqID = 10
	h.s.st.Owned = append(h.s.st.Owned, Owned{Agent: "claude", Session: "t2", Kind: "task", State: "working", since: 12})
	h.s.answered(pendingCall{id: 11, method: "sessions/list"}, message{Result: []byte(`[{"agent":"claude","session":"zz","state":"idle"}]`)})
	if len(h.s.st.Owned) != 1 || h.s.st.Owned[0].Session != "t2" {
		t.Errorf("owned %+v", h.s.st.Owned)
	}
}

func TestListRefreshesOwnedState(t *testing.T) {
	h := petted(t)
	h.s.st.Owned = []Owned{{Agent: "claude", Session: "t1", Kind: "task", State: "working", Done: true}}
	h.s.answered(pendingCall{id: 5, method: "sessions/list"}, message{Result: []byte(`[{"agent":"claude","session":"t1","state":"idle","hidden":true}]`)})
	if o := h.s.st.Owned[0]; !o.idle() {
		t.Errorf("owned %+v", o)
	}
	if find(h.drain(), "sessions/close") == nil {
		t.Error("the done idle session is not closed")
	}
}

func TestCloseRefusedAsNotHiddenMarksShown(t *testing.T) {
	for _, msg := range []string{"Session claude t1 is not hidden", "Session claude t1 was not opened by wai-familiar"} {
		h := task(t)
		h.s.st.Owned[0].Done, h.s.st.Owned[0].State = true, "idle"
		msgs, _ := h.bridged("close_session", `{"agent":"claude","session":"t1"}`)
		h.send(fmt.Sprintf(`{"jsonrpc":"2.0","id":%v,"error":{"code":-32000,"message":%q}}`, find(msgs, "sessions/close")["id"], msg))
		if o := h.s.st.Owned[0]; !o.Shown {
			t.Fatalf("%s: owned %+v", msg, o)
		}
		h.s.tidyOwned()
		if find(h.drain(), "sessions/close") != nil {
			t.Errorf("%s: retried", msg)
		}
	}
}

func TestListHiddenFalseMarksShown(t *testing.T) {
	h := petted(t)
	h.s.st.Owned = []Owned{{Agent: "claude", Session: "t1", Kind: "task", State: "idle", Done: true}}
	h.s.answered(pendingCall{id: 5, method: "sessions/list"}, message{Result: []byte(`[{"agent":"claude","session":"t1","state":"idle","hidden":false}]`)})
	if !h.s.st.Owned[0].Shown || find(h.drain(), "sessions/close") != nil {
		t.Errorf("owned %+v", h.s.st.Owned)
	}
}

func TestListFlipsRestoredWorkingToIdleAndTipsTheCap(t *testing.T) {
	h := petted(t)
	var rows []string
	for i := 0; i < 6; i++ {
		state := "idle"
		if i == 3 {
			state = "working" // restored from pet.json, its turn ended while wai was down
		}
		h.s.st.Owned = append(h.s.st.Owned, Owned{Agent: "claude", Session: fmt.Sprint("t", i), Kind: "task", State: state, Opened: h.now.Add(time.Duration(i) * time.Minute)})
		rows = append(rows, fmt.Sprintf(`{"agent":"claude","session":"t%d","state":"idle","hidden":true}`, i))
	}
	h.s.st.Owned[0].State = "working"
	h.s.answered(pendingCall{id: 5, method: "sessions/list"}, message{Result: []byte("[" + strings.Join(rows, ",") + "]")})
	var closes []string
	for _, m := range h.drain() {
		if m["method"] == "sessions/close" {
			closes = append(closes, paramsOf(m)["session"].(string))
		}
	}
	if !reflect.DeepEqual(closes, []string{"t0"}) {
		t.Errorf("closed %v", closes)
	}
}

func TestOwnedTaskNeedsRaisesOnlyItsOwnBubble(t *testing.T) {
	h := task(t)
	h.event("event/session_state", `{"agent":"claude","session":"t1","state":"needs_you"}`)
	if l := spoken(h, "needs_you"); len(l) != 0 {
		t.Errorf("generic bubble %+v", l)
	}
}
