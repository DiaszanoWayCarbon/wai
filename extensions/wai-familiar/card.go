package main

import (
	"fmt"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"
)

func text(t string, muted bool) node { return node{"type": "text", "text": t, "muted": muted} }

func button(id, label string) node { return node{"type": "button", "id": id, "label": label} }

func kv(pairs ...string) node {
	var items []node
	for i := 0; i+1 < len(pairs); i += 2 {
		items = append(items, node{"key": pairs[i], "value": pairs[i+1]})
	}
	return node{"type": "kv", "items": items}
}

func titled(id, title, badge string, kids ...node) node {
	n := node{"type": "column", "id": id, "title": title, "children": kids}
	if badge != "" {
		n["badge"] = badge
	}
	return n
}

// item is one line of a card list: a title, an optional muted line, then its actions.
func item(title, sub string, actions ...node) node {
	kids := []node{{"type": "text", "text": title, "style": "strong"}}
	if sub != "" {
		kids = append(kids, text(sub, true))
	}
	return node{"type": "column", "children": append(kids, node{"type": "row", "children": actions})}
}

func link(url string) node { return node{"type": "link", "text": "Open", "url": url} }

// sinceToday is n when day is today, else 0: a count from another day reads 0.
func sinceToday(day string, n int, now time.Time) int {
	if day != now.Format("2006-01-02") {
		return 0
	}
	return n
}

func (s *server) isAsleep(now time.Time) bool { return now.Sub(s.lastEvent) > sleepGap }

func (s *server) status(now time.Time) string {
	if s.isAsleep(now) {
		return "Asleep since " + s.lastEvent.Add(sleepGap).Format("15:04")
	}
	for _, o := range s.st.Owned {
		if o.State == "working" {
			return "Working · " + o.Title
		}
	}
	if s.chat.busy {
		return "Working · answering you"
	}
	return "Idle"
}

func (s *server) headTree() node {
	p := s.st.Pet
	if p == nil {
		return node{"type": "column", "id": "head", "children": []node{{"type": "row", "children": []node{
			pixels(sprite("ovo", "idle", 0, false, 0), "ovo", 2, ""), text("Hatching…", true)}}}}
	}
	form := formOf(p)
	r := rarities[lineByID(p.Species).Rarity]
	name := []node{{"type": "text", "text": p.Name, "style": "strong"}, {"type": "badge", "text": r.name, "tone": r.tone}}
	if p.Shiny {
		name = append(name, node{"type": "badge", "text": "✦ Shiny", "tone": "warning"})
	}
	lv := level(p.XP)
	from, to := xpFor(lv), xpFor(lv+1)
	sub := fmt.Sprintf("%s · Lv %d", form.Name, lv)
	if _, ok := nextForm(p); !ok {
		sub += " · final form"
	}
	return node{"type": "column", "id": "head", "children": []node{{"type": "row", "children": []node{
		pixels(sprite(form.ID, "idle", 0, p.Shiny, 0), form.ID, 2, ""),
		{"type": "column", "children": []node{
			{"type": "row", "children": name},
			text(sub, true),
			{"type": "progress", "value": float64(p.XP-from) / float64(to-from)},
			text(fmt.Sprintf("%d / %d XP to Lv %d", p.XP-from, to-from, lv+1), true),
		}},
	}}}}
}

// dueLabel is a commitment's due day as the card shows it: late, today or a short date.
func dueLabel(due string, now time.Time) string {
	today := now.Format("2006-01-02")
	switch d, err := time.Parse("2006-01-02", due); {
	case due == "":
		return ""
	case due < today:
		return "late"
	case due == today:
		return "today"
	case err == nil:
		return d.Format("Jan 2")
	}
	return due
}

func (s *server) needsTree(now time.Time) (node, int) {
	var items []node
	if s.st.fixing() == nil {
		var urls []string
		for url, reason := range s.prs {
			if attention(reason) {
				urls = append(urls, url)
			}
		}
		slices.Sort(urls)
		for _, url := range urls {
			start := button("fix-start-"+url, "Fix")
			start["style"], start["icon"] = "primary", "wrench"
			start["confirm"] = node{"title": "Fix this PR?", "text": "A background session fixes " + prName(url) + " and pushes to its branch. It never merges or deploys.", "confirm_label": "Fix"}
			items = append(items, item(prName(url), reasonLabels[s.prs[url]], start, link(url)))
		}
	}
	for _, c := range s.st.pending() {
		id := strconv.Itoa(c.ID)
		what, yes := c.What, button("todo-done-"+id, "Done")
		no := button("todo-drop-"+id, "Not it")
		no["confirm"] = node{"title": "Drop this?", "text": c.What, "confirm_label": "Drop"}
		if c.State == "asking" {
			what += " — looks done: " + c.Evidence.Text
			yes["label"], no = "Yes, done", button("todo-not_yet-"+id, "Not yet")
		}
		acts := []node{yes, no}
		if u := webLink(c.Link); u != "" {
			acts = append(acts, link(u))
		}
		items = append(items, item(what, strings.TrimSpace(c.Who+" "+dueLabel(c.Due, now)), acts...))
	}
	for _, o := range s.st.Owned {
		if o.Waiting != "" {
			items = append(items, item(o.Title, "waiting for you", button("owned-show-"+o.Session, "Show")))
		}
	}
	if len(items) == 0 {
		return nil, 0
	}
	return titled("needs", "Needs you", strconv.Itoa(len(items)), items...), len(items)
}

