package main

// The memory bank: how the owner works, taught through the memory tools or digested while the pet
// sleeps. It lives in the house state, so every pet shares it. Only the serve goroutine touches it.

import (
	"cmp"
	"encoding/json"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"
)

type Memory struct {
	ID         int       `json:"id"`
	Text       string    `json:"text"`
	Pinned     bool      `json:"pinned,omitempty"`
	Source     string    `json:"source"` // observed | taught
	Created    time.Time `json:"created"`
	Touched    time.Time `json:"touched"` // the last use, reinforcement or creation
	Uses       int       `json:"uses,omitempty"`
	Reinforced int       `json:"reinforced,omitempty"`
}

const (
	maxMemoryLen = 160 // runes
	maxRecall    = 10
	forgetAfter  = 60 * 24 * time.Hour
	maxUnpinned  = 200
)

func (m Memory) score() int { return m.Uses + m.Reinforced }

// pinnedFirst orders pinned memories before the others.
func pinnedFirst(a, b Memory) int {
	switch {
	case a.Pinned == b.Pinned:
		return 0
	case a.Pinned:
		return -1
	}
	return 1
}

func sameText(a, b string) bool {
	return strings.EqualFold(strings.Join(strings.Fields(a), " "), strings.Join(strings.Fields(b), " "))
}

// looksSecret: an email address, or a long run of letters and digits such as a token or a key.
func looksSecret(text string) bool {
	for _, w := range strings.Fields(text) {
		if at := strings.IndexByte(w, '@'); at > 0 && strings.Contains(w[at:], ".") {
			return true
		}
		letters := strings.IndexFunc(w, unicode.IsLetter) >= 0
		digits := strings.IndexFunc(w, unicode.IsDigit) >= 0
		if letters && digits && utf8.RuneCountInString(w) >= 24 {
			return true
		}
	}
	return false
}

// remember adds a memory, or reinforces the one with the same text (pinning it when asked).
func (st *State) remember(text string, pinned bool, source string, now time.Time) (*Memory, error) {
	text = strings.Join(strings.Fields(text), " ")
	switch {
	case text == "":
		return nil, errors.New("nothing to remember")
	case looksSecret(text):
		return nil, errors.New("that looks like a secret or personal data: not kept")
	}
	if r := []rune(text); len(r) > maxMemoryLen {
		text = string(r[:maxMemoryLen])
	}
	for i := range st.Memories {
		if m := &st.Memories[i]; sameText(m.Text, text) {
			m.Reinforced++
			m.Touched = now
			m.Pinned = m.Pinned || pinned
			return m, nil
		}
	}
	st.NextMemory++
	st.Memories = append(st.Memories, Memory{ID: st.NextMemory, Text: text, Pinned: pinned, Source: source, Created: now, Touched: now})
	return &st.Memories[len(st.Memories)-1], nil
}

func (st *State) memoryAt(id int) int {
	return slices.IndexFunc(st.Memories, func(m Memory) bool { return m.ID == id })
}

func (st *State) forget(id int) bool {
	i := st.memoryAt(id)
	if i >= 0 {
		st.Memories = slices.Delete(st.Memories, i, i+1)
	}
	return i >= 0
}

func (st *State) pin(id int, pinned bool) bool {
	i := st.memoryAt(id)
	if i >= 0 {
		st.Memories[i].Pinned = pinned
	}
	return i >= 0
}

// ponytail: too common to tell memories apart; a word-overlap match is enough for 200 short sentences.
var stopWords = map[string]bool{"que": true, "como": true, "para": true, "com": true, "uma": true,
	"dos": true, "das": true, "nos": true, "nas": true, "por": true, "pelo": true, "pela": true,
	"mais": true, "mas": true, "sobre": true, "você": true, "voce": true, "sabe": true, "the": true,
	"and": true, "for": true}

