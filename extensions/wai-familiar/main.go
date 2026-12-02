// wai-familiar: a wai extension (line-delimited JSON-RPC 2.0 on stdio) that keeps a small pet in a
// dock at the foot of the sidebar. It hatches from an egg at a rarity, grows on your agents' finished turns and
// reacts to the focused session.
package main

import (
	"bufio"
	"cmp"
	"encoding/json"
	"fmt"
	"io"
	"math/rand/v2"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

const (
	petPanel   = "pet"
	cardPanel  = "card"
	stateFile  = "pet.json"
	frameEvery = 250 * time.Millisecond
	// A session list every listEvery frames drops the states of closed sessions.
	listEvery = 120
	sleepGap  = 20 * time.Minute
	flashFor  = 4 * time.Second
)

type message struct {
	ID     json.RawMessage `json:"id,omitempty"`
	Method string          `json:"method,omitempty"`
	Params json.RawMessage `json:"params,omitempty"`
	Result json.RawMessage `json:"result,omitempty"`
	Error  json.RawMessage `json:"error,omitempty"`
}

type node = map[string]any

type server struct {
	out io.Writer
	now func() time.Time
	rng *rand.Rand

	path  string // pet.json; empty until initialize
	st    State
	ready bool

	focused   string            // agent\x00session, or "" when no session is focused
	states    map[string]string // agent\x00session → idle, working, needs_you, error
	lastEvent time.Time         // sleeps after sleepGap without one
	flash     struct {          // a short reaction
		mood  string
		until time.Time
	}
	frame    int
	walk     walk
	moved    bool // the pet walked on the last frame
	ticks    int
	reqID    int
	pending  map[int]pendingCall
	fixSince int // the id of the running fix's sessions/open: a list asked before it cannot know the session
	chat     chat
	mention  *string           // the name last sent to mentions/set; nil until the first
	sent     map[string]string // the last tree sent per panel
	prs      map[string]string // my open PRs, URL → reason, from wai-waycarbon; nil until its first event
	bridge   chan bridgeCall   // tool calls from `wai-familiar mcp`; nil in tests

	claude    string // the CLI's path; "" without one
	run       runner // nil until initialize finds claude
	gen       chan pools
	genBusy   bool
	genFailed time.Time

	dream       runner // the digest's; nil until initialize finds claude
	dreamt      chan dreamResult
	dg          digest
	dreamFailed time.Time

	round       runner // the Teams round's; nil until initialize finds claude
	rounds      chan roundResult
	roundBusy   bool
	roundFailed time.Time

	talk   speech
	asleep bool // last frame's value
}

func newServer(out io.Writer, now func() time.Time, rng *rand.Rand) *server {
	return &server{out: out, now: now, rng: rng, gen: make(chan pools, 1), dreamt: make(chan dreamResult, 1), rounds: make(chan roundResult, 1), st: newState(), walk: walk{x: (stageW - W) / 2, dir: 1, pause: 6}, states: map[string]string{}, pending: map[int]pendingCall{}, sent: map[string]string{}}
}

func (s *server) write(v any) {
	b, _ := json.Marshal(v)
	fmt.Fprintf(s.out, "%s\n", b)
}

func (s *server) call(method string, params any) {
	s.write(node{"jsonrpc": "2.0", "method": method, "params": params})
}

func key(agent, session *string) string {
	if agent == nil || session == nil {
		return ""
	}
	return *agent + "\x00" + *session
}

// migrate copies Bichinho's pet.json into dir when dir has none. It never moves or deletes the old file.
func migrate(dir string) {
	if _, err := os.Stat(filepath.Join(dir, stateFile)); err == nil {
		return
	}
	b, err := os.ReadFile(filepath.Join(filepath.Dir(dir), "wai-bichinho", stateFile))
	if err != nil {
		return
	}
	if err := os.WriteFile(filepath.Join(dir, stateFile), b, 0o600); err != nil {
		fmt.Fprintln(os.Stderr, "wai-familiar: cannot carry Bichinho's data over:", err)
	}
}

func (s *server) load() {
	b, err := os.ReadFile(s.path)
	if err != nil {
		return
	}
	var st State
	if err := json.Unmarshal(b, &st); err != nil {
		fmt.Fprintln(os.Stderr, "wai-familiar: cannot read", s.path+":", err)
		return
	}
	if st.Seen == nil {
		st.Seen = map[string]bool{}
	}
	// 0.3.1 kept species the dex replaced; ones nobody knows (a newer version wrote them) are left out.
	line := func(id string) (string, bool) {
		if lineByID(id) == nil {
			id = oldSpecies[id]
		}
		return id, lineByID(id) != nil
	}
	seen := map[string]bool{}
	for id, shiny := range st.Seen {
		if isForm(id) {
			seen[id] = seen[id] || shiny
		} else if id, ok := line(id); ok {
			seen[id] = seen[id] || shiny
		}
	}
	mark := func(p *Pet) {
		id := formOf(p).ID
		seen[id] = seen[id] || p.Shiny
	}
	if st.Pet != nil {
		if id, ok := line(st.Pet.Species); ok {
			st.Pet.Species = id
			mark(st.Pet)
		} else {
			st.Pet = nil
		}
	}
	past := st.Past[:0]
	for _, p := range st.Past {
		if id, ok := line(p.Species); ok {
			p.Species = id
			mark(&p)
			past = append(past, p)
		}
	}
	st.Past, st.Seen = past, seen
	if st.LinesV != linesVersion {
		st.Lines, st.LinesAt = nil, time.Time{}
	}
	s.st = st
}

// save writes pet.json whole, through a temporary file, so a crash never leaves half of it.
func (s *server) save() {
	if s.path == "" {
		return
	}
	b, _ := json.MarshalIndent(s.st, "", "  ")
	tmp := s.path + ".tmp"
	if err := os.WriteFile(tmp, b, 0o600); err != nil {
		fmt.Fprintln(os.Stderr, "wai-familiar: cannot save:", err)
		return
	}
	if err := os.Rename(tmp, s.path); err != nil {
		fmt.Fprintln(os.Stderr, "wai-familiar: cannot save:", err)
	}
}

func (s *server) react(mood string) {
	s.flash.mood, s.flash.until = mood, s.now().Add(flashFor)
}

// mood picks the pet's mood, most urgent first.
func (s *server) mood(now time.Time) string {
	p := s.st.Pet
	if p == nil {
		return "egg"
	}
	if now.Before(s.flash.until) {
		return s.flash.mood
	}
	for _, state := range s.states {
		if state == "needs_you" {
			return "alert"
		}
	}
	if s.chat.busy {
		return "working"
	}
	switch s.states[s.focused] {
	case "error":
		return "error"
	case "working":
		return "working"
	}
	if s.countPRs(attention) > 0 {
		return "alert"
	}
	if s.countPRs(func(r string) bool { return r == "approved" }) > 0 {
		return "happy"
	}
	if now.Sub(s.lastEvent) > sleepGap {
		return "sleeping"
	}
	return "idle"
}

// attention is a PR reason that asks the user to fix something.
func attention(reason string) bool {
	return reason == "conflict" || reason == "ci_failed" || reason == "changes_requested"
}

func (s *server) countPRs(match func(string) bool) int {
	n := 0
	for _, r := range s.prs {
		if match(r) {
			n++
		}
	}
	return n
}

// gotPRs takes wai-waycarbon's prs.mine, the whole state each time, and flashes what changed since
// the last one; the first only says once that PRs wait for a fix, without a flash or a note, so a
// restart does not shout about old PRs. A PR's line opens the first PR it is about, and leaves
// when that PR leaves its state.
func (s *server) gotPRs(list []struct{ URL, Reason string }) {
	prs := map[string]string{}
	first := s.prs == nil
	fix, approved, waiting := "", "", ""
	for _, p := range list {
		prs[p.URL] = p.Reason
		if waiting == "" && attention(p.Reason) {
			waiting = p.URL
		}
		if !first && s.prs[p.URL] != p.Reason {
			if fix == "" && attention(p.Reason) {
				fix = p.URL
			}
			if approved == "" && p.Reason == "approved" {
				approved = p.URL
			}
		}
	}
	s.prs = prs
	s.talk.drop(func(l line) bool {
		switch l.Kind {
		case "pr_fix":
			return !attention(prs[l.URL])
		case "pr_approved":
			return prs[l.URL] != "approved"
		}
		return false
	})
	switch {
	case first && waiting != "":
		s.sayURL("pr_fix", waiting)
	case fix != "":
		s.react("alert")
		s.sayURL("pr_fix", fix)
		s.note("a PR needs a fix")
	case approved != "":
		s.react("happy")
		s.sayURL("pr_approved", approved)
		s.note("a PR got approved")
	}
}

func (s *server) menu() node {
	var items []node
	if len(s.st.Past) > 0 {
		items = append(items, node{"id": "switch", "label": "Switch pet"})
	}
	items = append(items, node{"id": "card", "label": "Open card"})
	if s.st.Eggs > 0 {
		items = append(items, s.hatchItem(fmt.Sprintf("Hatch an egg (%d)", s.st.Eggs)))
	}
	return node{"type": "menu", "items": items}
}

// hatchItem asks first when a pet would move out.
func (s *server) hatchItem(label string) node {
	item := node{"id": "hatch", "label": label}
	if p := s.st.Pet; p != nil {
		item["confirm"] = node{"title": "Hatch a new egg?", "text": p.Name + " goes to your pets. You can switch back any time.", "confirm_label": "Hatch"}
	}
	return item
}

// artMood maps a mood to the art the sprites know.
func artMood(mood string) string {
	switch mood {
	case "working":
		return "idle"
	case "surprise":
		return "happy"
	case "alert", "error":
		return "talk"
	case "sleeping":
		return "sleep"
	}
	return mood
}

func (s *server) dockTree(now time.Time) node {
	mood := s.mood(now)
	form, shiny, title := Form{ID: "ovo"}, false, "Egg"
	if p := s.st.Pet; p != nil {
		form, shiny, title = formOf(p), p.Shiny, p.Title()
	}
	art := artMood(mood)
	if mood == "idle" && s.talk.talking(now) {
		art = "talk"
	}
	f := s.frame / 2
	bob := f % 2
	switch {
	case s.moved || mood == "working":
		bob = s.frame % 2
	case art == "sleep" || art == "egg":
		bob = 0
	}
	g := sprite(form.ID, art, f, shiny, bob)
	q := pen{&g, 2, 0}
	if mood == "working" {
		q.glyph(27, 6, []string{[]string{"#....", "#.#..", "#.#.#"}[f%3]})
	}
	if mood == "alert" || mood == "error" {
		q.glyph(30, 1, []string{"##", "##", "##", "..", "##"})
	}
	kids := []node{
		{"type": "row", "children": []node{{"type": "text", "text": title}, {"type": "spacer"}, s.menu()}},
		{"type": "pixels", "id": "pet", "scale": 2, "rows": stage(g, s.walk.x, s.walk.dir < 0 && mood == "idle")},
	}
	if c := s.talk.cur; c != nil {
		bubble := node{"type": "bubble", "id": c.ID, "text": c.Text, "sticky": c.Sticky}
		if c.URL != "" {
			bubble["url"] = c.URL
		}
		switch c.Prio {
		case 3:
			bubble["tone"] = "warning"
		case 2:
			bubble["tone"] = "info"
		}
		kids = append([]node{bubble}, kids...)
	}
	return node{"type": "column", "children": kids}
}

func (s *server) cardTree(now time.Time) node {
	text := func(t string, muted bool) node { return node{"type": "text", "text": t, "muted": muted} }
	kv := func(pairs ...string) node {
		var items []node
		for i := 0; i+1 < len(pairs); i += 2 {
			items = append(items, node{"key": pairs[i], "value": pairs[i+1]})
		}
		return node{"type": "kv", "items": items}
	}
	hatch := node{"type": "button", "id": "hatch", "label": "Hatch an egg", "disabled": s.st.Eggs == 0}
	if item := s.hatchItem(""); item["confirm"] != nil {
		hatch["confirm"] = item["confirm"]
	}
	p := s.st.Pet
	if p == nil {
		return node{"type": "column", "children": []node{
			pixels(sprite("ovo", "idle", 0, false, 0), 3, ""),
			text("An egg. Hatch it to meet your pet: it may be common, or very rare.", true),
			hatch,
		}}
	}
	form := formOf(p)
	r := rarities[lineByID(p.Species).Rarity]
	head := []node{{"type": "text", "text": p.Name}, {"type": "badge", "text": r.name, "tone": r.tone}}
	if p.Shiny {
		head = append(head, node{"type": "badge", "text": "✦ Shiny", "tone": "warning"})
	}
	lv := level(p.XP)
	next := xpFor(lv + 1)
	toEgg := turnsPerEgg - s.st.Turns%turnsPerEgg
	eggs := fmt.Sprintf("%d (next in %d turns)", s.st.Eggs, toEgg)
	if s.st.Eggs >= maxEggs {
		eggs = fmt.Sprintf("%d (full)", s.st.Eggs)
	}
	var stats []string
	for i, n := range statNames {
		stats = append(stats, n, fmt.Sprintf("%s %d", strings.Repeat("●", p.Stats[i])+strings.Repeat("○", 10-p.Stats[i]), p.Stats[i]))
	}
	var dexRows []node
	seen, no := 0, 0
	for _, l := range dex {
		r := rarities[l.Rarity]
		for _, f := range l.Forms {
			no++
			name := fmt.Sprintf("#%03d ???", no)
			if shiny, ok := s.st.Seen[f.ID]; ok {
				seen++
				name = fmt.Sprintf("#%03d %s", no, f.Name)
				if shiny {
					name += " ✦"
				}
			}
			dexRows = append(dexRows, node{"cells": []any{name, node{"type": "badge", "text": r.name, "tone": r.tone}}})
		}
	}
	var pastRows []node
	for _, q := range s.st.Past {
		pastRows = append(pastRows, node{"cells": []any{q.Title(), formOf(&q).Name, strconv.Itoa(level(q.XP)),
			node{"type": "button", "id": "use-" + strconv.FormatInt(q.Born.UnixNano(), 10), "label": "Use"}}})
	}
	mems := s.st.sortedMemories()
	memKids := []node{text("Nothing yet. It learns while it sleeps, or ask @"+mentionName(p)+" to remember something.", true)}
	if len(mems) > 0 {
		var rows []node
		for _, m := range mems {
			id := strconv.Itoa(m.ID)
			pin := map[bool]string{true: "Unpin", false: "Pin"}[m.Pinned]
			rows = append(rows, node{"cells": []any{m.Text, strconv.Itoa(m.Uses),
				node{"type": "button", "id": "mem-pin-" + id, "label": pin},
				node{"type": "button", "id": "mem-del-" + id, "label": "Forget",
					"confirm": node{"title": "Forget this?", "text": m.Text, "confirm_label": "Forget"}}}})
		}
		memKids = []node{{"type": "table", "columns": []node{{"title": "Memory"}, {"title": "Used", "width": 48},
			{"title": "", "width": 64}, {"title": "", "width": 64}}, "rows": rows}}
	}
	todo := s.st.pending()
	todoKids := []node{text("Nothing pending. It looks in your Teams while you work.", true)}
	if len(todo) > 0 {
		today := now.Format("2006-01-02")
		var rows []node
		for _, c := range todo {
			id := strconv.Itoa(c.ID)
			due := "—"
			if c.Due < today && c.Due != "" {
				due = "late"
			} else if c.Due == today {
				due = "today"
			} else if d, err := time.Parse("2006-01-02", c.Due); err == nil {
				due = d.Format("Jan 2")
			}
			what, yes, no := c.What, node{"type": "button", "id": "todo-done-" + id, "label": "Done"},
				node{"type": "button", "id": "todo-drop-" + id, "label": "Not it",
					"confirm": node{"title": "Drop this?", "text": c.What, "confirm_label": "Drop"}}
			if c.State == "asking" {
				what += " — looks done: " + c.Evidence.Text
				yes["label"], no = "Yes, done", node{"type": "button", "id": "todo-not_yet-" + id, "label": "Not yet"}
			}
			rows = append(rows, node{"cells": []any{what, c.Who, due, yes, no}})
		}
		todoKids = []node{{"type": "table", "columns": []node{{"title": "Pending"}, {"title": "Who", "width": 90},
			{"title": "Due", "width": 56}, {"title": "", "width": 80}, {"title": "", "width": 64}}, "rows": rows}}
	}
	born := fmt.Sprintf("%s · born %s", form.Name, p.Born.Local().Format("Jan 2"))
	if nf, ok := nextForm(p); ok {
		born += fmt.Sprintf(" · evolves at Lv %d", nf.Level)
	}
	kids := []node{
		pixels(sprite(form.ID, "idle", 0, p.Shiny, 0), 3, ""),
		{"type": "row", "children": head},
		text(born, true),
		kv("Level", fmt.Sprintf("%d (%d/%d xp)", lv, p.XP, next),
			"Eggs", eggs),
		{"type": "progress", "value": float64(p.XP-xpFor(lv)) / float64(next-xpFor(lv))},
		{"type": "row", "children": []node{hatch}},
		{"type": "section", "id": "s-todo", "title": "Pending", "badge": strconv.Itoa(len(todo)), "children": todoKids},
		s.fixSection(),
		{"type": "section", "id": "s-stats", "title": "Stats", "children": []node{kv(stats...)}},
		{"type": "section", "id": "s-mem", "title": "Memories", "open": false, "badge": strconv.Itoa(len(mems)), "children": memKids},
		{"type": "section", "id": "s-name", "title": "Name", "open": false, "children": []node{
			{"type": "row", "children": []node{
				{"type": "input", "id": "name", "placeholder": "New name"},
				{"type": "button", "id": "rename", "label": "Rename"},
			}},
		}},
		{"type": "section", "id": "s-dex", "title": "Collection", "badge": fmt.Sprintf("%d/%d", seen, no), "children": []node{
			{"type": "table", "columns": []node{{"title": "Form"}, {"title": "Rarity", "width": 110}}, "rows": dexRows},
		}},
	}
	if len(pastRows) > 0 {
		kids = append(kids, node{"type": "section", "id": "s-past", "title": "Your pets", "badge": strconv.Itoa(len(pastRows)), "children": []node{
			{"type": "table", "columns": []node{{"title": "Pet"}, {"title": "Form"}, {"title": "Lv", "width": 40}, {"title": "", "width": 64}}, "rows": pastRows},
		}})
	}
	return node{"type": "column", "children": kids}
}

// render sends each panel whose tree changed.
func (s *server) render() {
	if !s.ready {
		return
	}
	now := s.now()
	needs := false
	for _, state := range s.states {
		needs = needs || state == "needs_you"
	}
	if !needs {
		s.talk.drop(func(l line) bool { return l.Kind == "needs_you" })
	}
	s.talk.expire(now)
	asleep := now.Sub(s.lastEvent) > sleepGap
	wasAsleep := s.asleep
	s.asleep = asleep
	if wasAsleep && !asleep {
		s.say("wake")
	}
	if asleep && !wasAsleep {
		s.fallAsleep(now)
	}
	s.talk.next(now)
	s.syncMention()
	for _, p := range []struct {
		id   string
		tree node
	}{{petPanel, s.dockTree(now)}, {cardPanel, s.cardTree(now)}} {
		b, _ := json.Marshal(p.tree)
		if s.sent[p.id] == string(b) {
			continue
		}
		s.sent[p.id] = string(b)
		s.call("panel/render", node{"panel": p.id, "tree": json.RawMessage(b)})
	}
}

// tick advances the animation, and the walk while the pet is idle.
func (s *server) tick() {
	s.frame++
	s.moved = s.st.Pet != nil && s.mood(s.now()) == "idle" && s.walk.step(s.rng)
	s.ticks++
	s.maybeGenerate(s.now())
	s.maybeRound(s.now())
	s.retryShow()
	if s.ticks%listEvery == 0 && (len(s.states) > 0 || s.st.fixing() != nil) {
		s.request("sessions/list", nil, pendingCall{})
	}
	s.render()
}

func (s *server) act(action string, values map[string]any) {
	now := s.now()
	p := s.st.Pet
	switch action {
	case "card", "switch", "pet": // "pet": a click on the dock's stage
		s.call("panel/open", node{"panel": cardPanel})
	case "hatch":
		if s.st.Eggs > 0 {
			p := s.st.Hatch(s.rng, now)
			s.note(fmt.Sprintf("hatched %s, a %s %s", p.Name, strings.ToLower(rarities[lineByID(p.Species).Rarity].name), formOf(p).Name))
			s.react("surprise")
			s.say("hatch")
		}
	case "rename":
		name, _ := values["name"].(string)
		if name = strings.TrimSpace(name); p != nil && name != "" {
			if r := []rune(name); len(r) > 10 {
				name = string(r[:10])
			}
			p.Name = name
		}
	default:
		if id, ok := strings.CutPrefix(action, "mem-pin-"); ok {
			if n, err := strconv.Atoi(id); err == nil {
				if i := s.st.memoryAt(n); i >= 0 {
					s.st.pin(n, !s.st.Memories[i].Pinned)
				}
			}
		} else if id, ok := strings.CutPrefix(action, "mem-del-"); ok {
			if n, err := strconv.Atoi(id); err == nil {
				s.st.forget(n)
			}
		} else if rest, ok := strings.CutPrefix(action, "todo-"); ok {
			if i := strings.LastIndex(rest, "-"); i > 0 {
				if n, err := strconv.Atoi(rest[i+1:]); err == nil {
					s.resolveCommitment(n, rest[:i])
				}
			}
		} else if url, ok := strings.CutPrefix(action, "fix-cancel-"); ok {
			s.cancelFix(url)
		} else if url, ok := strings.CutPrefix(action, "fix-start-"); ok {
			if err := s.startFix(url); err != nil {
				s.talk.say(line{Kind: "fix_refused", Text: err.Error(), Prio: 2}, now, s.asleep)
			}
		} else if url, ok := strings.CutPrefix(action, "fix-show-"); ok {
			if f := s.st.fixOf(url); f != nil && f.Session != "" {
				s.request("sessions/show", node{"agent": f.Agent, "session": f.Session}, pendingCall{fix: url})
			}
		} else if id, ok := strings.CutPrefix(action, "use-"); ok {
			if born, err := strconv.ParseInt(id, 10, 64); err == nil && s.st.Use(born, now) {
				s.note("switched to " + s.st.Pet.Name)
				s.react("surprise")
				s.say("hatch")
			}
		}
	}
	s.save()
}

func (s *server) handle(m message) {
	switch m.Method {
	case "initialize":
		var p struct {
			DataDir string `json:"data_dir"`
		}
		json.Unmarshal(m.Params, &p)
		s.write(node{"jsonrpc": "2.0", "id": m.ID, "result": node{}})
		dir := p.DataDir
		if dir == "" {
			dir = os.Getenv("WAI_EXT_DATA")
		}
		if dir == "" {
			dir, _ = os.Getwd()
		}
		s.path = filepath.Join(dir, stateFile)
		if s.bridge != nil {
			if _, err := listen(dir, os.Getenv("WAI_EXT_INSTANCE"), s.bridge); err != nil {
				fmt.Fprintf(os.Stderr, "wai-familiar: bridge: %v\n", err)
			}
		}
		if s.claude != "" {
			s.run = claudeRunner(s.claude, dir, model)
			s.dream = claudeRunner(s.claude, dir, dreamModel)
			s.round = roundRunner(s.claude, dir)
		}
		migrate(dir)
		s.load()
		s.lastEvent = s.now()
		s.ready = true
		s.request("sessions/list", nil, pendingCall{})
		s.render()
	case "panel/action":
		var p struct {
			Action string         `json:"action_id"`
			Values map[string]any `json:"values"`
		}
		json.Unmarshal(m.Params, &p)
		s.write(node{"jsonrpc": "2.0", "id": m.ID, "result": nil})
		if _, ok := p.Values["bubble"]; ok && strings.HasPrefix(p.Action, "say-") {
			if p.Values["bubble"] == "click" {
				s.clicked(p.Action)
			}
			s.talk.done(p.Action, s.now())
			s.render()
			return
		}
		s.lastEvent = s.now()
		s.act(p.Action, p.Values)
		s.render()
	case "event/session_state":
		var p struct {
			Agent, Session, State *string
		}
		json.Unmarshal(m.Params, &p)
		if p.State != nil {
			s.ownedState(p.Agent, p.Session, *p.State)
		}
		if s.chat.own(p.Agent, p.Session) || s.ownedPtr(p.Agent, p.Session) != nil && !s.fixOwn(p.Agent, p.Session) {
			return
		}
		if s.fixOwn(p.Agent, p.Session) {
			s.fixState(p.State)
			s.render()
			return
		}
		if k := key(p.Agent, p.Session); k != "" && p.State != nil {
			prev := s.states[k]
			s.states[k] = *p.State
			switch {
			case *p.State == prev:
			case *p.State == "needs_you":
				s.say("needs_you")
			case *p.State == "error" && k == s.focused:
				s.say("error")
			}
		}
		s.lastEvent = s.now()
		s.render()
	case "event/turn_ended":
		var p struct {
			Agent, Session *string
			Reason         string
		}
		json.Unmarshal(m.Params, &p)
		s.ownedEnded(p.Agent, p.Session)
		if s.chat.own(p.Agent, p.Session) {
			s.chatTurnEnded(p.Reason)
			s.render()
			return
		}
		if s.fixOwn(p.Agent, p.Session) {
			s.fixTurnEnded(p.Reason)
			s.render()
			return
		}
		levelUp, evolved, egg := s.st.TurnEnded(p.Reason)
		if evolved {
			s.note("evolved into " + formOf(s.st.Pet).Name)
		}
		if levelUp {
			s.note(fmt.Sprintf("reached level %d", level(s.st.Pet.XP)))
		}
		if egg {
			s.note("found an egg")
		}
		switch {
		case evolved:
			s.react("happy")
			s.say("evolve")
		case levelUp:
			s.react("happy")
			s.say("level_up")
		case egg:
			s.react("surprise")
			s.say("egg")
		case s.st.Pet != nil && p.Reason == "end_turn":
			s.react("happy")
			s.say("turn_done")
		}
		s.save()
		s.lastEvent = s.now()
		s.render()
	case "event/session_focused":
		var p struct{ Agent, Session *string }
		json.Unmarshal(m.Params, &p)
		s.focused = key(p.Agent, p.Session)
		s.talk.unfocus()
		s.lastEvent = s.now()
		s.render()
	case "event/ext":
		var p struct {
			Source, Name string
			Data         struct {
				PRs []struct{ URL, Reason string }
			}
		}
		if json.Unmarshal(m.Params, &p) != nil || p.Source != "wai-waycarbon" || p.Name != "prs.mine" {
			return
		}
		s.gotPRs(p.Data.PRs)
		s.render()
	case "mention/message":
		var p struct{ Text string }
		json.Unmarshal(m.Params, &p)
		s.write(node{"jsonrpc": "2.0", "id": m.ID, "result": nil})
		s.chatMessage(p.Text)
		s.render()
	case "event/permission_requested", "event/question_requested":
		var p struct {
			Agent, Session *string
			Request, Title string
			Message        string
		}
		json.Unmarshal(m.Params, &p)
		if s.ownedNeeds(p.Agent, p.Session, p.Request, cmp.Or(p.Title, p.Message)) {
			s.render()
		}
		if s.chat.own(p.Agent, p.Session) {
			s.chatNeeds(p.Request, cmp.Or(p.Title, p.Message))
			s.render()
		}
	case "event/permission_resolved", "event/question_resolved":
		var p struct {
			Agent, Session *string
			Request        string
		}
		json.Unmarshal(m.Params, &p)
		if s.ownedResolved(p.Agent, p.Session, p.Request) {
			s.render()
		}
		if s.chat.own(p.Agent, p.Session) {
			s.chatResolved(p.Request)
			s.render()
		}
	case "":
		var id int
		json.Unmarshal(m.ID, &id)
		call, ok := s.pending[id]
		if !ok {
			return
		}
		delete(s.pending, id)
		if call.reply != nil {
			s.ownedBridged(call, m)
			call.reply <- bridgedAnswer(m)
			return
		}
		s.answered(call, m)
		s.render()
	default:
		if m.ID != nil {
			s.write(node{"jsonrpc": "2.0", "id": m.ID, "error": node{"code": -32601, "message": "Method not found"}})
		}
	}
}

// serve handles wai's messages and the animation frames on one goroutine, until stdin closes.
func serve(s *server, in io.Reader, frames <-chan time.Time) {
	msgs := make(chan message)
	go func() {
		defer close(msgs)
		r := bufio.NewReaderSize(in, 1<<20)
		for {
			line, err := r.ReadBytes('\n')
			var m message
			if len(line) > 0 && json.Unmarshal(line, &m) == nil {
				msgs <- m
			}
			if err != nil {
				return
			}
		}
	}()
	for {
		select {
		case m, ok := <-msgs:
			if !ok {
				return
			}
			s.handle(m)
		case <-frames:
			s.tick()
		case p := <-s.gen:
			s.gotPools(p, s.now())
		case d := <-s.dreamt:
			s.gotDream(d, s.now())
		case r := <-s.rounds:
			s.gotRound(r, s.now())
		case b := <-s.bridge:
			s.bridged(b)
		}
	}
}

func main() {
	if len(os.Args) > 1 && os.Args[1] == "mcp" {
		dir, instance := os.Getenv("WAI_EXT_DATA"), os.Getenv("WAI_EXT_INSTANCE")
		runMCP(os.Stdin, os.Stdout, func(tool string, args json.RawMessage) (json.RawMessage, error) {
			return callPet(dir, instance, tool, args)
		})
		return
	}
	s := newServer(os.Stdout, time.Now, rand.New(rand.NewPCG(uint64(time.Now().UnixNano()), 0)))
	s.claude = findClaude()
	s.bridge = make(chan bridgeCall)
	serve(s, os.Stdin, time.NewTicker(frameEvery).C)
}
