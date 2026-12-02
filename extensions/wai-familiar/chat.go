package main

import (
	"cmp"
	"encoding/json"
	"fmt"
	"sort"
	"strings"
	"time"
)

const (
	maxWaiting = 5
	maxBubble  = 140
	showGap    = 2 * time.Second
	maxRead    = 500 // sessions/read gives the last maxRead items at most
	maxChats   = 20  // own chat sessions remembered, so a restart still knows them
)

// chat is the pet's own background session, where the user's @ messages are answered.
type chat struct {
	agent, session string
	busy           bool
	queue          []string
	from           int    // the session's item count before the turn in flight
	request        string // the permission or question its session waits on
	showAt         time.Time
	since          int                   // the id of the call that opened the session
	last           struct{ Q, A string } // the last question and its full answer, for the card; not saved
}

type pendingCall struct {
	id           int
	method, text string
	retry        bool
	reply        chan<- bridgeReply // a tool call of the pet's session; its answer goes only here
	dream        bool               // the digest's; text is the session's title
	key          string             // the digest's read: agent\x00session
	fix          string             // the PR whose fix the call is about
	owned        string             // the owned session the call is about: agent\x00session
}

func (c *chat) own(agent, session *string) bool {
	return c.session != "" && key(agent, session) == c.agent+"\x00"+c.session
}

// request writes a call whose answer handle routes by id through pending.
func (s *server) request(method string, params any, p pendingCall) {
	s.reqID++
	p.id, p.method = s.reqID, method
	s.pending[s.reqID] = p
	m := node{"jsonrpc": "2.0", "id": s.reqID, "method": method}
	if params != nil {
		m["params"] = params
	}
	s.write(m)
}

// mentionName is the pet's name as one word of at most 32 characters; "" for an egg.
func mentionName(p *Pet) string {
	if p == nil {
		return ""
	}
	r := []rune(strings.Join(strings.Fields(p.Name), ""))
	return string(r[:min(len(r), 32)])
}

func (s *server) syncMention() {
	name := mentionName(s.st.Pet)
	if s.mention != nil && *s.mention == name {
		return
	}
	s.mention = &name
	names := []node{}
	if name != "" {
		names = append(names, node{"id": "pet", "name": name})
	}
	s.call("mentions/set", node{"names": names})
}

// firstLine is the answer's first line, cut to the bubble's size; rest is what the bubble does not hold.
func firstLine(answer string) (text, rest string) {
	text, rest, _ = strings.Cut(strings.TrimSpace(answer), "\n")
	text = strings.TrimSpace(text)
	if r := []rune(text); len(r) > maxBubble {
		text, rest = string(r[:maxBubble-1])+"…", string(r[maxBubble-1:])+"\n"+rest
	}
	return text, strings.TrimSpace(rest)
}

func (s *server) brief() string {
	p := s.st.Pet
	prs := "unknown"
	if s.prs != nil {
		var urls []string
		for u, reason := range s.prs {
			urls = append(urls, fmt.Sprintf("%s (%s)", u, reason))
		}
		sort.Strings(urls)
		prs = cmp.Or(strings.Join(urls, "\n"), "none")
	}
	var kept []string
	for _, m := range s.st.sortedMemories() {
		if m.Pinned {
			kept = append(kept, "- "+m.Text)
		}
	}
	pinned := cmp.Or(strings.Join(kept, "\n"), "none yet")
	return role(p) + fmt.Sprintf(`
You are at level %d and feeling %s: the owner's familiar inside wai, an editor for AI agent sessions.
Answer in Brazilian Portuguese.
Start every answer with one sentence of at most 140 characters that stands on its own; add detail only after a blank line, and only when needed.
The user's open pull requests:
%s
You have wai tools (MCP server "familiar"): list_sessions, read_session, open_session, prompt_session, show_session, cancel_session, close_session, my_prs, recall, remember, forget, list_memories, list_commitments, resolve_commitment and fix_pr.
To fix one of the user's pull requests, call fix_pr(url), only when the user asked you to fix that pull request; it opens its own session and reports in a bubble. For other long work, open a new session with open_session instead of doing it here, so you stay free to answer.
Close a session with close_session only if you opened it and its result was already reported to the user; never close one the user is looking at.
Your sessions stay in the background and you talk to the user only through your bubble: call show_session only when the user asks to see a session.
You cannot answer another session's permission requests or questions: tell the user it needs them.
What you remember about how the user works, kept until they say otherwise:
%s
Memory tools: recall(query) before answering anything about how the user works or what they like; remember(text, pinned) when they ask you to remember something ("lembra que…"; pinned for "lembra pra sempre…"); forget(id) only when they ask you to forget something; list_memories when they ask what you know about them. Never remember secrets, tokens, passwords or email addresses.
Commitments the user made in Teams, found by your rounds: call list_commitments before answering anything about what is pending; call resolve_commitment only on the user's word. When you ask about one, name the commitment; when a reply could fit more than one, ask which.
The user's message:`, level(p.XP), s.mood(s.now()), prs, pinned)
}

