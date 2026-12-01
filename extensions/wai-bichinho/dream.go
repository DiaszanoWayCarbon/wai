package main

// The digest: when the pet falls asleep it reads what changed in the owner's sessions since the
// last time and asks Claude which habits that shows, to remember them.

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"slices"
	"strings"
	"time"
	"unicode/utf8"
)

const (
	dreamModel    = "claude-sonnet-5-5"
	maxDreams     = 6   // a day
	dreamRead     = 200 // items read per session
	maxDreamInput = 20000
	userCut       = 500 // runes kept of an owner's message
	agentCut      = 160 // and of an agent's reply
	maxDreamAdds  = 10
)

const dreamSystem = "You keep the memory of how the owner works, for their pet assistant inside wai, an editor for AI agent sessions. You get what changed in the owner's sessions since last time and the memories you already have, each with its id. Return as new memories the habits and preferences that show how the owner works: how they branch, commit, review, test and release, which repositories and tools they use, how they answer permissions. Each new memory is one short sentence in Brazilian Portuguese, at most 120 characters, about the owner, true beyond today: never a one-off task, never what an agent did on its own. Never store secrets, tokens, passwords, keys, email addresses, phone numbers, people's names or any other personal data, even when the owner pasted them. If a new memory says the same as an existing one, return that id to reinforce instead. Return the ids of existing memories this input confirms. When nothing shows how the owner works, return empty lists. At most 10 new memories."

const dreamSchema = `{"type":"object","properties":{"add":{"type":"array","items":{"type":"string"}},"reinforce":{"type":"array","items":{"type":"integer"}}},"required":["add","reinforce"],"additionalProperties":false}`

// digest is the one in flight: reads still unanswered, the input so far, and the cursors it reaches.
type digest struct {
	busy    bool
	waiting int
	input   []string
	size    int // runes in input
	full    bool
	next    map[string]int
}

type dreamResult struct {
	add       []string
	reinforce []int
	next      map[string]int
	err       error
}

func cut(text string, n int) string {
	text = strings.Join(strings.Fields(text), " ")
	if r := []rune(text); len(r) > n {
		return string(r[:n-1]) + "…"
	}
	return text
}

// fallAsleep cleans the memories up, and starts a digest unless one ran this sleep's day too often,
// failed lately or is still running.
func (s *server) fallAsleep(now time.Time) {
	s.st.cleanMemories(now)
	s.save()
	today := now.Format("2006-01-02")
	if s.dream == nil || s.dg.busy || now.Sub(s.dreamFailed) < genBackoff || (s.st.DreamDay == today && s.st.Dreams >= maxDreams) {
		return
	}
	s.dg = digest{busy: true, next: map[string]int{}}
	s.request("sessions/list", nil, pendingCall{dream: true})
}

// dreamAnswered takes the digest's list, then each session's read; a failed read counts down too.
func (s *server) dreamAnswered(call pendingCall, m message) {
	if call.method == "sessions/list" {
		var list []struct{ Agent, Session, Title string }
		if m.Error != nil || json.Unmarshal(m.Result, &list) != nil {
			s.dg.busy = false
			return
		}
		for _, l := range list {
			if l.Agent != "" && l.Session != "" && !s.st.fixSession(l.Agent, l.Session) {
				s.dg.waiting++
				s.request("sessions/read", node{"agent": l.Agent, "session": l.Session, "limit": dreamRead},
					pendingCall{dream: true, key: l.Agent + "\x00" + l.Session, text: l.Title})
			}
		}
	} else {
		s.dg.waiting--
		s.digestRead(call, m)
	}
	if s.dg.waiting == 0 {
		s.dreamReady(s.now())
	}
}

