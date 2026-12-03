package main

import (
	"encoding/json"
	"fmt"
	"strconv"
	"strings"
	"time"
)

// codeTick: how often the panel redraws the pairing code's time left.
const codeTick = time.Second

// sheetID is the pairing sheet's id: wai sends it as an action when the user hides the sheet.
const sheetID = "pairing"

// serveCommand is what the user runs to reach the port from the tailnet, over HTTPS on 443
// (tailscale.com/kb/1242/tailscale-serve: --bg keeps it running; a bare port is a local target).
func serveCommand(port int) string { return "tailscale serve --bg " + strconv.Itoa(port) }

// field is a labelled setting: its name, a muted line of help and the control.
func field(label, help string, control ...node) []node {
	return append([]node{
		{"type": "text", "text": label, "style": "strong"},
		{"type": "text", "text": help, "muted": true},
	}, control...)
}

// framed is a group of settings in a rounded box.
func framed(kids ...node) node { return node{"type": "column", "framed": true, "children": kids} }

// heading titles a group on the page.
func heading(text string) node { return node{"type": "text", "text": text, "style": "heading"} }

func lastUsed(d Device, now time.Time, connected bool) any {
	if connected {
		return node{"type": "badge", "text": "Connected", "tone": "info"}
	}
	if now.Sub(d.LastUsed) < time.Minute {
		return "Now"
	}
	return d.LastUsed.Local().Format("2 Jan 2006 15:04")
}

// pairSheet is the pairing code in a sheet: the QR, the time left and the steps on the phone.
func (s *server) pairSheet(tunnel string) (node, bool) {
	code, expires, ok := s.pairing.live()
	if !ok {
		return nil, false
	}
	rows, err := qrRows(pairPayload(tunnel, code))
	if err != nil {
		return node{"type": "alert", "tone": "danger", "text": err.Error()}, false
	}
	left := expires.Sub(s.now()).Round(time.Second)
	step := func(n, text string) node { return node{"type": "text", "text": n + ". " + text} }
	return node{"type": "sheet", "id": sheetID, "title": "Pair a device", "icon": "qr-code", "width": 380, "cancel": "Hide",
		"children": []node{
			{"type": "pixels", "rows": rows, "scale": 4},
			{"type": "row", "children": []node{
				{"type": "text", "text": "Expires in", "muted": true}, {"type": "spacer"},
				{"type": "text", "text": fmt.Sprintf("%d:%02d", int(left.Minutes()), int(left.Seconds())%60), "style": "strong", "mono": true}}},
			{"type": "progress", "value": float64(left) / float64(codeTTL)},
			{"type": "text", "text": "On your phone", "style": "strong"},
			step("1", "Open wai-mobile."),
			step("2", "Tap Scan QR code."),
			step("3", "Point it at this code. The phone sends its name and gets its own token."),
			{"type": "text", "text": "A used, expired or unknown code is refused.", "muted": true},
		},
		"actions": []node{{"type": "button", "id": "newcode", "label": "New code", "icon": "refresh-cw"}}}, true
}