// words are the query's or a memory's words of 3+ letters, lowercased, common ones left out.
func words(s string) map[string]bool {
	w := map[string]bool{}
	for _, f := range strings.FieldsFunc(strings.ToLower(s), func(r rune) bool {
		return !unicode.IsLetter(r) && !unicode.IsDigit(r)
	}) {
		if utf8.RuneCountInString(f) >= 3 && !stopWords[f] {
			w[f] = true
		}
	}
	return w
}

// recall gives the memories that share most words with query, at most maxRecall; each one given
// counts as a use.
func (st *State) recall(query string, now time.Time) []Memory {
	q := words(query)
	type hit struct{ i, score int }
	var hits []hit
	for i, m := range st.Memories {
		n := 0
		for w := range words(m.Text) {
			if q[w] {
				n++
			}
		}
		if n > 0 {
			hits = append(hits, hit{i, n})
		}
	}
	slices.SortStableFunc(hits, func(a, b hit) int {
		ma, mb := st.Memories[a.i], st.Memories[b.i]
		return cmp.Or(b.score-a.score, pinnedFirst(ma, mb), mb.Uses-ma.Uses)
	})
	got := []Memory{}
	for _, h := range hits[:min(len(hits), maxRecall)] {
		m := &st.Memories[h.i]
		m.Uses++
		m.Touched = now
		got = append(got, *m)
	}
	return got
}

// sortedMemories: pinned first, then the most used and reinforced, then the most recently touched.
func (st *State) sortedMemories() []Memory {
	out := slices.Clone(st.Memories)
	slices.SortStableFunc(out, func(a, b Memory) int {
		return cmp.Or(pinnedFirst(a, b), b.score()-a.score(), b.Touched.Compare(a.Touched))
	})
	return out
}

// cleanMemories drops unpinned memories untouched for forgetAfter, then the lowest scored (the
// oldest touched first) above maxUnpinned. Pinned ones go only when the owner says so.
func (st *State) cleanMemories(now time.Time) {
	st.Memories = slices.DeleteFunc(st.Memories, func(m Memory) bool {
		return !m.Pinned && now.Sub(m.Touched) > forgetAfter
	})
	var loose []Memory
	for _, m := range st.Memories {
		if !m.Pinned {
			loose = append(loose, m)
		}
	}
	if len(loose) <= maxUnpinned {
		return
	}
	slices.SortStableFunc(loose, func(a, b Memory) int {
		return cmp.Or(a.score()-b.score(), a.Touched.Compare(b.Touched))
	})
	drop := map[int]bool{}
	for _, m := range loose[:len(loose)-maxUnpinned] {
		drop[m.ID] = true
	}
	st.Memories = slices.DeleteFunc(st.Memories, func(m Memory) bool { return drop[m.ID] })
}

// shownMemory is a memory as the tools give it.
type shownMemory struct {
	ID     int    `json:"id"`
	Text   string `json:"text"`
	Pinned bool   `json:"pinned"`
}

func shown(ms []Memory) []shownMemory {
	out := []shownMemory{}
	for _, m := range ms {
		out = append(out, shownMemory{m.ID, m.Text, m.Pinned})
	}
	return out
}

// memoryTool answers a memory tool of the pet's session; false for any other tool.
func (s *server) memoryTool(tool string, raw json.RawMessage) (bridgeReply, bool) {
	var a struct {
		Query, Text string
		Pinned      bool
		ID          int
	}
	json.Unmarshal(raw, &a)
	now := s.now()
	var res any
	switch tool {
	case "recall":
		res = shown(s.st.recall(a.Query, now))
	case "remember":
		m, err := s.st.remember(a.Text, a.Pinned, "taught", now)
		if err != nil {
			return bridgeReply{Error: err.Error()}, true
		}
		res = shown([]Memory{*m})[0]
	case "forget":
		if !s.st.forget(a.ID) {
			return bridgeReply{Error: fmt.Sprintf("no memory %d", a.ID)}, true
		}
	case "list_memories":
		res = shown(s.st.sortedMemories())
	default:
		return bridgeReply{}, false
	}
	if tool != "list_memories" {
		s.save()
	}
	out, _ := json.Marshal(res)
	return bridgeReply{Result: out}, true
}
