package main

// wai-1password gives the agent its own 1Password vault. As the extension's process it keeps a
// client for the service account token from Settings > 1Password and answers the `vault` MCP
// server's calls over the relay; `wai-1password mcp` is that MCP server. The token arrives only
// on stdin and is never written anywhere.

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"sync"
	"time"
)

const version = "0.2.1"

var errNoToken = errors.New("No token yet: paste a service account token in Settings > 1Password")

type message struct {
	ID     json.RawMessage `json:"id,omitempty"`
	Method string          `json:"method,omitempty"`
	Params json.RawMessage `json:"params,omitempty"`
	Result json.RawMessage `json:"result,omitempty"`
	Error  json.RawMessage `json:"error,omitempty"`
}

type node = map[string]any

type ext struct {
	out  io.Writer
	open func(ctx context.Context, token string) (Vaults, error)

	mu    sync.Mutex
	box   toolbox
	down  error // what a tool answers while there is no client
	reqID int
}

func newExt(out io.Writer, open func(context.Context, string) (Vaults, error)) *ext {
	return &ext{out: out, open: open, down: errNoToken}
}

// serve reads wai's messages until stdin ends.
func (e *ext) serve(in io.Reader) {
	sc := bufio.NewScanner(in)
	sc.Buffer(make([]byte, 0, 64*1024), 16<<20)
	for sc.Scan() {
		var m message
		if json.Unmarshal(sc.Bytes(), &m) != nil {
			continue
		}
		var p struct {
			Settings map[string]string `json:"settings"`
		}
		switch m.Method {
		case "initialize":
			e.write(node{"jsonrpc": "2.0", "id": m.ID, "result": node{}})
			json.Unmarshal(m.Params, &p)
			e.apply(p.Settings)
		case "event/settings_changed":
			json.Unmarshal(m.Params, &p)
			e.apply(p.Settings)
		}
	}
}

// apply rebuilds the client from the settings and gives Settings the vaults it reaches.
func (e *ext) apply(s map[string]string) {
	ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
	defer cancel()
	token := s["token"]
	box, down := toolbox{vault: s["vault"]}, errNoToken
	var vaults []VaultInfo
	var err error
	if token != "" {
		if box.v, err = e.open(ctx, token); err == nil {
			vaults, err = box.v.List(ctx)
		} else {
			box.v, down = nil, fail(err)
		}
	}
	e.mu.Lock()
	e.box, e.down = box, down
	e.mu.Unlock()
	e.offer(vaults, note(err, token != ""))
}

// offer gives Settings the vaults for Agent vault, with the note under it.
func (e *ext) offer(vaults []VaultInfo, note string) {
	opts := []node{}
	for _, v := range vaults {
		opts = append(opts, node{"value": v.ID, "label": v.Title})
	}
	e.mu.Lock()
	e.reqID++
	id := e.reqID
	e.mu.Unlock()
	e.write(node{"jsonrpc": "2.0", "id": id, "method": "settings/options",
		"params": node{"key": "vault", "options": opts, "note": note}})
}

// call runs a tool for the relay.
func (e *ext) call(tool string, args json.RawMessage) (any, error) {
	e.mu.Lock()
	box, down := e.box, e.down
	e.mu.Unlock()
	if box.v == nil {
		return nil, down
	}
	ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
	defer cancel()
	out, err := box.call(ctx, tool, args)
	if tool == "create_vault" && err == nil {
		// The new vault shows up under Agent vault now, not on wai's next start.
		if vaults, err := box.v.List(ctx); err == nil {
			e.offer(vaults, "Connected")
		}
	}
	return out, err
}

func (e *ext) write(v any) {
	b, _ := json.Marshal(v)
	e.out.Write(append(b, '\n'))
}

func main() {
	if dir := os.Getenv("WAI_EXT_DATA"); dir != "" {
		if err := os.Chdir(dir); err != nil {
			fmt.Fprintln(os.Stderr, "wai-1password: no data folder")
			os.Exit(1)
		}
	}
	if len(os.Args) > 1 && os.Args[1] == "mcp" {
		runMCP(os.Stdin, os.Stdout, callRelay)
		return
	}
	e := newExt(os.Stdout, openSDK)
	stop := serveRelay(e.call)
	defer stop()
	e.serve(os.Stdin)
}
