package main

// `wai-1password mcp`: the `vault` MCP server, over stdio. Each tool call goes to the running
// extension through the relay.

import (
	"bufio"
	"encoding/json"
	"io"
)

func object(props node, required ...string) node {
	s := node{"type": "object", "properties": props}
	if len(required) > 0 {
		s["required"] = required
	}
	return s
}

var str = node{"type": "string"}

var tools = []node{
	{"name": "find_logins", "description": "List the logins in your 1Password vault (id, title, username, urls); with `url`, only the ones for that site. Passwords are not listed: use get_login.",
		"inputSchema": object(node{"url": str})},
	{"name": "get_login", "description": "Read a login from your vault: username, password, urls and, when it has one, the current one-time code. Use it to sign in to dev and staging sites.",
		"inputSchema": object(node{"id": str}, "id")},
	{"name": "save_login", "description": "Create a login in your vault (title required), or change the login `id`: only the fields you give change. Keep only disposable dev and staging credentials here.",
		"inputSchema": object(node{"id": str, "title": str, "url": str, "username": str, "password": str, "totp_secret": str})},
	{"name": "create_vault", "description": "Create a 1Password vault. When the token sees no other vault and none is set in Settings, it becomes yours.",
		"inputSchema": object(node{"name": str}, "name")},
}

// runMCP answers MCP requests from in, one at a time, until in ends.
func runMCP(in io.Reader, out io.Writer, call func(tool string, args json.RawMessage) (json.RawMessage, error)) {
	sc := bufio.NewScanner(in)
	sc.Buffer(make([]byte, 0, 64*1024), 16<<20)
	enc := json.NewEncoder(out)
	enc.SetEscapeHTML(false)
	for sc.Scan() {
		var m message
		if json.Unmarshal(sc.Bytes(), &m) != nil || len(m.ID) == 0 || m.Method == "" {
			continue // notifications, and anything that is not a request
		}
		answer := node{"jsonrpc": "2.0", "id": m.ID}
		switch m.Method {
		case "initialize":
			var p struct {
				ProtocolVersion string `json:"protocolVersion"`
			}
			json.Unmarshal(m.Params, &p)
			if p.ProtocolVersion == "" {
				p.ProtocolVersion = "2025-06-18"
			}
			answer["result"] = node{
				"protocolVersion": p.ProtocolVersion,
				"capabilities":    node{"tools": node{}},
				"serverInfo":      node{"name": "wai-1password", "version": version},
			}
		case "ping":
			answer["result"] = node{}
		case "tools/list":
			answer["result"] = node{"tools": tools}
		case "tools/call":
			var p struct {
				Name      string          `json:"name"`
				Arguments json.RawMessage `json:"arguments"`
			}
			json.Unmarshal(m.Params, &p)
			res, err := call(p.Name, p.Arguments)
			text := string(res)
			if text == "" || text == "null" {
				text = "ok"
			}
			result := node{}
			if err != nil {
				text, result["isError"] = err.Error(), true
			}
			result["content"] = []node{{"type": "text", "text": text}}
			answer["result"] = result
		default:
			answer["error"] = node{"code": -32601, "message": "Method not found"}
		}
		enc.Encode(answer)
	}
}