// tree is the remoto panel, a wide page: connection, pairing, devices (PAIR-02, PAIR-08,
// PAIR-11, DEV-01).
func (s *server) tree() node {
	if s.store == nil {
		return node{"type": "column", "children": []node{{"type": "text", "text": "Not listening", "muted": true}}}
	}
	port, tunnel := s.store.settings()
	status, on := s.status()
	s.pmu.Lock()
	msg := s.msg
	s.pmu.Unlock()
	connected := s.hub.connectedDevices()

	var kids []node
	if msg != "" {
		kids = append(kids, node{"type": "alert", "tone": "danger", "text": msg})
	}
	if s.guard != nil && s.guard.alerting(s.now()) {
		kids = append(kids, node{"type": "alert", "tone": "warning", "title": failTitle, "text": failBody})
	}
	kids = append(kids, node{"type": "text", "muted": true, "text": "Follow and drive your sessions from your phone. Remoto listens on this Mac only, and Tailscale carries the traffic to your phone over HTTPS inside your tailnet."})

	help := map[bool]string{true: "Nothing else on your network can reach it", false: "Start it to let a paired phone in"}[on]
	head := []node{{"type": "icon", "name": "radio", "tone": map[bool]string{true: "success", false: "neutral"}[on]},
		{"type": "text", "text": status, "style": "strong", "muted": !on}, {"type": "spacer"}}
	if on {
		head = append(head,
			node{"type": "badge", "text": fmt.Sprintf("%d devices connected", len(connected)), "tone": "info"},
			node{"type": "button", "id": "stop", "label": "Stop", "icon": "square"})
	} else {
		head = append(head, node{"type": "button", "id": "start", "label": "Start", "style": "primary", "icon": "play"})
	}
	conn := []node{{"type": "row", "children": head}, {"type": "text", "text": help, "muted": true}, {"type": "divider"}}
	conn = append(conn, field("Port", "1024 to 65535. Changing it needs a Stop and Start.",
		node{"type": "input", "id": "port", "placeholder": "Port", "value": strconv.Itoa(port)})...)
	conn = append(conn, node{"type": "divider"})
	conn = append(conn, field("Tunnel URL", "Your computer's tailnet name. It must start with https://",
		node{"type": "input", "id": "tunnel", "placeholder": "Tunnel URL (https://…)", "value": tunnel},
		node{"type": "row", "children": []node{{"type": "spacer"},
			{"type": "button", "id": "copy-url", "label": "Copy URL", "icon": "copy", "copy": tunnel, "disabled": tunnel == ""}}})...)
	conn = append(conn, node{"type": "divider"})
	conn = append(conn, field("Reach the port from your tailnet", "Run this once in Terminal. Add off at the end of the same command to stop it.",
		node{"type": "text", "text": serveCommand(port), "mono": true},
		node{"type": "row", "children": []node{{"type": "spacer"},
			{"type": "button", "id": "copy-serve", "label": "Copy", "icon": "copy", "copy": serveCommand(port)}}})...)
	kids = append(kids, heading("Connection"), framed(conn...),
		node{"type": "text", "muted": true, "text": "Before you start: Tailscale on this Mac and on the phone, signed in to the same tailnet, with HTTPS certificates enabled for the tailnet."})

	if on {
		pair := node{"type": "button", "id": "pair", "label": "Pair a device", "style": "primary", "icon": "qr-code"}
		kids = append(kids, heading("Pair a device"), framed(
			node{"type": "row", "children": []node{{"type": "text", "text": "Pair with wai-mobile", "style": "strong"}, {"type": "spacer"}, pair}},
			node{"type": "text", "text": "Shows a QR code. It works once, for 5 minutes, and a new one replaces it.", "muted": true}))
	}

	devices := s.store.devices()
	devHead := []node{heading("Paired devices"), {"type": "spacer"}}
	if len(devices) > 0 {
		devHead = append(devHead, node{"type": "button", "id": "signout", "label": "Sign out all devices", "style": "danger", "icon": "log-out",
			"confirm": node{"title": "Sign out all devices?", "text": "Every paired device must pair again.", "confirm_label": "Sign out"}})
	}
	kids = append(kids, node{"type": "row", "children": devHead})
	if len(devices) == 0 {
		kids = append(kids, node{"type": "text", "text": "No paired devices", "muted": true})
	} else {
		var rows []node
		for _, d := range devices {
			rows = append(rows, node{"cells": []any{
				d.Name,
				d.Paired.Local().Format("2 Jan 2006 15:04"),
				lastUsed(d, s.now(), connected[d.ID]),
				node{"type": "button", "id": "revoke:" + d.ID, "label": "Revoke", "style": "danger",
					"confirm": node{"title": "Revoke " + d.Name + "?", "text": "Its token stops working at once.", "confirm_label": "Revoke"}},
			}})
		}
		kids = append(kids,
			node{"type": "table", "columns": []node{{"title": "Device"}, {"title": "Paired", "width": 140}, {"title": "Last used", "width": 140}, {"title": "", "width": 90}}, "rows": rows},
			node{"type": "text", "muted": true, "text": "A token unused for 30 days stops working and its device leaves the list. Revoke closes that device's connections at once."})
	}

	top := []node{{"type": "row", "children": []node{{"type": "spacer"}, node{"type": "column", "width": 760, "children": kids}, {"type": "spacer"}}}}
	if on {
		if sheet, _ := s.pairSheet(tunnel); sheet != nil {
			top = append(top, sheet)
		}
	}
	return node{"type": "column", "children": top}
}

// action handles a click in the panel; the form's fields arrive in values.
func (s *server) action(id string, values map[string]any) {
	text := func(k string) string { v, _ := values[k].(string); return strings.TrimSpace(v) }
	msg := ""
	switch {
	case id == "start":
		port, err := strconv.Atoi(text("port"))
		if err != nil {
			port = 0 // refused by the range check
		}
		if err := s.start(port, text("tunnel")); err != nil {
			msg = err.Error()
		}
	case id == "stop":
		s.stop()
	case id == sheetID:
		s.pairing.dismiss()
	case id == "pair" || id == "newcode":
		if _, on := s.status(); !on {
			msg = "Start wai-remoto before pairing a device"
			break
		}
		s.pairing.issue()
		s.pmu.Lock()
		s.ticket++
		ticket := s.ticket
		s.pmu.Unlock()
		go s.countDown(ticket)
	case strings.HasPrefix(id, "revoke:"):
		s.revoke(strings.TrimPrefix(id, "revoke:"))
	case id == "signout":
		s.signOutAll()
	default:
		return
	}
	s.pmu.Lock()
	s.msg = msg
	s.pmu.Unlock()
	s.render()
}

// countDown redraws the time left while pairing code ticket is shown, and once more when it
// expires or is used. A newer code stops it.
func (s *server) countDown(ticket int) {
	for {
		s.pmu.Lock()
		every, current := s.codeTick, s.ticket == ticket
		s.pmu.Unlock()
		select {
		case <-time.After(every):
		case <-s.done:
			return
		}
		if !current {
			return
		}
		s.render()
		if _, _, ok := s.pairing.live(); !ok {
			return
		}
	}
}

// handleAction answers a panel/action request, then acts on it.
func (s *server) handleAction(m message) {
	var p struct {
		Panel    string         `json:"panel"`
		ActionID string         `json:"action_id"`
		Values   map[string]any `json:"values"`
	}
	json.Unmarshal(m.Params, &p)
	if m.ID != nil {
		s.write(node{"jsonrpc": "2.0", "id": m.ID, "result": nil})
	}
	if p.Panel == panelID {
		s.action(p.ActionID, p.Values)
	}
}
