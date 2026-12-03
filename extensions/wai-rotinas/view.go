package main

import (
	"fmt"
	"path/filepath"
	"strings"
	"time"
)

func tone(status string) string {
	switch {
	case status == "OK":
		return "success"
	case strings.HasPrefix(status, "Failed"):
		return "danger"
	case status == "Timed out", strings.HasPrefix(status, "Refused"):
		return "warning"
	case status == "Running":
		return "info"
	}
	return "neutral"
}

// failed counts the routines whose last run did not end well.
func (s *server) failed() int {
	n := 0
	for _, r := range s.routines {
		if t := tone(strings.SplitN(s.state[r.Name].Status, ": ", 2)[0]); t == "danger" || t == "warning" {
			n++
		}
	}
	return n
}

func (s *server) find(name string) (Routine, bool) {
	for _, r := range s.routines {
		if r.Name == name {
			return r, true
		}
	}
	return Routine{}, false
}

func schedule(r Routine) string {
	if r.Every > 0 {
		return "Every " + fmtEvery(r.Every)
	}
	return fmt.Sprintf("Every day at %02d:%02d", r.At/60, r.At%60)
}

func stamp(t time.Time) string { return t.Local().Format("Jan 2 15:04") }

// status is what a routine's row says now: Running, Queued, its last result, or Never run.
func (s *server) status(r Routine) (label, why string) {
	rec, ran := s.state[r.Name]
	label, why, _ = strings.Cut(rec.Status, ": ")
	switch {
	case s.running == r.Name:
		return "Running", ""
	case s.queued[r.Name]:
		return "Queued", ""
	case !ran:
		return "Never run", ""
	}
	return label, why
}

func (s *server) next(r Routine) string {
	if due := s.due(r); due.After(time.Now()) {
		return stamp(due)
	}
	return "now"
}

// tree is the wide panel: the list, the selected routine's detail and, while editing, the form.
// Under s.mu.
func (s *server) tree() node {
	text := func(t string, muted bool) node { return node{"type": "text", "text": t, "muted": muted} }
	reload := node{"type": "button", "id": "reload", "label": "Reload", "icon": "refresh-cw"}
	head := node{"type": "row", "children": []node{
		{"type": "text", "text": "Routines", "style": "heading"}, {"type": "spacer"},
		{"type": "button", "id": "new", "label": "New", "icon": "plus"}}}

	list := []node{head}
	switch {
	case s.problem != "":
		list = append(list, node{"type": "alert", "tone": "warning", "text": s.problem}, reload)
	case len(s.routines) == 0:
		hint := "No routines. Add one with New, or in " + filepath.Join(s.dir, configFile) + " (see the wai-rotinas README), then Reload."
		list = append(list, text(hint, true), reload)
	default:
		rows := make([]node, 0, len(s.routines))
		for _, r := range s.routines {
			label, _ := s.status(r)
			rows = append(rows, node{"id": "sel:" + r.Name, "selected": r.Name == s.selected, "cells": []any{
				node{"type": "text", "text": r.Name},
				node{"type": "badge", "text": label, "tone": tone(label)},
				node{"type": "button", "id": "run:" + r.Name, "label": "Run now", "icon": "play", "icon_only": true}}})
		}
		list = append(list,
			node{"type": "table", "columns": []node{{"title": "Routine"}, {"title": "Status", "width": 110}, {"title": "", "width": 40}}, "rows": rows},
			text(fmt.Sprintf("%d routines from %s. One runs at a time.", len(s.routines), configFile), true),
			reload)
	}
	panes := []node{{"type": "column", "width": 340, "children": list}}
	if r, ok := s.find(s.selected); ok && s.problem == "" {
		panes = append(panes, node{"type": "column", "children": s.detail(r)})
	} else {
		panes = append(panes, node{"type": "column", "children": []node{text("Select a routine to see its last run and history.", true)}})
	}
	if s.mode != "" {
		panes = append(panes, node{"type": "column", "width": 380, "children": s.formTree()})
	}
	return node{"type": "column", "children": []node{{"type": "row", "fill": true, "children": panes}}}
}

