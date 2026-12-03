package main

import (
	"fmt"
	"net/url"
	"sort"
	"strings"

	"wai-escritorio/office"
)

type node = map[string]any

// view is everything the panels draw: the saved setup, the form state and the office as the
// server last told it.
type view struct {
	Setup   *Setup // saved setup; nil when there is none
	Editing bool   // the form is shown although a setup is saved
	Hidden  bool   // the user hid the form while there is no setup; Change setup brings it back
	Form    Setup  // what the form shows; its token is never drawn
	FormErr string
	Online  bool
	Reason  string // why it is offline; "" while connecting
	Rows    []string
	You     string
	People  map[string]office.Person
}

const (
	reasonToken     = "The server refused the team token"
	reasonElsewhere = "Signed in elsewhere"
	reasonFull      = "The office is full"
)

func reasonUnreachable(addr string) string { return "Cannot reach " + addr }

func (v view) showForm() bool { return (v.Setup == nil && !v.Hidden) || v.Editing }

func statusLabel(s office.Status) string {
	switch s {
	case office.StatusFocused:
		return "Focused"
	case office.StatusNeedsYou:
		return "Needs you"
	}
	return ""
}

func statusTone(s office.Status) string {
	if s == office.StatusNeedsYou {
		return "warning"
	}
	return "info"
}

// sheetID is the setup sheet's id: wai sends it as an action when the user hides the sheet.
const sheetID = "setup"

// avatarSwatches are the theme colours that stand for each avatar's shirt, in avatarNames order.
var avatarSwatches = [office.Avatars]string{"danger", "info", "ok", "warn", "plate-3", "plate-5", "plate-4", "plate-6"}

// setupSheet is the form, in a sheet. The saved token is never drawn: an empty one keeps it.
func setupSheet(form Setup, errMsg string, saved bool) node {
	avatar := form.Avatar
	if avatar < 0 || avatar >= office.Avatars {
		avatar = 0
	}
	title, tokenHint := "Join the office", "Team token"
	if saved {
		title, tokenHint = "Change setup", "Leave empty to keep the saved token"
	}
	options := make([]any, office.Avatars)
	for i, n := range avatarNames {
		options[i] = node{"label": n, "swatch": avatarSwatches[i]}
	}
	help := func(text string) node { return node{"type": "text", "text": text, "muted": true} }
	label := func(text string) node { return node{"type": "text", "text": text, "style": "strong"} }
	kids := []any{help("Your name and avatar are what the others see on the map.")}
	if errMsg != "" {
		kids = append(kids, node{"type": "alert", "tone": "danger", "text": errMsg})
	}
	kids = append(kids,
		label("Name"),
		node{"type": "input", "id": "name", "placeholder": "Your name", "value": form.Name},
		help("1 to 32 characters."),
		label("Server address"),
		node{"type": "input", "id": "server", "placeholder": "Server address (wss://…)", "value": form.Server},
		help("Use wss:// for anything that is not on this computer."),
		label("Team token"),
		node{"type": "input", "id": "token", "placeholder": tokenHint, "icon": "key-round"},
		help("The saved token is never shown again."),
		label("Avatar"),
		node{"type": "select", "id": "avatar", "options": options, "value": avatarNames[avatar]},
		node{"type": "alert", "tone": "info", "text": "Only your status, Focused or Needs you, leaves this Mac. No agent names, session ids or titles."},
		help("If it cannot connect, the panel says why: the server refused the team token, you signed in elsewhere, the office is full, or it cannot reach the address."),
	)
	return node{"type": "sheet", "id": sheetID, "title": title, "icon": "user", "width": 440, "children": kids,
		"actions": []any{node{"type": "button", "id": "save", "label": "Save and connect", "style": "primary"}}}
}

// withSheet is the panel's tree, with the setup sheet over it while the form is shown.
func (v view) withSheet(kids []any) node {
	if v.showForm() {
		kids = append(kids, setupSheet(v.Form, v.FormErr, v.Setup != nil))
	}
	return node{"type": "column", "children": kids}
}

func (v view) people() []office.Person {
	ps := make([]office.Person, 0, len(v.People))
	for _, p := range v.People {
		ps = append(ps, p)
	}
	sort.Slice(ps, func(i, j int) bool {
		a, b := strings.ToLower(ps[i].Name), strings.ToLower(ps[j].Name)
		if a != b {
			return a < b
		}
		return ps[i].ID < ps[j].ID
	})
	return ps
}

