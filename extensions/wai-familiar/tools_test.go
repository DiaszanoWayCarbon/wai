package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"reflect"
	"strings"
	"testing"
	"time"
)

// bridged hands the pet one tool call, as the bridge would, and returns what it wrote to wai.
func (h *harness) bridged(tool, args string) ([]map[string]any, chan bridgeReply) {
	h.t.Helper()
	reply := make(chan bridgeReply, 1)
	var raw json.RawMessage
	if args != "" {
		raw = json.RawMessage(args)
	}
	h.s.bridged(bridgeCall{Tool: tool, Args: raw, reply: reply})
	var got []map[string]any
	for _, l := range strings.Split(strings.TrimSpace(h.out.String()), "\n") {
		if l == "" {
			continue
		}
		var v map[string]any
		if err := json.Unmarshal([]byte(l), &v); err != nil {
			h.t.Fatalf("bad line %q: %v", l, err)
		}
		got = append(got, v)
	}
	h.out.Reset()
	return got, reply
}

func got(t *testing.T, reply chan bridgeReply) bridgeReply {
	t.Helper()
	select {
	case r := <-reply:
		return r
	default:
		t.Fatal("no reply yet")
		return bridgeReply{}
	}
}

func TestBridgedCallsReachTheHost(t *testing.T) {
	h := petted(t)
	msgs, reply := h.bridged("read_session", `{"agent":"claude","session":"s9","limit":5}`)
	read := find(msgs, "sessions/read")
	if !reflect.DeepEqual(paramsOf(read), map[string]any{"agent": "claude", "session": "s9", "limit": 5.0}) {
		t.Fatalf("read %v", msgs)
	}
	h.reply(read, `{"items":[],"total":0}`)
	if r := got(t, reply); string(r.Result) != `{"items":[],"total":0}` || r.Error != "" {
		t.Errorf("reply %+v", r)
	}

	msgs, reply = h.bridged("list_sessions", "")
	list := find(msgs, "sessions/list")
	if list == nil || list["params"] != nil {
		t.Fatalf("list %v", msgs)
	}
	h.fail(list)
	if r := got(t, reply); r.Error != "No open session" {
		t.Errorf("reply %+v", r)
	}

	msgs, _ = h.bridged("open_session", `{"prompt":"fix","send":true}`)
	if open := find(msgs, "sessions/open"); !reflect.DeepEqual(paramsOf(open), map[string]any{"prompt": "fix", "send": true, "background": true}) {
		t.Errorf("open %v", msgs)
	}
	msgs, _ = h.bridged("open_session", "")
	if open := find(msgs, "sessions/open"); !reflect.DeepEqual(open["params"], map[string]any{"background": true}) {
		t.Errorf("open without arguments %v", msgs)
	}
}

func TestBridgedOpenIsNotTheChat(t *testing.T) {
	h := opened(t)
	busy := h.s.chat.busy
	msgs, reply := h.bridged("open_session", `{"prompt":"fix the PR","send":true,"background":true}`)
	h.reply(find(msgs, "sessions/open"), `{"agent":"claude","session":"s2"}`)
	if r := got(t, reply); string(r.Result) != `{"agent":"claude","session":"s2"}` {
		t.Errorf("reply %+v", r)
	}
	if h.s.chat.session != "s1" || h.s.chat.busy != busy {
		t.Errorf("chat %+v", h.s.chat)
	}
}

func TestToolsRefuseItsOwnSession(t *testing.T) {
	h := opened(t)
	for _, tool := range []string{"prompt_session", "cancel_session"} {
		msgs, reply := h.bridged(tool, `{"agent":"claude","session":"s1","text":"x"}`)
		if r := got(t, reply); len(msgs) != 0 || !strings.Contains(r.Error, "your own session") {
			t.Errorf("%s: wrote %v, reply %+v", tool, msgs, r)
		}
	}
	if msgs, _ := h.bridged("show_session", `{"agent":"claude","session":"s1"}`); find(msgs, "sessions/show") == nil {
		t.Errorf("show its own %v", msgs)
	}
	if msgs, _ := h.bridged("cancel_session", `{"agent":"claude","session":"s2"}`); find(msgs, "sessions/cancel") == nil {
		t.Errorf("cancel another %v", msgs)
	}
}