func (s *server) workingTree() node {
	var items []node
	for _, o := range s.st.Owned {
		if o.Kind == "task" && o.State == "working" && o.Waiting == "" {
			items = append(items, node{"type": "column", "children": []node{
				{"type": "row", "children": []node{{"type": "spinner"}, text(o.Title, false)}},
				button("owned-show-"+o.Session, "Show session")}})
		}
	}
	if f := s.st.fixing(); f != nil {
		acts := []node{}
		if f.Session != "" {
			acts = append(acts, button("fix-show-"+f.URL, "Open session"))
		}
		acts = append(acts, button("fix-cancel-"+f.URL, "Cancel"))
		items = append(items, node{"type": "column", "children": []node{
			{"type": "row", "children": []node{{"type": "spinner"}, text("Fixing "+prName(f.URL), false)}},
			{"type": "row", "children": acts}}})
	}
	if len(items) == 0 {
		return nil
	}
	return titled("working", "Working on", "", items...)
}

func (s *server) answerTree() node {
	l := s.chat.last
	if l.A == "" {
		return nil
	}
	return titled("answer", "Last answer", "", text(l.Q, true), node{"type": "markdown", "text": l.A}, button("chat-show", "Open session"))
}

func (s *server) nowTab(now time.Time, name string) ([]node, int) {
	var kids []node
	needs, n := s.needsTree(now)
	for _, k := range []node{needs, s.workingTree(), s.answerTree()} {
		if k != nil {
			kids = append(kids, k)
		}
	}
	if len(kids) == 0 {
		msg := "All clear. Ask " + name + " anything."
		switch {
		case s.st.Pet == nil:
			msg = "Hatch an egg to meet your familiar."
		case s.isAsleep(now):
			msg = name + " is asleep. Ask and it wakes up."
		}
		kids = append(kids, node{"type": "text", "id": "quiet", "text": msg, "muted": true})
	}
	st := &s.st
	kids = append(kids, node{"type": "text", "id": "today", "muted": true, "text": fmt.Sprintf("Today · Teams rounds %d/%d · fixes %d/%d · digests %d/%d",
		sinceToday(st.RoundDay, st.Rounds, now), maxRounds, sinceToday(st.FixDay, st.FixesToday, now), fixesADay, sinceToday(st.DreamDay, st.Dreams, now), maxDreams)})
	return kids, n
}

func (s *server) memoryTab(name string) ([]node, int) {
	mem := node{"type": "input", "id": "remember-" + strconv.Itoa(s.remembers), "placeholder": "Remember something…", "submit": true, "clear": true}
	kids := []node{mem}
	var pinned, learned []node
	mems := s.st.sortedMemories()
	for _, m := range mems {
		id := strconv.Itoa(m.ID)
		pin := map[bool]string{true: "Unpin", false: "Pin"}[m.Pinned]
		row := node{"type": "row", "children": []node{text(m.Text, false), {"type": "spacer"}, {"type": "menu", "items": []node{
			{"id": "mem-pin-" + id, "label": pin},
			{"id": "mem-del-" + id, "label": "Forget", "danger": true, "confirm": node{"title": "Forget this?", "text": m.Text, "confirm_label": "Forget"}},
		}}}}
		if m.Pinned {
			pinned = append(pinned, row)
		} else {
			learned = append(learned, row)
		}
	}
	if len(pinned) > 0 {
		kids = append(kids, titled("pinned", "Pinned · in every chat", "", pinned...))
	}
	if len(learned) > 0 {
		kids = append(kids, titled("learned", "Learned "+strconv.Itoa(len(learned)), "", learned...))
	}
	if len(mems) == 0 {
		hint := "Nothing yet. It learns while it sleeps, or ask it to remember something."
		if name != "" {
			hint = "Nothing yet. It learns while it sleeps, or ask @" + name + " to remember something."
		}
		kids = append(kids, text(hint, true))
	}
	return kids, len(mems)
}

