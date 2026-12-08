package main

import (
	"encoding/json"
	"os"
	"runtime"
	"testing"
	"time"
)

func answering(s string) func(string, json.RawMessage) (any, error) {
	return func(string, json.RawMessage) (any, error) { return s, nil }
}

func who(t *testing.T) string {
	t.Helper()
	res, err := callRelay("find_logins", nil)
	if err != nil {
		return err.Error()
	}
	var s string
	json.Unmarshal(res, &s)
	return s
}

func TestRelayRoundtrip(t *testing.T) {
	t.Chdir(t.TempDir())
	if _, err := callRelay("find_logins", nil); err == nil || err.Error() != "wai-1password is not running" {
		t.Fatalf("no server: %v", err)
	}
	e := newExt(nil, nil)
	e.box = toolbox{v: staging()}
	stop := serveRelay(e.call)
	res, err := callRelay("find_logins", json.RawMessage(`{"url":"other.com"}`))
	if err != nil {
		t.Fatal(err)
	}
	var got []Login
	json.Unmarshal(res, &got)
	if len(got) != 1 || got[0].ID != "c" || got[0].Password != "" {
		t.Errorf("relayed %s", res)
	}
	if _, err := callRelay("find_logins", json.RawMessage(`{}`)); err != nil {
		t.Error(err)
	}
	stop()
	if _, err := os.Stat(sockName); !os.IsNotExist(err) {
		t.Errorf("socket left behind: %v", err)
	}
	if got := who(t); got != "wai-1password is not running" {
		t.Errorf("after stop: %q", got)
	}
}

func TestStaleSocketIsReplaced(t *testing.T) {
	t.Chdir(t.TempDir())
	os.WriteFile(sockName, nil, 0o600)
	stop := serveRelay(answering("A"))
	defer stop()
	if got := who(t); got != "A" {
		t.Errorf("got %q", got)
	}
}

func TestSecondServerTakesOverWhenFirstCloses(t *testing.T) {
	t.Chdir(t.TempDir())
	stopA := serveRelay(answering("A"))
	stopB := serveRelay(answering("B"))
	defer stopB()
	if got := who(t); got != "A" {
		t.Fatalf("got %q", got)
	}
	stopA()
	deadline := time.Now().Add(6 * time.Second)
	for who(t) != "B" {
		if time.Now().After(deadline) {
			t.Fatalf("B never took over: %q", who(t))
		}
		time.Sleep(100 * time.Millisecond)
	}
}

func TestSocketMode0600(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("unix modes")
	}
	t.Chdir(t.TempDir())
	stop := serveRelay(answering("A"))
	defer stop()
	fi, err := os.Stat(sockName)
	if err != nil || fi.Mode().Perm() != 0o600 {
		t.Errorf("mode %v %v", fi.Mode(), err)
	}
}
