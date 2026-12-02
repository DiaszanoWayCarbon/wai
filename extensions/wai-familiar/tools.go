package main

import (
	"cmp"
	"encoding/json"
	"sort"
)

// The tools' host methods; my_prs, the memory and the commitment tools are answered by the pet itself.
var hostMethod = map[string]string{
	"list_sessions":  "sessions/list",
	"read_session":   "sessions/read",
	"open_session":   "sessions/open",
	"prompt_session": "sessions/prompt",
	"show_session":   "sessions/show",
	"cancel_session": "sessions/cancel",
	"close_session":  "sessions/close",
}

// bridged makes a tool call of the pet's session on wai. handle routes wai's answer back to
// b.reply by id, before the chat sees it. No tool answers a permission or a question.
func (s *server) bridged(b bridgeCall) {
	refuse := func(why string) { b.reply <- bridgeReply{Error: why} }
	if b.Tool == "save_env_vars" {
		s.saveEnvVars(b.Args, b.reply)
		return
	}
	if b.Tool == "my_prs" {
		if s.prs == nil {
			refuse("not known yet: the wai-waycarbon extension has not sent your PRs")
			return
		}
		type pr struct {
			URL    string `json:"url"`
			Reason string `json:"reason"`
		}
		list := []pr{}
		for u, r := range s.prs {
			list = append(list, pr{u, r})
		}
		sort.Slice(list, func(i, j int) bool { return list[i].URL < list[j].URL })
		raw, _ := json.Marshal(list)
		b.reply <- bridgeReply{Result: raw}
		return
	}
	if r, ok := s.memoryTool(b.Tool, b.Args); ok {
		b.reply <- r
		return
	}
	if r, ok := s.commitTool(b.Tool, b.Args); ok {
		b.reply <- r
		return
	}
	if r, ok := s.fixTool(b.Tool, b.Args); ok {
		b.reply <- r
		return
	}
	method, ok := hostMethod[b.Tool]
	if !ok {
		refuse("unknown tool " + b.Tool)
		return
	}
	args := map[string]any{}
	json.Unmarshal(b.Args, &args)
	if args == nil {
		args = map[string]any{}
	}
	var params any = args
	pc := pendingCall{reply: b.reply}
	switch method {
	case "sessions/list":
		params = nil
	case "sessions/open":
		args["background"] = true // the user sees it only through show_session
		pc.text, _ = args["prompt"].(string)
	default:
		agent, _ := args["agent"].(string)
		session, _ := args["session"].(string)
		if agent == "" || session == "" {
			refuse("agent and session are required")
			return
		}
		// Cancelling its own session would end the turn it answers in; prompting it, queue to itself.
		if (method == "sessions/prompt" || method == "sessions/cancel") && s.chat.own(&agent, &session) {
			refuse("that is your own session: answer here instead")
			return
		}
		if o := s.st.ownedOf(agent, session); o != nil && (method == "sessions/show" || method == "sessions/close") {
			pc.owned = o.key()
		} else if method == "sessions/close" {
			refuse("you can close only the sessions you opened")
			return
		}
	}
	s.request(method, params, pc)
}

// bridgedAnswer is wai's answer to a bridged call, as the tool's reply.
func bridgedAnswer(m message) bridgeReply {
	if m.Error == nil {
		return bridgeReply{Result: m.Result}
	}
	var e struct {
		Message string `json:"message"`
	}
	json.Unmarshal(m.Error, &e)
	return bridgeReply{Error: cmp.Or(e.Message, "wai refused the call")}
}
