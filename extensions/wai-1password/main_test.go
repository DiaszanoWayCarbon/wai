package main

import (
	"bytes"
	"context"
	"encoding/json"
	"reflect"
	"strings"
	"testing"
)

// lines feeds wai's messages to the extension and returns what it wrote, one value per line.
func lines(t *testing.T, e *ext, in ...string) []map[string]any {
	t.Helper()
	var out bytes.Buffer
	e.out = &out
	e.serve(strings.NewReader(strings.Join(in, "\n") + "\n"))
	var got []map[string]any
	for _, l := range strings.Split(strings.TrimSpace(out.String()), "\n") {
		var m map[string]any
		if err := json.Unmarshal([]byte(l), &m); err != nil {
			t.Fatalf("line %q: %v", l, err)
		}
		got = append(got, m)
	}
	return got
}

func options(t *testing.T, m map[string]any) (opts []any, note string) {
	t.Helper()
	p, _ := m["params"].(map[string]any)
	if m["method"] != "settings/options" || m["id"] == nil || p["key"] != "vault" {
		t.Fatalf("not settings/options for vault: %v", m)
	}
	return p["options"].([]any), p["note"].(string)
}

func TestInitializeAndOptions(t *testing.T) {
	e := newExt(nil, func(context.Context, string) (Vaults, error) {
		t.Fatal("no token, no client")
		return nil, nil
	})
	got := lines(t, e, `{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocol":1,"api":"1.20","settings":{}}}`)
	if len(got) != 2 || got[0]["id"] != float64(0) || got[0]["result"] == nil {
		t.Fatalf("got %v", got)
	}
	opts, note := options(t, got[1])
	if len(opts) != 0 || note != "No token yet" {
		t.Errorf("options %v note %q", opts, note)
	}
	if _, err := e.call("find_logins", nil); err == nil || !strings.Contains(err.Error(), "Settings > 1Password") {
		t.Errorf("tool without token: %v", err)
	}
}

func TestSettingsChangedListsVaultsWithoutEchoingToken(t *testing.T) {
	var gotToken string
	e := newExt(nil, func(_ context.Context, token string) (Vaults, error) {
		gotToken = token
		return staging(), nil
	})
	got := lines(t, e,
		`{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"settings":{}}}`,
		`{"jsonrpc":"2.0","method":"event/settings_changed","params":{"settings":{"token":"ops_x","vault":"v1"}}}`,
		`{"jsonrpc":"2.0","id":1,"result":null}`,
	)
	if len(got) != 3 || gotToken != "ops_x" {
		t.Fatalf("got %v, token %q", got, gotToken)
	}
	opts, note := options(t, got[2])
	if !reflect.DeepEqual(opts, []any{map[string]any{"value": "v1", "label": "Agent"}}) || note != "Connected" {
		t.Errorf("options %v note %q", opts, note)
	}
	if got[1]["id"] == got[2]["id"] {
		t.Error("request ids repeat")
	}
	raw, _ := json.Marshal(got)
	if strings.Contains(string(raw), "ops_x") {
		t.Error("the token reached stdout")
	}
	if e.box.vault != "v1" {
		t.Errorf("vault %q", e.box.vault)
	}
}

func TestBadTokenIsANote(t *testing.T) {
	e := newExt(nil, func(context.Context, string) (Vaults, error) { return nil, errAuth })
	got := lines(t, e, `{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"settings":{"token":"bad"}}}`)
	if _, note := options(t, got[1]); note != "Invalid token" {
		t.Errorf("note %q", note)
	}
	if _, err := e.call("find_logins", nil); err == nil || !strings.HasPrefix(err.Error(), "Invalid token") {
		t.Errorf("tool: %v", err)
	}
}

func TestMCPListsVaultTools(t *testing.T) {
	var out bytes.Buffer
	runMCP(strings.NewReader(`{"jsonrpc":"2.0","id":1,"method":"tools/list"}`+"\n"), &out, nil)
	var m struct {
		Result struct {
			Tools []struct{ Name string } `json:"tools"`
		} `json:"result"`
	}
	json.Unmarshal(out.Bytes(), &m)
	var names []string
	for _, tool := range m.Result.Tools {
		names = append(names, tool.Name)
	}
	if !reflect.DeepEqual(names, []string{"find_logins", "get_login", "save_login", "create_vault"}) {
		t.Errorf("tools %v", names)
	}
}

// A vault the agent creates shows up under Agent vault at once, not on wai's next start.
func TestCreateVaultRefreshesOptions(t *testing.T) {
	e := newExt(nil, func(context.Context, string) (Vaults, error) { return &fakeVault{}, nil })
	lines(t, e, `{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"settings":{"token":"t"}}}`)
	var out bytes.Buffer
	e.out = &out
	if _, err := e.call("create_vault", json.RawMessage(`{"name":"wai agent"}`)); err != nil {
		t.Fatal(err)
	}
	var m map[string]any
	if err := json.Unmarshal(out.Bytes(), &m); err != nil {
		t.Fatalf("wrote %q: %v", out.String(), err)
	}
	opts, note := options(t, m)
	if !reflect.DeepEqual(opts, []any{map[string]any{"value": "v1", "label": "wai agent"}}) || note != "Connected" {
		t.Errorf("options %v note %q", opts, note)
	}
}