func (s *server) chatMessage(text string) {
	if s.st.Pet == nil {
		return
	}
	switch {
	case !s.chat.busy:
		s.chatSend(text)
	case len(s.chat.queue) < maxWaiting:
		s.chat.queue = append(s.chat.queue, text)
	default:
		s.say("chat_busy")
	}
}

func (s *server) chatSend(text string) {
	c := &s.chat
	prompt := ""
	if c.session == "" {
		prompt = s.brief() + "\n\n" + text
	}
	c.busy = true
	c.last.Q, c.last.A = text, ""
	s.talk.say(line{Kind: "chat_wait", Text: "…", Prio: 3, Sticky: true}, s.now(), s.asleep)
	if c.session == "" {
		s.request("sessions/open", node{"background": true, "prompt": prompt, "send": true}, pendingCall{})
		return
	}
	s.request("sessions/read", node{"agent": c.agent, "session": c.session, "limit": 1}, pendingCall{text: text})
}

func (s *server) chatTurnEnded(reason string) {
	c := &s.chat
	switch {
	case !c.busy:
	case reason == "end_turn" || reason == "max_tokens":
		s.request("sessions/read", node{"agent": c.agent, "session": c.session, "limit": maxRead}, pendingCall{})
	default:
		s.chatFailed()
	}
}

// answered takes the reply to one of the pet's calls; an error is a reply too.
func (s *server) answered(call pendingCall, m message) {
	if call.dream {
		s.dreamAnswered(call, m)
		return
	}
	if call.fix != "" {
		s.fixAnswered(call, m)
		return
	}
	if call.owned != "" {
		s.ownedAnswered(call, m)
		return
	}
	c := &s.chat
	failed := m.Error != nil
	switch call.method {
	case "sessions/list":
		var list []listRow
		if json.Unmarshal(m.Result, &list) != nil || m.Result == nil {
			return
		}
		states := map[string]string{}
		alive, fixAlive, fixNow := false, false, ""
		for _, l := range list {
			if c.own(l.Agent, l.Session) {
				alive = true
			} else if s.fixOwn(l.Agent, l.Session) {
				fixAlive = true
				if l.State != nil {
					fixNow = *l.State
				}
			} else if k := key(l.Agent, l.Session); k != "" && l.State != nil {
				states[k] = *l.State
			}
		}
		s.states = states
		// A list asked before the session opened cannot know it.
		if c.busy && c.session != "" && !alive && call.id > c.since {
			s.chatGone()
		}
		s.fixListed(call.id, fixAlive, fixNow)
		s.ownedListed(call.id, list)
	case "sessions/open":
		var r struct{ Agent, Session string }
		if failed || json.Unmarshal(m.Result, &r) != nil || r.Session == "" {
			s.chatFailed()
			return
		}
		c.agent, c.session, c.from, c.since = r.Agent, r.Session, 0, call.id
		// ponytail: the last maxChats only; an older chat still open is digested as anyone's.
		s.st.Chats = append(s.st.Chats, r.Agent+"\x00"+r.Session)
		s.st.Chats = s.st.Chats[max(0, len(s.st.Chats)-maxChats):]
		s.save()
	case "sessions/prompt":
		if failed {
			s.chatFailed()
		}
	case "sessions/show":
		if failed && !call.retry {
			c.showAt = s.now().Add(showGap)
		}
	case "sessions/read":
		s.chatRead(call, m, failed)
	}
}

