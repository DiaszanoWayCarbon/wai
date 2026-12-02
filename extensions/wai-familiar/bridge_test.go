package main

import (
	"encoding/json"
	"os"
	"runtime"
	"strings"
	"testing"
	"time"
)

// answer replies to every call on calls with what reply returns, until the test ends.
func answer(t *testing.T, calls chan bridgeCall, reply func(bridgeCall) bridgeReply) {
	done := make(chan struct{})
	t.Cleanup(func() { close(done) })
	go func() {
		for {
			select {
			case c := <-calls:
				c.reply <- reply(c)
			case <-done:
				return
			}
		}
	}()
}

func mustListen(t *testing.T, dir, instance string, calls chan bridgeCall) func() {
	t.Helper()
	ln, err := listen(dir, instance, calls)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { ln.Close() })
	return func() { ln.Close() }
}

func TestBridgeRoundTrip(t *testing.T) {
	dir := t.TempDir()
	calls := make(chan bridgeCall)
	mustListen(t, dir, "i1", calls)
	answer(t, calls, func(c bridgeCall) bridgeReply {
		if c.Tool != "list_sessions" {
			return bridgeReply{Error: "tool " + c.Tool}
		}
		return bridgeReply{Result: json.RawMessage("[]")}
	})
	got, err := callPet(dir, "i1", "list_sessions", nil)
	if err != nil || string(got) != "[]" {
		t.Fatalf("got %s err %v", got, err)
	}
	if runtime.GOOS != "windows" {
		fi, err := os.Stat(bridgeFile(dir, "i1"))
		if err != nil || fi.Mode().Perm() != 0o600 {
			t.Fatalf("mode %v err %v", fi.Mode().Perm(), err)
		}
	}
}

func TestBridgeCarriesArgsAndHostErrors(t *testing.T) {
	dir := t.TempDir()
	calls := make(chan bridgeCall)
	mustListen(t, dir, "i1", calls)
	var seen string
	answer(t, calls, func(c bridgeCall) bridgeReply {
		seen = string(c.Args)
		return bridgeReply{Error: "No open session claude s9"}
	})
	_, err := callPet(dir, "i1", "read_session", json.RawMessage(`{"agent":"claude","session":"s9"}`))
	if err == nil || err.Error() != "No open session claude s9" {
		t.Fatalf("err %v", err)
	}
	if seen != `{"agent":"claude","session":"s9"}` {
		t.Errorf("args %s", seen)
	}
}

func TestBridgeRefusesABadToken(t *testing.T) {
	dir := t.TempDir()
	calls := make(chan bridgeCall, 1)
	mustListen(t, dir, "i1", calls)
	var info bridgeInfo
	raw, _ := os.ReadFile(bridgeFile(dir, "i1"))
	if err := json.Unmarshal(raw, &info); err != nil || len(info.Token) != 64 || info.Port == 0 {
		t.Fatalf("file %s err %v", raw, err)
	}
	info.Token = "bad"
	raw, _ = json.Marshal(info)
	os.WriteFile(bridgeFile(dir, "i1"), raw, 0o600)

	_, err := callPet(dir, "i1", "list_sessions", nil)
	if err == nil || err.Error() != "bad token" {
		t.Fatalf("err %v", err)
	}
	select {
	case c := <-calls:
		t.Fatalf("a bad token reached the pet: %+v", c)
	case <-time.After(200 * time.Millisecond):
	}
}

func TestCallPetWithoutAPet(t *testing.T) {
	dir := t.TempDir()
	check := func(when string) {
		start := time.Now()
		_, err := callPet(dir, "i1", "list_sessions", nil)
		if err == nil || !strings.HasPrefix(err.Error(), "the pet is not running") {
			t.Fatalf("%s: err %v", when, err)
		}
		if time.Since(start) > 3*time.Second {
			t.Fatalf("%s: took %v", when, time.Since(start))
		}
	}
	check("no file")
	stop := mustListen(t, dir, "i1", make(chan bridgeCall))
	stop()
	check("closed")
}

func TestCallPetRereadsTheFile(t *testing.T) {
	dir := t.TempDir()
	stop := mustListen(t, dir, "i1", make(chan bridgeCall))
	stop()
	calls := make(chan bridgeCall)
	mustListen(t, dir, "i1", calls) // the pet restarted
	answer(t, calls, func(bridgeCall) bridgeReply { return bridgeReply{Result: json.RawMessage(`"second"`)} })
	got, err := callPet(dir, "i1", "list_sessions", nil)
	if err != nil || string(got) != `"second"` {
		t.Fatalf("got %s err %v", got, err)
	}
}

func TestBridgeFileIsPerInstance(t *testing.T) {
	dir := t.TempDir()
	ca, cb := make(chan bridgeCall, 1), make(chan bridgeCall)
	mustListen(t, dir, "a", ca)
	mustListen(t, dir, "b", cb)
	answer(t, cb, func(bridgeCall) bridgeReply { return bridgeReply{Result: json.RawMessage(`"b"`)} })
	got, err := callPet(dir, "b", "list_sessions", nil)
	if err != nil || string(got) != `"b"` {
		t.Fatalf("got %s err %v", got, err)
	}
	select {
	case <-ca:
		t.Fatal("window a's pet got window b's call")
	default:
	}
	if !strings.HasSuffix(bridgeFile(dir, ""), string(os.PathSeparator)+"mcp.json") {
		t.Errorf("no instance: %s", bridgeFile(dir, ""))
	}
}