func (v view) offline() []any {
	if v.Setup == nil {
		return []any{
			node{"type": "text", "text": "Join the office to see who is around.", "muted": true},
			node{"type": "button", "id": "change", "label": "Set up", "style": "primary"},
		}
	}
	if v.Reason != "" {
		return []any{
			node{"type": "alert", "tone": "danger", "title": "Offline", "text": v.Reason},
			node{"type": "button", "id": "change", "label": "Change setup"},
		}
	}
	return []any{
		node{"type": "row", "children": []any{node{"type": "spinner"}, node{"type": "text", "text": "Connecting…", "muted": true}}},
		node{"type": "button", "id": "change", "label": "Change setup"},
	}
}

// connection is the line under the sidebar's head: where the office is.
func (v view) connection() node {
	host := v.Setup.Server
	if u, err := url.Parse(host); err == nil && u.Host != "" {
		host = u.Host
	}
	return node{"type": "row", "children": []any{
		node{"type": "icon", "name": "circle-check", "tone": "success"},
		node{"type": "text", "text": "Connected to " + host, "muted": true},
	}}
}

// nearby is how many people are within reach of you.
func (v view) nearby() []office.Person {
	me := v.People[v.You]
	var out []office.Person
	for _, p := range v.people() {
		if p.ID != v.You && office.Nearby(office.Point{X: me.X, Y: me.Y}, office.Point{X: p.X, Y: p.Y}) {
			out = append(out, p)
		}
	}
	return out
}

// item is the bottom bar's "Office 5 here"; hidden while offline.
func (v view) item() node {
	item := node{"item": "office"}
	if !v.Online || len(v.People) == 0 {
		return item
	}
	item["icon"] = "building-2"
	item["text"] = fmt.Sprintf("Office %d here", len(v.People))
	tip := fmt.Sprintf("%d in the office", len(v.People))
	if near := v.nearby(); len(near) > 0 {
		names := make([]string, len(near))
		for i, p := range near {
			names[i] = p.Name
		}
		tip += ", nearby: " + strings.Join(names, ", ")
	}
	item["tooltip"] = tip
	return item
}

// presenceTree is the sidebar panel.
func presenceTree(v view) node {
	if v.Setup == nil || !v.Online {
		return v.withSheet(v.offline())
	}
	me := v.People[v.You]
	items := []any{}
	for _, p := range v.people() {
		it := node{"id": "person:" + p.ID, "title": p.Name}
		if s := statusLabel(p.Status); s != "" {
			it["subtitle"] = s
			it["tone"] = statusTone(p.Status)
		}
		if p.ID == v.You {
			it["note"] = "you"
		} else if office.Nearby(office.Point{X: me.X, Y: me.Y}, office.Point{X: p.X, Y: p.Y}) {
			it["badge"] = "Nearby"
			it["tone"] = "info"
		}
		items = append(items, it)
	}
	kids := []any{v.connection(), node{"type": "text", "text": fmt.Sprintf("People · %d", len(v.People)), "style": "label"}}
	if len(v.People) <= 1 {
		kids = append(kids, node{"type": "text", "text": "Nobody else is in the office", "muted": true})
	}
	kids = append(kids,
		node{"type": "list", "items": items, "plain": true},
		node{"type": "row", "children": []any{
			node{"type": "button", "id": "enter", "label": "Enter office", "style": "primary", "icon": "building-2"},
			node{"type": "button", "id": "change", "label": "Change setup", "icon": "sliders-horizontal"},
		}},
	)
	return v.withSheet(kids)
}

// officeTree is the main pane: the map with everyone on it.
func officeTree(v view) node {
	if v.Setup == nil || !v.Online {
		return v.withSheet(v.offline())
	}
	sprites := []any{}
	for _, p := range v.people() {
		sp := node{"id": p.ID, "x": p.X, "y": p.Y, "pattern": avatarPattern(p.Avatar), "label": p.Name}
		if s := statusLabel(p.Status); s != "" {
			sp["badge"] = s
			sp["tone"] = statusTone(p.Status)
		}
		sprites = append(sprites, sp)
	}
	scene := node{
		"type": "scene", "id": "office", "cell": cell, "scale": 2,
		"palette": artPalette, "patterns": artPatterns, "legend": artLegend,
		"map": v.Rows, "sprites": sprites,
	}
	if _, ok := v.People[v.You]; ok {
		scene["follow"] = v.You
	}
	return v.withSheet([]any{scene,
		node{"type": "text", "text": "Walk with W A S D or the arrow keys. Closing the pane keeps you in the office.", "muted": true}})
}
