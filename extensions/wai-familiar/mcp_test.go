package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"reflect"
	"strings"
	"testing"
)

func mcp(t *testing.T, call func(string, json.RawMessage) (json.RawMessage, error), lines ...string) []map[string]any {
	t.Helper()
	var out bytes.Buffer
	runMCP(strings.NewReader(strings.Join(lines, "\n")+"\n"), &out, call)
	var got []map[string]any
	for _, l := range strings.Split(strings.TrimSpace(out.String()), "\n") {
		if l == "" {
			continue
		}
		var m map[string]any
		if err := json.Unmarshal([]byte(l), &m); err != nil {
			t.Fatalf("line %q: %v", l, err)
		}
		got = append(got, m)
	}
	return got
}

func noCall(string, json.RawMessage) (json.RawMessage, error) { return nil, errors.New("no call") }

func TestMCPHandshake(t *testing.T) {
	got := mcp(t, noCall,
		`{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"c","version":"1"}}}`,
		`{"jsonrpc":"2.0","method":"notifications/initialized"}`,
		`{"jsonrpc":"2.0","id":2,"method":"tools/list"}`,
		`{"jsonrpc":"2.0","id":3,"method":"ping"}`,
		`{"jsonrpc":"2.0","id":4,"method":"resources/list"}`,
	)
	if len(got) != 4 {
		t.Fatalf("%d answers: %v", len(got), got)
	}
	init := got[0]["result"].(map[string]any)
	info := init["serverInfo"].(map[string]any)
	caps := init["capabilities"].(map[string]any)
	if init["protocolVersion"] != "2025-06-18" || info["name"] != "wai-familiar" || info["version"] != petVersion || caps["tools"] == nil {
		t.Errorf("initialize %v", init)
	}
	var names []string
	for _, tool := range got[1]["result"].(map[string]any)["tools"].([]any) {
		tool := tool.(map[string]any)
		if tool["description"] == "" || tool["inputSchema"].(map[string]any)["type"] != "object" {
			t.Errorf("tool %v", tool)
		}
		names = append(names, tool["name"].(string))
	}
	want := []string{"list_sessions", "read_session", "open_session", "prompt_session", "show_session", "cancel_session", "close_session", "my_prs", "recall", "remember", "forget", "list_memories", "list_commitments", "resolve_commitment", "fix_pr", "save_env_vars"}
	if !reflect.DeepEqual(names, want) {
		t.Errorf("tools %v", names)
	}
	if got[2]["id"] != 3.0 || !reflect.DeepEqual(got[2]["result"], map[string]any{}) {
		t.Errorf("ping %v", got[2])
	}
	if got[3]["error"].(map[string]any)["code"] != -32601.0 || got[3]["id"] != 4.0 {
		t.Errorf("unknown %v", got[3])
	}
}

func TestMCPToolCall(t *testing.T) {
	text := func(m map[string]any) (string, bool) {
		r := m["result"].(map[string]any)
		isErr, _ := r["isError"].(bool)
		return r["content"].([]any)[0].(map[string]any)["text"].(string), isErr
	}
	var tool, args string
	got := mcp(t, func(name string, a json.RawMessage) (json.RawMessage, error) {
		tool, args = name, string(a)
		return json.RawMessage(`{"x":1}`), nil
	}, `{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"read_session","arguments":{"agent":"claude","session":"s1"}}}`)
	if s, isErr := text(got[0]); s != `{"x":1}` || isErr || got[0]["id"] != 7.0 {
		t.Errorf("answer %v", got[0])
	}
	if tool != "read_session" || args != `{"agent":"claude","session":"s1"}` {
		t.Errorf("call %s %s", tool, args)
	}

	got = mcp(t, func(string, json.RawMessage) (json.RawMessage, error) {
		return nil, errors.New("No open session")
	}, `{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"show_session","arguments":{}}}`)
	if s, isErr := text(got[0]); s != "No open session" || !isErr {
		t.Errorf("error %v", got[0])
	}

	got = mcp(t, func(string, json.RawMessage) (json.RawMessage, error) {
		return json.RawMessage("null"), nil
	}, `{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"cancel_session"}}`)
	if s, isErr := text(got[0]); s != "ok" || isErr {
		t.Errorf("null %v", got[0])
	}
}
