package main

// The owner's commitments, found in their Teams by the rounds (round.go). They live in the house
// state, like the memories. Only the serve goroutine touches them. The pet never closes one on its
// own: done and dropped come only from the owner (a card button or resolve_commitment).

import (
	"cmp"
	"encoding/json"
	"fmt"
	"slices"
	"strings"
	"time"
)

type Evidence struct {
	Text string `json:"text"`
	Link string `json:"link"`
}

type Commitment struct {
	ID       int        `json:"id"`
	What     string     `json:"what"`
	Who      string     `json:"who,omitempty"`
	Due      string     `json:"due,omitempty"`  // YYYY-MM-DD
	Said     string     `json:"said,omitempty"` // YYYY-MM-DD
	Link     string     `json:"link"`           // its identity
	State    string     `json:"state"`          // open | asking | done | dropped
	Evidence *Evidence  `json:"evidence,omitempty"`
	Refused  []string   `json:"refused,omitempty"`  // evidence links the owner turned down
	Reminded string     `json:"reminded,omitempty"` // the local day of its last bubble
	Closed   *time.Time `json:"closed,omitempty"`
}

const (
	maxWhat     = 80 // runes
	maxWho      = 40
	closedAfter = 30 * 24 * time.Hour
)

// day keeps s when it is a YYYY-MM-DD date.
func day(s string) string {
	if _, err := time.Parse("2006-01-02", s); err != nil {
		return ""
	}
	return s
}

func (st *State) commitmentAt(id int) int {
	return slices.IndexFunc(st.Commitments, func(c Commitment) bool { return c.ID == id })
}

// addCommitment adds an open commitment unless its link is known in any state, it has no link or
// what, or it looks like a secret.
func (st *State) addCommitment(what, who, due, link, said string) bool {
	what, who, link = cut(what, maxWhat), cut(who, maxWho), strings.TrimSpace(link)
	if what == "" || link == "" || looksSecret(what) || looksSecret(who) ||
		slices.ContainsFunc(st.Commitments, func(c Commitment) bool { return c.Link == link }) {
		return false
	}
	st.NextCommitment++
	st.Commitments = append(st.Commitments, Commitment{ID: st.NextCommitment, What: what, Who: who,
		Due: day(due), Said: day(said), Link: link, State: "open"})
	return true
}

// giveEvidence moves an open commitment to asking, unless the owner already turned that link down.
func (st *State) giveEvidence(id int, text, link string) bool {
	i := st.commitmentAt(id)
	text, link = cut(text, maxWhat), strings.TrimSpace(link)
	if i < 0 || text == "" || link == "" || looksSecret(text) {
		return false
	}
	c := &st.Commitments[i]
	if c.State != "open" || slices.Contains(c.Refused, link) {
		return false
	}
	c.State, c.Evidence, c.Reminded = "asking", &Evidence{text, link}, "" // the question is a new bubble, even on a day it was reminded
	return true
}

// resolve takes the owner's answer: done, not_yet (the evidence is wrong) or drop.
func (st *State) resolve(id int, answer string, now time.Time) error {
	i := st.commitmentAt(id)
	if i < 0 {
		return fmt.Errorf("no commitment %d", id)
	}
	c := &st.Commitments[i]
	pending := c.State == "open" || c.State == "asking"
	switch answer {
	case "done", "drop":
		if !pending {
			return fmt.Errorf("commitment %d is already %s", id, c.State)
		}
		c.State, c.Closed = map[string]string{"done": "done", "drop": "dropped"}[answer], &now
	case "not_yet":
		if c.State != "asking" {
			return fmt.Errorf("commitment %d has no evidence to turn down", id)
		}
		c.Refused = append(c.Refused, c.Evidence.Link)
		c.State, c.Evidence = "open", nil
	default:
		return fmt.Errorf("answer must be done, not_yet or drop, not %q", answer)
	}
	return nil
}

// cleanCommitments lets done and dropped ones go closedAfter they closed; until then their links
// keep a round from adding them again.
func (st *State) cleanCommitments(now time.Time) {
	st.Commitments = slices.DeleteFunc(st.Commitments, func(c Commitment) bool {
		return c.Closed != nil && now.Sub(*c.Closed) > closedAfter
	})
}

// pending: the asking ones first, then by due date, no due date last.
func (st *State) pending() []Commitment {
	var out []Commitment
	for _, c := range st.Commitments {
		if c.State == "open" || c.State == "asking" {
			out = append(out, c)
		}
	}
	rank := func(c Commitment) int {
		switch {
		case c.State == "asking":
			return 0
		case c.Due != "":
			return 1
		}
		return 2
	}
	slices.SortStableFunc(out, func(a, b Commitment) int {
		return cmp.Or(rank(a)-rank(b), strings.Compare(a.Due, b.Due), a.ID-b.ID)
	})
	return out
}

// resolveCommitment applies the owner's answer, takes its bubbles down and saves.
func (s *server) resolveCommitment(id int, answer string) error {
	var links []string
	if i := s.st.commitmentAt(id); i >= 0 {
		c := s.st.Commitments[i]
		links = append(links, c.Link)
		if c.Evidence != nil {
			links = append(links, c.Evidence.Link)
		}
	}
	if err := s.st.resolve(id, answer, s.now()); err != nil {
		return err
	}
	s.talk.drop(func(l line) bool {
		return (l.Kind == "commit_due" || l.Kind == "commit_ask") && slices.Contains(links, l.URL)
	})
	s.save()
	return nil
}

// commitTool answers a commitment tool of the pet's session; false for any other tool.
func (s *server) commitTool(tool string, raw json.RawMessage) (bridgeReply, bool) {
	var res any
	switch tool {
	case "list_commitments":
		res = s.st.pending()
	case "resolve_commitment":
		var a struct {
			ID     int
			Answer string
		}
		json.Unmarshal(raw, &a)
		if err := s.resolveCommitment(a.ID, a.Answer); err != nil {
			return bridgeReply{Error: err.Error()}, true
		}
		res = s.st.Commitments[s.st.commitmentAt(a.ID)]
	default:
		return bridgeReply{}, false
	}
	out, _ := json.Marshal(res)
	return bridgeReply{Result: out}, true
}
