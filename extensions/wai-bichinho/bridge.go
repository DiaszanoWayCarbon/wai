package main

// The bridge between `wai-bichinho mcp` (started by the agent for the pet's own session) and the
// running pet, which alone may call wai. The pet listens on 127.0.0.1 and writes the port and a
// random token to a file only the user can read, named by WAI_EXT_INSTANCE so two wai windows do
// not overwrite each other's.

import (
	"bufio"
	crand "crypto/rand"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"os"
	"path/filepath"
	"time"
)

// bridgeWait is how long a tool call may take: sessions/open answers once the agent has started.
const bridgeWait = 2 * time.Minute

type bridgeCall struct {
	Tool  string
	Args  json.RawMessage
	reply chan<- bridgeReply
}

type bridgeReply struct {
	Result json.RawMessage `json:"result,omitempty"`
	Error  string          `json:"error,omitempty"`
}

type bridgeInfo struct {
	Port  int    `json:"port"`
	Token string `json:"token"`
}

type bridgeRequest struct {
	Token string          `json:"token"`
	Tool  string          `json:"tool"`
	Args  json.RawMessage `json:"args,omitempty"`
}

var errNoPet = errors.New("the pet is not running: open wai with the Bichinho enabled")

// ponytail: one file per wai launch per window, never removed; sweep old ones if they pile up.
func bridgeFile(dir, instance string) string {
	if instance == "" {
		return filepath.Join(dir, "mcp.json")
	}
	return filepath.Join(dir, "mcp-"+instance+".json")
}

// listen accepts tool calls for the pet and hands each to calls with a channel for its reply.
func listen(dir, instance string, calls chan<- bridgeCall) (net.Listener, error) {
	key := make([]byte, 32)
	if _, err := crand.Read(key); err != nil {
		return nil, err
	}
	token := hex.EncodeToString(key)
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return nil, err
	}
	info, _ := json.Marshal(bridgeInfo{Port: ln.Addr().(*net.TCPAddr).Port, Token: token})
	if err := writePrivate(bridgeFile(dir, instance), info); err != nil {
		ln.Close()
		return nil, err
	}
	go func() {
		for {
			c, err := ln.Accept()
			if err != nil {
				return
			}
			go serveBridge(c, token, calls)
		}
	}()
	return ln, nil
}

// writePrivate replaces path with data, readable by the user only (CreateTemp makes it 0600).
func writePrivate(path string, data []byte) error {
	f, err := os.CreateTemp(filepath.Dir(path), ".mcp-*.tmp")
	if err != nil {
		return err
	}
	_, err = f.Write(data)
	if cerr := f.Close(); err == nil {
		err = cerr
	}
	if err == nil {
		err = os.Rename(f.Name(), path)
	}
	if err != nil {
		os.Remove(f.Name())
	}
	return err
}

func serveBridge(c net.Conn, token string, calls chan<- bridgeCall) {
	defer c.Close()
	answer := func(r bridgeReply) {
		b, _ := json.Marshal(r)
		c.SetWriteDeadline(time.Now().Add(10 * time.Second))
		c.Write(append(b, '\n'))
	}
	c.SetReadDeadline(time.Now().Add(10 * time.Second))
	line, err := bufio.NewReader(io.LimitReader(c, 1<<20)).ReadBytes('\n')
	var req bridgeRequest
	if err != nil || json.Unmarshal(line, &req) != nil {
		answer(bridgeReply{Error: "bad request"})
		return
	}
	if subtle.ConstantTimeCompare([]byte(req.Token), []byte(token)) != 1 {
		answer(bridgeReply{Error: "bad token"})
		return
	}
	reply := make(chan bridgeReply, 1)
	late := time.After(bridgeWait)
	select {
	case calls <- bridgeCall{Tool: req.Tool, Args: req.Args, reply: reply}:
	case <-late:
		answer(bridgeReply{Error: "the pet did not answer in time"})
		return
	}
	select {
	case r := <-reply:
		answer(r)
	case <-late:
		answer(bridgeReply{Error: "the pet did not answer in time"})
	}
}

// callPet makes one tool call on the running pet. It reads the file each time, so it reaches a
// pet that restarted, and fails at once when there is none.
func callPet(dir, instance, tool string, args json.RawMessage) (json.RawMessage, error) {
	raw, err := os.ReadFile(bridgeFile(dir, instance))
	var info bridgeInfo
	if err != nil || json.Unmarshal(raw, &info) != nil {
		return nil, errNoPet
	}
	c, err := net.DialTimeout("tcp", fmt.Sprintf("127.0.0.1:%d", info.Port), 2*time.Second)
	if err != nil {
		return nil, errNoPet
	}
	defer c.Close()
	c.SetDeadline(time.Now().Add(bridgeWait + 10*time.Second))
	req, _ := json.Marshal(bridgeRequest{Token: info.Token, Tool: tool, Args: args})
	if _, err := c.Write(append(req, '\n')); err != nil {
		return nil, errNoPet
	}
	line, err := bufio.NewReader(c).ReadBytes('\n')
	if err != nil {
		return nil, fmt.Errorf("the pet did not answer: %w", err)
	}
	var r bridgeReply
	if err := json.Unmarshal(line, &r); err != nil {
		return nil, err
	}
	if r.Error != "" {
		return nil, errors.New(r.Error)
	}
	return r.Result, nil
}
