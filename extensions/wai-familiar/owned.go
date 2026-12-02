package main

import (
	"encoding/json"
	"fmt"
	"slices"
	"strings"
	"time"
)

// Owned is a session the Familiar opened besides its chat: a PR fix or a delegated task.
type Owned struct {
	Agent   string    `json:"agent"`
	Session string    `json:"session"`
	Kind    string    `json:"kind"`  // "fix" or "task"
	Title   string    `json:"title"` // the PR's name or the task prompt's first line
	Opened  time.Time `json:"opened"`
	State   string    `json:"state,omitempty"`   // the last session_state or list state
	Waiting string    `json:"waiting,omitempty"` // the permission/question request it waits on
	Done    bool      `json:"done,omitempty"`    // reported, or nothing to report: close once idle
	Shown   bool      `json:"shown,omitempty"`   // the owner saw it: never closed by the Familiar
	since   int       // the call id that recorded it this run; 0 when loaded
}

const maxIdleOwned = 5

type listRow struct {
	Agent, Session, State *string
	Hidden                *bool
}

func (o *Owned) key() string { return o.Agent + "\x00" + o.Session }

func (o *Owned) quiet() bool { return o.State != "working" && o.State != "needs_you" }

func (o *Owned) idle() bool { return o.quiet() && o.Waiting == "" }

// own records a session once; a new one is busy, as sessions/open with send leaves it.
func (st *State) own(agent, session, kind, title string, now time.Time) *Owned {
	if o := st.ownedOf(agent, session); o != nil {
		return o
	}
	st.Owned = append(st.Owned, Owned{Agent: agent, Session: session, Kind: kind, Title: title, Opened: now, State: "working"})
	return &st.Owned[len(st.Owned)-1]
}

func (st *State) ownedOf(agent, session string) *Owned {
	for i := range st.Owned {
		if st.Owned[i].Agent == agent && st.Owned[i].Session == session {
			return &st.Owned[i]
		}
	}
	return nil
}

func (s *server) ownedByKey(k string) *Owned {
	agent, session, _ := strings.Cut(k, "\x00")
	return s.st.ownedOf(agent, session)
}

func (s *server) ownedPtr(agent, session *string) *Owned {
	if agent == nil || session == nil {
		return nil
	}
	return s.st.ownedOf(*agent, *session)
}

// ownedOpened records a session its open call (id) answered, and caps the idle ones.
func (s *server) ownedOpened(id int, agent, session, kind, title string) *Owned {
	o := s.st.own(agent, session, kind, title, s.now())
	o.since = id
	s.tidyOwned()
	s.save()
	return o
}

func (s *server) ownedRemove(o *Owned) {
	k := o.key()
	s.talk.drop(func(l line) bool { return l.Key == k })
	s.st.Owned = slices.DeleteFunc(s.st.Owned, func(x Owned) bool { return x.Agent == o.Agent && x.Session == o.Session })
	s.save()
}

func (s *server) ownedState(agent, session *string, state string) {
	if o := s.ownedPtr(agent, session); o != nil {
		o.State = state
		s.save()
		s.tidyOwned()
	}
}

// ownedNeeds notes the request an owned session waits on; a task asks the owner in a bubble.
func (s *server) ownedNeeds(agent, session *string, request, what string) bool {
	o := s.ownedPtr(agent, session)
	if o == nil {
		return false
	}
	o.Waiting = request
	s.save()
	if o.Kind == "task" {
		text, _ := firstLine("preciso de você: " + what)
		s.talk.say(line{Kind: "task_needs", Text: text, Prio: 3, Sticky: true, Show: true, Key: o.key()}, s.now(), s.asleep)
	}
	return true
}

func (s *server) ownedResolved(agent, session *string, request string) bool {
	o := s.ownedPtr(agent, session)
	if o == nil {
		return false
	}
	if o.Waiting != "" && o.Waiting == request {
		o.Waiting = ""
		k := o.key()
		s.talk.drop(func(l line) bool { return l.Kind == "task_needs" && l.Key == k })
		s.save()
		s.tidyOwned()
	}
	return true
}

// ownedEnded is an owned session's turn ending: a task not reported yet reads its result.
func (s *server) ownedEnded(agent, session *string) {
	o := s.ownedPtr(agent, session)
	if o == nil {
		return
	}
	o.State = "idle"
	s.save()
	if o.Kind == "task" && !o.Done {
		s.request("sessions/read", node{"agent": o.Agent, "session": o.Session, "limit": 20}, pendingCall{owned: o.key()})
		return
	}
	s.tidyOwned()
}