// digestRead adds a session's new items to the input, and where its cursor goes.
func (s *server) digestRead(call pendingCall, m message) {
	old, known := s.st.Cursors[call.key]
	var r struct {
		Items []struct {
			Kind, Text, Title, Message string
			Answered                   *string
		}
		Total int
	}
	if m.Error != nil || json.Unmarshal(m.Result, &r) != nil || s.dg.full {
		if known {
			s.dg.next[call.key] = old
		}
		return
	}
	// the pet's chat, this run's or one before a restart
	own := (s.chat.session != "" && call.key == s.chat.agent+"\x00"+s.chat.session) || slices.Contains(s.st.Chats, call.key)
	if r.Total < old {
		old = 0
	}
	first := r.Total - len(r.Items)
	next := r.Total
	var lines []string
	for i, it := range r.Items {
		if first+i < old {
			continue
		}
		l := ""
		switch {
		case (it.Kind == "permission" || it.Kind == "question") && it.Answered == nil:
			next = first + i // a waiting card is read again once answered
		case it.Kind == "user" && own:
			_, text, found := strings.Cut(it.Text, "The user's message:")
			if !found {
				text = it.Text
			}
			l = "Owner: " + cut(text, userCut)
		case it.Kind == "user":
			l = "Owner: " + cut(it.Text, userCut)
		case own:
		case it.Kind == "agent" && it.Text != "":
			l = "Agent: " + cut(it.Text, agentCut)
		case it.Kind == "permission":
			l = fmt.Sprintf("Permission %q: %s", cut(it.Title, agentCut), *it.Answered)
		case it.Kind == "question":
			l = fmt.Sprintf("Question %q: %s", cut(it.Message, agentCut), cut(*it.Answered, agentCut))
		}
		if next != r.Total {
			break
		}
		if l == "" {
			continue
		}
		n := utf8.RuneCountInString(l) + 1
		if s.dg.size+n > maxDreamInput {
			next, s.dg.full = first+i, true // the rest waits for the next digest
			break
		}
		s.dg.size += n
		lines = append(lines, l)
	}
	s.dg.next[call.key] = next
	if len(lines) > 0 {
		s.dg.input = append(s.dg.input, fmt.Sprintf("Session %q:", call.text))
		s.dg.input = append(s.dg.input, lines...)
	}
}

// dreamReady runs Claude on the input; with none, it only moves the cursors.
func (s *server) dreamReady(now time.Time) {
	if len(s.dg.input) == 0 {
		s.st.Cursors = s.dg.next
		s.dg.busy = false
		s.save()
		return
	}
	if today := now.Format("2006-01-02"); s.st.DreamDay != today {
		s.st.DreamDay, s.st.Dreams = today, 0
	}
	s.st.Dreams++
	s.save()
	known := []string{}
	for _, m := range s.st.Memories {
		known = append(known, fmt.Sprintf("#%d %s", m.ID, m.Text))
	}
	if len(known) == 0 {
		known = append(known, "none")
	}
	prompt := "Memories you already have:\n" + strings.Join(known, "\n") +
		"\n\nWhat changed in the owner's sessions:\n" + strings.Join(s.dg.input, "\n")
	run, out, next := s.dream, s.dreamt, s.dg.next
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), genTimeout)
		defer cancel()
		res := dreamResult{next: next}
		raw, err := run(ctx, dreamSystem, prompt, dreamSchema)
		if err == nil {
			res.add, res.reinforce, err = parseDream(raw)
		}
		res.err = err
		out <- res
	}()
}

func parseDream(out []byte) (add []string, reinforce []int, err error) {
	raw, err := structured(out)
	if err != nil {
		return nil, nil, err
	}
	var got struct {
		Add       []string
		Reinforce []int
	}
	if err := json.Unmarshal(raw, &got); err != nil {
		return nil, nil, err
	}
	return got.Add[:min(len(got.Add), maxDreamAdds)], got.Reinforce, nil
}

// gotDream keeps the digest's memories; a failure keeps the cursors, to read the same next time.
func (s *server) gotDream(d dreamResult, now time.Time) {
	s.dg.busy = false
	if d.err != nil {
		s.dreamFailed = now
		fmt.Fprintln(os.Stderr, "wai-bichinho: dream:", d.err)
		return
	}
	for _, id := range d.reinforce {
		if i := s.st.memoryAt(id); i >= 0 {
			s.st.Memories[i].Reinforced++
			s.st.Memories[i].Touched = now
		}
	}
	for _, text := range d.add {
		s.st.remember(text, false, "observed", now)
	}
	s.st.Cursors = d.next
	s.note("dreamt about the day")
	s.st.cleanMemories(now)
	s.save()
}
