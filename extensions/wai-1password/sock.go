package main

// The relay between the `vault` MCP server and the running extension: a unix socket in
// WAI_EXT_DATA (the working directory of both), one JSON line each way per call.

import (
	"encoding/json"
	"errors"
	"io"
	"net"
	"os"
	"sync"
	"time"
)

const sockName = "vault.sock" // relative: macOS caps socket paths at 104 bytes

var retryEvery = 5 * time.Second

// serveRelay answers relay calls with handle. While another live process owns the socket it
// retries every retryEvery, so a restarted extension takes over once the old one is gone.
func serveRelay(handle func(string, json.RawMessage) (any, error)) (stop func()) {
	var (
		mu    sync.Mutex
		ln    net.Listener
		owned os.FileInfo
		done  = make(chan struct{})
	)
	try := func() bool {
		if c, err := net.Dial("unix", sockName); err == nil {
			c.Close()
			return false
		}
		os.Remove(sockName) // stale: left by a killed process, or not a socket
		l, err := net.Listen("unix", sockName)
		if err != nil {
			return false
		}
		l.(*net.UnixListener).SetUnlinkOnClose(false)
		os.Chmod(sockName, 0o600)
		fi, _ := os.Stat(sockName)
		mu.Lock()
		defer mu.Unlock()
		select {
		case <-done:
			l.Close()
			os.Remove(sockName)
		default:
			ln, owned = l, fi
			go accept(l, handle)
		}
		return true
	}
	if !try() {
		go func() {
			t := time.NewTicker(retryEvery)
			defer t.Stop()
			for {
				select {
				case <-done:
					return
				case <-t.C:
					if try() {
						return
					}
				}
			}
		}()
	}
	return func() {
		mu.Lock()
		defer mu.Unlock()
		close(done)
		if ln == nil {
			return
		}
		ln.Close()
		if fi, err := os.Stat(sockName); err == nil && owned != nil && os.SameFile(fi, owned) {
			os.Remove(sockName)
		}
	}
}

func accept(l net.Listener, handle func(string, json.RawMessage) (any, error)) {
	for {
		c, err := l.Accept()
		if err != nil {
			return
		}
		go func() {
			defer c.Close()
			c.SetDeadline(time.Now().Add(2 * time.Minute))
			var req struct {
				Tool string          `json:"tool"`
				Args json.RawMessage `json:"args"`
			}
			reply := node{}
			if json.NewDecoder(io.LimitReader(c, 1<<20)).Decode(&req) != nil {
				reply["error"] = "Bad request"
			} else if res, err := handle(req.Tool, req.Args); err != nil {
				reply["error"] = err.Error()
			} else {
				reply["result"] = res
			}
			json.NewEncoder(c).Encode(reply)
		}()
	}
}

// callRelay runs a tool in the extension process.
func callRelay(tool string, args json.RawMessage) (json.RawMessage, error) {
	c, err := net.Dial("unix", sockName)
	if err != nil {
		return nil, errors.New("wai-1password is not running")
	}
	defer c.Close()
	c.SetDeadline(time.Now().Add(2 * time.Minute))
	var r struct {
		Result json.RawMessage `json:"result"`
		Error  string          `json:"error"`
	}
	if json.NewEncoder(c).Encode(node{"tool": tool, "args": args}) != nil || json.NewDecoder(c).Decode(&r) != nil {
		return nil, errors.New("wai-1password did not answer")
	}
	if r.Error != "" {
		return nil, errors.New(r.Error)
	}
	return r.Result, nil
}