// ownedListed prunes the owned sessions a list that should know them misses, and refreshes the others' state.
func (s *server) ownedListed(callID int, rows []listRow) {
	listed, hidden := map[string]string{}, map[string]bool{}
	for _, r := range rows {
		if k := key(r.Agent, r.Session); k != "" {
			hidden[k] = r.Hidden != nil && !*r.Hidden
			listed[k] = ""
			if r.State != nil {
				listed[k] = *r.State
			}
		}
	}
	for _, o := range slices.Clone(s.st.Owned) {
		o := s.st.ownedOf(o.Agent, o.Session)
		if state, ok := listed[o.key()]; ok {
			if state != "" {
				o.State = state
			}
			if hidden[o.key()] {
				o.Shown = true // the owner showed it
			}
		} else if o.since < callID {
			s.ownedRemove(o)
		}
	}
	s.save()
	s.tidyOwned()
}

// ownedAnswered takes wai's answer to a call about an owned session.
func (s *server) ownedAnswered(call pendingCall, m message) {
	o := s.ownedByKey(call.owned)
	if o == nil {
		return
	}
	switch call.method {
	case "sessions/read":
		var r struct{ Items []struct{ Kind, Text string } }
		if m.Error != nil || json.Unmarshal(m.Result, &r) != nil || o.Kind != "task" || o.Done {
			return
		}
		said := ""
		for i := len(r.Items) - 1; i >= 0 && said == ""; i-- {
			if r.Items[i].Kind == "agent" {
				said = r.Items[i].Text
			}
		}
		text, rest := fmt.Sprintf("Terminei \"%s\".", o.Title), ""
		if strings.TrimSpace(said) != "" {
			text, rest = firstLine(fmt.Sprintf("Terminei \"%s\": %s", o.Title, said))
		}
		s.talk.say(line{Kind: "task_done", Text: text, Prio: 3, Sticky: true, More: rest}, s.now(), s.asleep)
		o.Done = true
		s.save()
		s.tidyOwned()
	case "sessions/close":
		if m.Error == nil {
			s.ownedRemove(o)
			return
		}
		var e struct {
			Message string `json:"message"`
		}
		json.Unmarshal(m.Error, &e)
		switch {
		case strings.HasPrefix(e.Message, "No session"):
			s.ownedRemove(o)
		case strings.HasSuffix(e.Message, "is not hidden") || strings.Contains(e.Message, "was not opened by"):
			o.Shown = true // not ours to close: stop trying
			s.save()
		}
	case "sessions/show":
		if m.Error == nil {
			o.Shown = true
			s.save()
		}
	}
}

// tidyOwned closes the owned sessions that are done, then the oldest idle ones past the cap.
// One close at a time per session: a close still unanswered counts as sent.
func (s *server) tidyOwned() {
	closing := func(o *Owned) bool {
		for _, p := range s.pending {
			if p.method == "sessions/close" && p.owned == o.key() {
				return true
			}
		}
		return false
	}
	closeIt := func(o *Owned) {
		s.request("sessions/close", node{"agent": o.Agent, "session": o.Session}, pendingCall{owned: o.key()})
	}
	for i := range s.st.Owned {
		if o := &s.st.Owned[i]; o.Done && !o.Shown && o.idle() && !closing(o) {
			closeIt(o)
		}
	}
	for {
		n := 0
		var oldest *Owned
		for i := range s.st.Owned {
			o := &s.st.Owned[i]
			if o.Shown || !o.quiet() || closing(o) {
				continue
			}
			n++
			if o.Waiting == "" && (oldest == nil || o.Opened.Before(oldest.Opened)) {
				oldest = o
			}
		}
		if n <= maxIdleOwned || oldest == nil {
			return
		}
		closeIt(oldest)
	}
}

// ownedBridged records what the pet's own tool calls did to the sessions: an open it made, a show or a close.
func (s *server) ownedBridged(call pendingCall, m message) {
	if call.method == "sessions/open" && m.Error == nil {
		var r struct{ Agent, Session string }
		if json.Unmarshal(m.Result, &r) == nil && r.Session != "" {
			title, _ := firstLine(call.text)
			s.ownedOpened(call.id, r.Agent, r.Session, "task", title)
		}
	} else if call.owned != "" {
		s.ownedAnswered(call, m)
	}
}

// isTask is whether agent/session is a task the Familiar owns: its waits have their own bubble.
func (s *server) isTask(agent, session *string) bool {
	o := s.ownedPtr(agent, session)
	return o != nil && o.Kind == "task"
}