func (s *server) creatureTab() []node {
	p := s.st.Pet
	var kids []node
	if p != nil {
		var forms []node
		lv := level(p.XP)
		cur := formOf(p)
		reachedNext := false
		cell := func(art node, name, sub string, current bool) node {
			t := text(name, !current)
			if current {
				t["style"] = "strong"
			}
			return node{"type": "column", "children": []node{art, t, text(sub, true)}}
		}
		for _, f := range lineByID(p.Species).Forms {
			switch {
			case f.ID == cur.ID:
				forms = append(forms, cell(thumb(f.ID, p.Shiny, true, 1), f.Name, fmt.Sprintf("Lv %d", lv), true))
			case f.Level <= lv:
				forms = append(forms, cell(thumb(f.ID, p.Shiny, true, 1), "✓ "+f.Name, "", false))
			case !reachedNext:
				reachedNext = true
				forms = append(forms, cell(thumb(f.ID, false, false, 1), f.Name, fmt.Sprintf("Lv %d", f.Level), false))
			}
		}
		var rows []string
		for i, n := range statNames {
			pips := min(max((p.Stats[i]+1)/2, 0), 5)
			hint := ends[i].low
			if p.Stats[i] > 5 {
				hint = ends[i].high
			}
			rows = append(rows, n, strings.Repeat("●", pips)+strings.Repeat("○", 5-pips)+" "+hint)
		}
		t := kv(rows...)
		t["id"] = "traits"
		kids = append(kids, node{"type": "row", "id": "evo", "children": forms}, t,
			node{"type": "row", "children": []node{
				{"type": "input", "id": "name", "placeholder": "New name"},
				button("rename", "Rename"),
			}})
	}
	eggs := fmt.Sprintf("Eggs: %d (next in %d turns)", s.st.Eggs, turnsPerEgg-s.st.Turns%turnsPerEgg)
	if s.st.Eggs >= maxEggs {
		eggs = fmt.Sprintf("Eggs: %d (full)", s.st.Eggs)
	}
	hatch := button("hatch", "Hatch an egg")
	hatch["disabled"] = s.st.Eggs == 0
	if it := s.hatchItem(""); it["confirm"] != nil {
		hatch["confirm"] = it["confirm"]
	}
	kids = append(kids, node{"type": "column", "id": "eggs", "children": []node{text(eggs, true), hatch}})

	var dexRows, thumbs []node
	seen, no := 0, 0
	for _, l := range dex {
		r := rarities[l.Rarity]
		for _, f := range l.Forms {
			no++
			name := fmt.Sprintf("#%03d ???", no)
			shiny, ok := s.st.Seen[f.ID]
			if ok {
				seen++
				name = fmt.Sprintf("#%03d %s", no, f.Name)
				if shiny {
					name += " ✦"
				}
			}
			thumbs = append(thumbs, thumb(f.ID, shiny, ok, 1))
			dexRows = append(dexRows, node{"cells": []any{name, node{"type": "badge", "text": r.name, "tone": r.tone}}})
		}
	}
	kids = append(kids, node{"type": "section", "id": "s-dex", "title": "Collection", "badge": fmt.Sprintf("%d/%d", seen, no), "children": []node{
		{"type": "row", "children": thumbs},
		{"type": "section", "id": "s-dex-list", "title": "All forms", "open": false, "children": []node{
			{"type": "table", "columns": []node{{"title": "Form"}, {"title": "Rarity", "width": 110}}, "rows": dexRows}}},
	}})
	var pastRows []node
	for _, q := range s.st.Past {
		pastRows = append(pastRows, node{"cells": []any{q.Title(), formOf(&q).Name, strconv.Itoa(level(q.XP)),
			node{"type": "button", "id": "use-" + strconv.FormatInt(q.Born.UnixNano(), 10), "label": "Use"}}})
	}
	if len(pastRows) > 0 {
		kids = append(kids, node{"type": "section", "id": "s-past", "title": "Past familiars", "open": false, "badge": strconv.Itoa(len(pastRows)), "children": []node{
			{"type": "table", "columns": []node{{"title": "Familiar"}, {"title": "Form"}, {"title": "Lv", "width": 40}, {"title": "", "width": 64}}, "rows": pastRows},
		}})
	}
	return kids
}

// cardTree is the Familiar's tab: its header, the ask box and the Now, Memory and Creature tabs.
func (s *server) cardTree(now time.Time) node {
	name := mentionName(s.st.Pet)
	kids := []node{s.headTree()}
	if s.st.Pet != nil {
		kids = append(kids,
			node{"type": "text", "id": "status", "text": s.status(now), "muted": true},
			node{"type": "input", "id": "ask-" + strconv.Itoa(s.asks), "placeholder": "Ask " + name + "…", "submit": true, "clear": true, "icon": "at-sign"})
	}
	nowKids, needs := s.nowTab(now, name)
	memKids, mems := s.memoryTab(name)
	nowTab := node{"id": "now", "title": "Now", "children": nowKids}
	if needs > 0 {
		nowTab["badge"] = strconv.Itoa(needs)
	}
	return node{"type": "column", "children": append(kids, node{"type": "tabs", "id": "tabs", "style": "segmented", "tabs": []node{
		nowTab,
		{"id": "memory", "title": "Memory", "badge": strconv.Itoa(mems), "children": memKids},
		{"id": "creature", "title": "Creature", "children": s.creatureTab()},
	}})}
}

var thumbCache sync.Map // "form/shiny/seen/scale" → its pixels node, drawn once

// thumb is a form's art at scale: in its colours when seen, else a silhouette.
func thumb(form string, shiny, seen bool, scale int) node {
	k := fmt.Sprint(form, shiny, seen, scale)
	if n, ok := thumbCache.Load(k); ok {
		return n.(node)
	}
	g := sprite(form, "idle", 0, shiny && seen, 0)
	n := silhouette(g, scale)
	if seen {
		n = pixels(g, form, scale, "")
	}
	thumbCache.Store(k, n)
	return n
}