func TestMissingTargetAndUnknownTool(t *testing.T) {
	h := petted(t)
	for tool, want := range map[string]string{"prompt_session": "agent and session are required", "nope": "unknown tool nope"} {
		msgs, reply := h.bridged(tool, `{"text":"x"}`)
		if r := got(t, reply); len(msgs) != 0 || r.Error != want {
			t.Errorf("%s: wrote %v, reply %+v", tool, msgs, r)
		}
	}
}

func TestMyPRs(t *testing.T) {
	h := petted(t)
	_, reply := h.bridged("my_prs", "")
	if r := got(t, reply); !strings.HasPrefix(r.Error, "not known yet") {
		t.Errorf("before %+v", r)
	}
	h.send(`{"jsonrpc":"2.0","method":"event/ext","params":{"source":"wai-waycarbon","name":"prs.mine","data":{"prs":[{"url":"https://github.com/o/r/pull/2","reason":"review"},{"url":"https://github.com/o/r/pull/1","reason":"ci failed"}]}}}`)
	msgs, reply := h.bridged("my_prs", "")
	want := `[{"url":"https://github.com/o/r/pull/1","reason":"ci failed"},{"url":"https://github.com/o/r/pull/2","reason":"review"}]`
	if r := got(t, reply); len(msgs) != 0 || string(r.Result) != want {
		t.Errorf("after %s %+v", r.Result, r)
	}
}

func TestBriefNamesTheTools(t *testing.T) {
	h := petted(t)
	b := h.s.brief()
	if !strings.Contains(b, "open_session") || !strings.Contains(b, "new session") || !strings.HasSuffix(b, "The user's message:") {
		t.Errorf("brief %q", b)
	}
}

func TestVersionMatchesTheManifest(t *testing.T) {
	raw, err := os.ReadFile("wai-extension.toml")
	if err != nil || !strings.Contains(string(raw), `version = "`+petVersion+`"`) {
		t.Errorf("manifest has no version %s", petVersion)
	}
}

// The whole path in one process: serve's loop starts the bridge at initialize, a tool call from
// `wai-familiar mcp` (callPet) becomes a host request, and wai's answer goes back to the tool.
func TestToolCallThroughTheRunningPet(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("WAI_EXT_INSTANCE", "w1")
	inR, inW := io.Pipe()
	outR, outW := io.Pipe()
	t.Cleanup(func() { inW.Close(); outR.Close() })
	s := newServer(outW, time.Now, seeded())
	s.bridge = make(chan bridgeCall)
	go serve(s, inR, nil)
	msgs := make(chan map[string]any, 1000)
	go func() {
		sc := bufio.NewScanner(outR)
		sc.Buffer(nil, 1<<20)
		for sc.Scan() {
			var m map[string]any
			json.Unmarshal(sc.Bytes(), &m)
			msgs <- m
		}
	}()
	next := func(method string) map[string]any {
		t.Helper()
		for deadline := time.After(5 * time.Second); ; {
			select {
			case m := <-msgs:
				if m["method"] == method {
					return m
				}
			case <-deadline:
				t.Fatalf("no %s", method)
			}
		}
	}
	fmt.Fprintf(inW, `{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"data_dir":%q}}`+"\n", dir)
	next("sessions/list") // the pet's own, after the bridge is up

	type result struct {
		raw json.RawMessage
		err error
	}
	done := make(chan result, 1)
	go func() {
		raw, err := callPet(dir, "w1", "list_sessions", nil)
		done <- result{raw, err}
	}()
	list := next("sessions/list")
	fmt.Fprintf(inW, `{"jsonrpc":"2.0","id":%v,"result":[{"agent":"claude","session":"s9","title":null,"state":"idle"}]}`+"\n", list["id"])
	select {
	case r := <-done:
		if r.err != nil || string(r.raw) != `[{"agent":"claude","session":"s9","title":null,"state":"idle"}]` {
			t.Fatalf("got %s err %v", r.raw, r.err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("the tool call never returned")
	}
}

func TestToolOpensInTheBackground(t *testing.T) {
	h := opened(t)
	for _, args := range []string{`{"prompt":"x","send":true}`, `{"prompt":"x","background":false}`} {
		msgs, _ := h.bridged("open_session", args)
		if p := paramsOf(find(msgs, "sessions/open")); p["background"] != true || p["prompt"] != "x" {
			t.Errorf("%s: %v", args, p)
		}
	}
}
