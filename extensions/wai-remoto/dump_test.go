package main

import (
	"encoding/json"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"testing"
	"time"
)

// WAI_DUMP_DIR=<dir> go test -run TestDumpTrees writes the panel's trees as JSON, for the host's
// WAI_SHOT_TREE capture.
func TestDumpTrees(t *testing.T) {
	out := os.Getenv("WAI_DUMP_DIR")
	if out == "" {
		t.Skip("WAI_DUMP_DIR is not set")
	}
	now := time.Date(2026, 12, 3, 14, 20, 0, 0, time.Local)
	s := newServer(io.Discard, func() time.Time { return now })
	st, err := openStore(t.TempDir(), s.now)
	if err != nil {
		t.Fatal(err)
	}
	s.store, s.pairing, s.guard = st, &pairing{store: st}, &guard{store: st, notify: func(string) {}}
	s.store.st.TunnelURL = "https://my-mac.tail0123ab.ts.net"
	dump := func(name string) {
		b, _ := json.Marshal(s.tree())
		os.WriteFile(filepath.Join(out, "remoto-"+name+".json"), b, 0o644)
	}
	dump("off")

	s.srv, s.addr = &http.Server{}, "127.0.0.1:7717"
	_, a, _ := st.add("Guilherme's iPhone")
	st.add("Guilherme's iPad")
	st.st.Devices[1].LastUsed = now.AddDate(0, 0, -6)
	s.hub.streams[&stream{device: a.ID}] = true
	s.guard.notified = now
	dump("on")

	s.pairing.issue()
	dump("pair")
}
