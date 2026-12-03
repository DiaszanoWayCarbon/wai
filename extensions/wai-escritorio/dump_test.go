package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"

	"wai-escritorio/office"
)

// WAI_DUMP_DIR=<dir> go test -run TestDumpTrees writes the panels' trees as JSON, for the host's
// WAI_SHOT_TREE capture.
func TestDumpTrees(t *testing.T) {
	out := os.Getenv("WAI_DUMP_DIR")
	if out == "" {
		t.Skip("WAI_DUMP_DIR is not set")
	}
	dump := func(name string, tree node) {
		b, _ := json.Marshal(tree)
		os.WriteFile(filepath.Join(out, "escritorio-"+name+".json"), b, 0o644)
	}
	v := onlineView()
	v.Setup.Server = "wss://office.waycarbon.com"
	v.People["u2"] = office.Person{ID: "u2", Name: "Bruno", Avatar: 1, X: 11, Y: 16, Status: office.StatusFocused}
	v.People["u3"] = office.Person{ID: "u3", Name: "Diego", Avatar: 4, X: 14, Y: 16, Status: office.StatusNeedsYou}
	dump("people", presenceTree(v))
	dump("map", officeTree(v))
	v.Editing, v.Form, v.FormErr = true, prefill(v.Setup), reasonToken
	dump("sheet", presenceTree(v))
	off := onlineView()
	off.Online, off.Reason = false, reasonUnreachable("wss://office.waycarbon.com")
	dump("offline", presenceTree(off))
}