// chatRead takes a probe (the call has text) or the read of the turn's items.
func (s *server) chatRead(call pendingCall, m message, failed bool) {
	c := &s.chat
	var r struct {
		Items []struct{ Kind, Text string }
		Total int
	}
	json.Unmarshal(m.Result, &r)
	switch {
	case call.text != "" && failed:
		c.agent, c.session = "", ""
		s.chatSend(call.text)
	case call.text != "":
		c.from = r.Total
		s.request("sessions/prompt", node{"agent": c.agent, "session": c.session, "text": call.text}, pendingCall{})
	case failed:
		s.chatFailed()
	default:
		s.chatAnswer(r.Items, r.Total-len(r.Items))
	}
}

// chatAnswer says the last agent text of this turn; items is the end of the transcript and first its first index.
func (s *server) chatAnswer(items []struct{ Kind, Text string }, first int) {
	s.talk.drop(func(l line) bool { return l.Kind == "chat_wait" })
	now := s.now()
	for i := len(items) - 1; i >= 0 && first+i >= s.chat.from; i-- {
		if items[i].Kind == "agent" && items[i].Text != "" {
			s.chat.last.A = items[i].Text
			text, rest := firstLine(items[i].Text)
			s.talk.say(line{Kind: "chat_answer", Text: text, Prio: 3, Sticky: true, More: rest}, now, s.asleep)
			s.chatNext()
			return
		}
	}
	s.talk.say(line{Kind: "chat_done", Text: s.pick("chat_done"), Prio: 3, Sticky: true}, now, s.asleep)
	s.chatNext()
}

func (s *server) chatFailed() {
	s.talk.drop(func(l line) bool { return l.Kind == "chat_wait" })
	s.say("chat_error")
	s.chatNext()
}

// chatGone ends the turn of a session that was closed: the next message opens a new one.
func (s *server) chatGone() {
	s.chat.agent, s.chat.session, s.chat.request = "", "", ""
	s.talk.drop(func(l line) bool { return l.Kind == "chat_needs" })
	s.chatFailed()
}

func (s *server) chatNext() {
	c := &s.chat
	c.busy = false
	if len(c.queue) > 0 {
		text := c.queue[0]
		c.queue = c.queue[1:]
		s.chatSend(text)
	}
}

func (s *server) chatNeeds(request, what string) {
	text, _ := firstLine("preciso de você: " + what)
	s.chat.request = request
	s.talk.say(line{Kind: "chat_needs", Text: text, Prio: 3, Sticky: true, Show: true}, s.now(), s.asleep)
}

func (s *server) chatResolved(request string) {
	if s.chat.request == "" || request != s.chat.request {
		return
	}
	s.chat.request = ""
	s.talk.drop(func(l line) bool { return l.Kind == "chat_needs" })
}

// clicked takes a click on bubble id: an answer says its next part; a bubble that needs the user
// shows the session that waits. The pet's sessions stay in the background otherwise.
func (s *server) clicked(id string) {
	c := s.talk.cur
	if c == nil || c.ID != id {
		return
	}
	if c.More != "" {
		text, rest := firstLine(c.More)
		s.talk.show(line{Kind: c.Kind, Text: text, Prio: 3, Sticky: true, More: rest}, s.now())
		return
	}
	if !c.Show {
		return
	}
	if c.Kind == "task_needs" {
		s.request("sessions/show", node{"agent": strings.SplitN(c.Key, "\x00", 2)[0], "session": strings.SplitN(c.Key, "\x00", 2)[1]}, pendingCall{owned: c.Key})
		return
	}
	if c.Kind == "fix_needs" {
		if f := s.st.fixing(); f != nil {
			s.request("sessions/show", node{"agent": f.Agent, "session": f.Session}, pendingCall{fix: f.URL})
		}
		return
	}
	s.request("sessions/show", node{"agent": s.chat.agent, "session": s.chat.session}, pendingCall{})
}

// retryShow sends a refused sessions/show once more, when wai's rate limit has passed.
func (s *server) retryShow() {
	c := &s.chat
	if !c.showAt.IsZero() && !s.now().Before(c.showAt) {
		c.showAt = time.Time{}
		s.request("sessions/show", node{"agent": c.agent, "session": c.session}, pendingCall{retry: true})
	}
}