func (s *server) detail(r Routine) []node {
	rec := s.state[r.Name]
	label, why := s.status(r)
	kids := []node{
		{"type": "row", "children": []node{
			{"type": "text", "text": r.Name, "style": "heading"},
			{"type": "badge", "text": label, "tone": tone(label)},
			{"type": "spacer"},
			{"type": "button", "id": "run-sel", "label": "Run now", "icon": "play"},
			{"type": "button", "id": "edit", "label": "Edit", "icon": "pencil"},
			{"type": "button", "id": "delete", "label": "Delete", "icon": "trash-2", "style": "danger",
				"confirm": node{"title": "Delete " + r.Name + "?", "text": "It leaves " + configFile + "; the old file is kept as " + configFile + ".bak.", "confirm_label": "Delete"}}}}}
	if s.formErr != "" && s.mode == "" {
		kids = append(kids, node{"type": "alert", "tone": "danger", "text": s.formErr})
	}
	if why != "" {
		at := "danger"
		if tone(label) == "warning" {
			at = "warning"
		}
		kids = append(kids, node{"type": "alert", "tone": at, "text": why})
	}
	lastRun := "Never"
	if !rec.LastRun.IsZero() {
		lastRun = stamp(rec.LastRun)
	}
	next := s.next(r)
	if s.running == r.Name || s.queued[r.Name] {
		next = "after this run"
	}
	kids = append(kids,
		node{"type": "text", "text": "Routine", "style": "strong"},
		node{"type": "kv", "items": []node{
			{"key": "Runs", "value": schedule(r)},
			{"key": "Script", "value": r.Script},
			{"key": "Last run", "value": lastRun},
			{"key": "Next run", "value": next},
			{"key": "Time limit", "value": span(runTimeout.Milliseconds())}}},
		node{"type": "text", "text": "Output", "style": "strong"})
	if out := loadOutput(s.dir, r.Name); out != "" {
		kids = append(kids, node{"type": "log", "text": out, "follow": false})
	} else {
		kids = append(kids, node{"type": "text", "text": "No output from the last run.", "muted": true})
	}
	kids = append(kids, node{"type": "text", "text": "Runs", "style": "strong"})
	if len(rec.Runs) == 0 {
		return append(kids, node{"type": "text", "text": "No runs recorded yet.", "muted": true})
	}
	rows := make([]node, 0, len(rec.Runs))
	for _, run := range rec.Runs {
		st, _, _ := strings.Cut(run.Status, ": ")
		rows = append(rows, node{"cells": []any{stamp(run.Start), span(run.Ms), node{"type": "badge", "text": st, "tone": tone(st)}}})
	}
	return append(kids, node{"type": "table", "columns": []node{{"title": "Started"}, {"title": "Took"}, {"title": "Result", "width": 110}}, "rows": rows})
}

// formTree is the edit form: the fields, the safety checks as they stand now, the file it would
// write, and Save. Under s.mu.
func (s *server) formTree() []node {
	title, self := "Edit routine", s.selected
	if s.mode == "new" {
		title, self = "New routine", ""
	}
	help := "A Go duration of 1m or longer, like 90m or 6h."
	if s.form.kind == kindAt {
		help = "A time of day as HH:MM, like 09:30."
	}
	kids := []node{
		{"type": "row", "children": []node{
			{"type": "text", "text": title, "style": "heading"}, {"type": "spacer"},
			{"type": "text", "text": "Writes " + configFile, "muted": true}}},
		{"type": "text", "text": "Name", "style": "label"},
		{"type": "input", "id": "f-name", "placeholder": "Name", "value": s.form.name, "submit": true},
		{"type": "text", "text": "Script, an absolute path", "style": "label"},
		{"type": "path", "id": "f-script", "pick": "file", "placeholder": "/Users/you/bin/script", "value": s.form.script},
		{"type": "text", "text": "Schedule", "style": "label"},
		{"type": "select", "id": "f-kind", "options": []string{kindEvery, kindAt}, "value": s.form.kind, "segmented": true},
		{"type": "input", "id": "f-when", "placeholder": "1h", "value": s.form.when, "submit": true},
		{"type": "text", "text": help, "muted": true},
		{"type": "text", "text": "Safety checks", "style": "strong"},
	}
	r, checks, warn := s.form.validate(s.routines, self)
	for _, c := range checks {
		icon, tn := "circle-check", "success"
		if !c.ok {
			icon, tn = "circle-x", "danger"
		}
		kids = append(kids, node{"type": "row", "children": []node{
			{"type": "icon", "name": icon, "tone": tn}, {"type": "text", "text": c.text}}})
	}
	if warn != "" {
		kids = append(kids, node{"type": "alert", "tone": "warning", "text": warn})
	}
	if s.formErr != "" {
		kids = append(kids, node{"type": "alert", "tone": "danger", "text": s.formErr})
	}
	if r.Name != "" {
		kids = append(kids, node{"type": "text", "text": configFile, "style": "strong"},
			node{"type": "log", "text": formatConfig(s.with(r, self)), "follow": false})
	}
	kids = append(kids, node{"type": "row", "children": []node{
		{"type": "button", "id": "save", "label": "Save routine", "style": "primary", "disabled": r.Name == ""},
		{"type": "button", "id": "cancel", "label": "Cancel"}}})
	return kids
}

// with is the routines as saving r in place of `self` (or at the end, for a new one) leaves them.
func (s *server) with(r Routine, self string) []Routine {
	out := make([]Routine, 0, len(s.routines)+1)
	done := false
	for _, o := range s.routines {
		if o.Name == self && self != "" {
			out, done = append(out, r), true
			continue
		}
		out = append(out, o)
	}
	if !done {
		out = append(out, r)
	}
	return out
}
