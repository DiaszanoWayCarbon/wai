package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"slices"
	"strconv"
	"strings"
	"time"
	"unicode/utf8"
)

const (
	maxFixes  = 20 // kept in the house, the last fix of each PR
	fixesADay = 3  // started a local day; a fix counts once its session opened
)

// Fix is the pet fixing one of the owner's PRs, in a background session it opened on their yes.
type Fix struct {
	URL     string    `json:"url"`
	Reason  string    `json:"reason"`
	Agent   string    `json:"agent,omitempty"`
	Session string    `json:"session,omitempty"`
	State   string    `json:"state"`            // running, fixed, failed, cancelled
	Report  string    `json:"report,omitempty"` // the report's first line
	Started time.Time `json:"started"`
}

var fixTasks = map[string]string{
	"ci_failed":         "the failing checks (read them with gh pr checks and the failed run's logs).",
	"conflict":          "the conflict with the base branch (merge the base branch in; never rebase).",
	"changes_requested": "the changes the reviewers requested (read the review comments with gh).",
}

const fixText = `You are fixing one of the owner's GitHub pull requests, for their familiar inside wai. The owner said yes to this fix.
Pull request: %s (%s)
Why it needs attention: %s
1. Find the owner's local clone of this repository (use gh to learn the repository and the PR's branch). If there is none, clone it into a temporary folder.
2. Check the PR's branch out in a new git worktree; never touch the owner's checkouts or uncommitted work.
3. Fix only what it needs: %s
4. Run the repository's tests.
5. Commit following the repository's conventions and the owner's instructions, and push to the PR's own branch.
6. Remove the worktree.
Never merge, deploy, force-push, delete a branch or remove a feature. When one of them seems needed, or the fix is unclear, stop and explain instead. Do not use the familiar tools.
End with a short report in Brazilian Portuguese. Its first line says what you did in one sentence of at most 120 characters; start it with "Não consegui" when you could not fix it, or with "Parei" when you stopped to ask the owner.`

func fixPrompt(url, reason string) string {
	return fmt.Sprintf(fixText, url, prName(url), reason, fixTasks[reason])
}

// prName is repo#N for a GitHub pull request's link, else the link.
func prName(url string) string {
	if rest, ok := strings.CutPrefix(url, "https://github.com/"); ok {
		if p := strings.Split(rest, "/"); len(p) == 4 && p[2] == "pull" && p[3] != "" {
			return p[1] + "#" + p[3]
		}
	}
	return url
}

// fixing is the running fix, or nil.
func (st *State) fixing() *Fix {
	for i := range st.Fixes {
		if st.Fixes[i].State == "running" {
			return &st.Fixes[i]
		}
	}
	return nil
}

// fixOf is the last fix of the PR, or nil.
func (st *State) fixOf(url string) *Fix {
	for i := range st.Fixes {
		if st.Fixes[i].URL == url {
			return &st.Fixes[i]
		}
	}
	return nil
}

// startFix opens the fix session of a PR needing attention, on the owner's yes.
func (s *server) startFix(url string) error {
	reason := s.prs[url]
	if !attention(reason) {
		return fmt.Errorf("%s não é um PR seu que precisa de conserto", prName(url))
	}
	if f := s.st.fixing(); f != nil {
		return fmt.Errorf("já estou corrigindo o PR %s", prName(f.URL))
	}
	if s.st.FixDay == s.now().Format("2006-01-02") && s.st.FixesToday >= fixesADay {
		return errors.New("já corrigi 3 PRs hoje; amanhã eu corrijo mais")
	}
	s.st.Fixes = slices.DeleteFunc(s.st.Fixes, func(f Fix) bool { return f.URL == url })
	s.st.Fixes = append(s.st.Fixes, Fix{URL: url, Reason: reason, State: "running", Started: s.now()})
	s.st.Fixes = s.st.Fixes[max(0, len(s.st.Fixes)-maxFixes):]
	s.request("sessions/open", node{"background": true, "prompt": fixPrompt(url, reason), "send": true}, pendingCall{fix: url})
	s.save()
	return nil
}

// fixAnswered takes wai's answer to a call about a fix.
func (s *server) fixAnswered(call pendingCall, m message) {
	f := s.st.fixOf(call.fix)
	failed := m.Error != nil
	switch call.method {
	case "sessions/open":
		var r struct{ Agent, Session string }
		ok := !failed && json.Unmarshal(m.Result, &r) == nil && r.Session != ""
		if f == nil || f.State != "running" || f.Session != "" {
			// cancelled while it opened: the late session must not fix anyway
			if ok {
				s.st.addFixSession(r.Agent, r.Session)
				s.request("sessions/cancel", node{"agent": r.Agent, "session": r.Session}, pendingCall{fix: call.fix})
				s.ownedOpened(call.id, r.Agent, r.Session, "fix", prName(call.fix)).Done = true
				s.save()
			}
			return
		}
		if !ok {
			s.endFix(f, "failed", "não consegui abrir a sessão", true)
			return
		}
		f.Agent, f.Session = r.Agent, r.Session
		s.st.addFixSession(r.Agent, r.Session)
		if today := s.now().Format("2006-01-02"); s.st.FixDay != today {
			s.st.FixDay, s.st.FixesToday = today, 0
		}
		s.st.FixesToday++
		s.fixSince = call.id
		s.ownedOpened(call.id, r.Agent, r.Session, "fix", prName(f.URL))
		s.note("started fixing PR " + prName(f.URL))
		s.save()
	case "sessions/show":
		if f != nil && !failed {
			if o := s.st.ownedOf(f.Agent, f.Session); o != nil {
				o.Shown = true
				s.save()
			}
		}
	case "sessions/read":
		if f == nil || f.State != "running" {
			return
		}
		var r struct{ Items []struct{ Kind, Text string } }
		if !failed && json.Unmarshal(m.Result, &r) == nil {
			for i := len(r.Items) - 1; i >= 0; i-- {
				if it := r.Items[i]; it.Kind == "agent" && it.Text != "" {
					report, _ := firstLine(it.Text)
					report = strings.TrimLeft(report, "*_#> ")
					low, state := strings.ToLower(report), "fixed"
					// a turn cut by max_tokens did not finish the fix
					if strings.HasPrefix(low, "não consegui") || strings.HasPrefix(low, "parei") || call.text == "max_tokens" {
						state = "failed"
					}
					s.endFix(f, state, report, true)
					return
				}
			}
		}
		s.endFix(f, "failed", "não consegui ler o relatório", true)
	} // a failed sessions/show or sessions/cancel needs nothing
}

// fixOwn is whether agent/session is the running fix's session.
func (s *server) fixOwn(agent, session *string) bool {
	f := s.st.fixing()
	return f != nil && f.Session != "" && key(agent, session) == f.Agent+"\x00"+f.Session
}

// fixState takes the running fix session's state: needs_you asks the owner in a bubble.
func (s *server) fixState(state *string) {
	if f := s.st.fixing(); state != nil && *state == "needs_you" {
		s.talk.say(line{Kind: "fix_needs", Text: fmt.Sprintf("A correção do PR %s precisa de você.", prName(f.URL)), Prio: 3, Sticky: true, Show: true}, s.now(), s.asleep)
		return
	}
	s.talk.drop(func(l line) bool { return l.Kind == "fix_needs" })
}

// fixTurnEnded reads the report when the fix session's turn ends; later turns are the owner's.
func (s *server) fixTurnEnded(reason string) {
	f := s.st.fixing()
	switch reason {
	case "end_turn", "max_tokens":
		s.request("sessions/read", node{"agent": f.Agent, "session": f.Session, "limit": maxRead}, pendingCall{fix: f.URL, text: reason})
	case "cancelled":
		s.endFix(f, "cancelled", "", false)
	default:
		s.endFix(f, "failed", "o agente parou ("+reason+")", true)
	}
}

// cancelFix stops the running fix of the PR, on the owner's word.
func (s *server) cancelFix(url string) {
	f := s.st.fixing()
	if f == nil || f.URL != url {
		return
	}
	if f.Session != "" {
		s.request("sessions/cancel", node{"agent": f.Agent, "session": f.Session}, pendingCall{fix: url})
	}
	s.endFix(f, "cancelled", "", false)
}

// fixListed ends the running fix when a list that should know its session misses it,
// and reads the report of a fix whose turn ended while the pet was down.
func (s *server) fixListed(id int, alive bool, state string) {
	f := s.st.fixing()
	if f == nil || f.Session != "" && id < s.fixSince {
		return // a list asked before the session opened cannot know it
	}
	if alive {
		// fixSince 0: the session opened before a restart, so this run never saw its turn end
		if s.fixSince == 0 && !s.fixPending(f.URL, "sessions/read") {
			switch state {
			case "idle":
				s.fixTurnEnded("end_turn")
			case "error":
				s.fixTurnEnded("error")
			}
		}
		return
	}
	if f.Session == "" && s.fixPending(f.URL, "sessions/open") {
		return // still opening; with no open pending, the pet restarted while it opened
	}
	s.endFix(f, "cancelled", "", false)
}

func (s *server) fixPending(url, method string) bool {
	for _, p := range s.pending {
		if p.fix == url && p.method == method {
			return true
		}
	}
	return false
}

func (st *State) addFixSession(agent, session string) {
	st.FixSessions = append(st.FixSessions, agent+"\x00"+session)
	st.FixSessions = st.FixSessions[max(0, len(st.FixSessions)-maxFixes):]
}

// fixSession is whether the pet opened agent/session to fix a PR.
func (st *State) fixSession(agent, session string) bool {
	return slices.Contains(st.FixSessions, agent+"\x00"+session) ||
		slices.ContainsFunc(st.Fixes, func(f Fix) bool { return f.Agent == agent && f.Session == session })
}

// endFix ends the fix, with its report bubble when bubble is set.
func (s *server) endFix(f *Fix, state, report string, bubble bool) {
	f.State, f.Report = state, report
	if o := s.st.ownedOf(f.Agent, f.Session); bubble && o != nil {
		o.Done = true
	}
	name := prName(f.URL)
	s.talk.drop(func(l line) bool { return l.Kind == "fix_needs" })
	switch state {
	case "fixed":
		s.note("fixed PR " + name)
	case "failed":
		s.note("could not fix PR " + name)
	}
	if bubble {
		text := "Corrigi o PR %s: %s"
		if state != "fixed" {
			text = "Não consegui corrigir o PR %s: %s"
		}
		s.talk.say(line{Kind: "fix_done", Text: cut(fmt.Sprintf(text, name, report), maxBubble), Prio: 3, Sticky: true, URL: f.URL}, s.now(), s.asleep)
	}
	s.save()
	s.tidyOwned()
}

// fixTool answers fix_pr from the pet's session; false for any other tool.
func (s *server) fixTool(tool string, raw json.RawMessage) (bridgeReply, bool) {
	if tool != "fix_pr" {
		return bridgeReply{}, false
	}
	var a struct{ URL string }
	json.Unmarshal(raw, &a)
	if err := s.startFix(a.URL); err != nil {
		return bridgeReply{Error: err.Error()}, true
	}
	out, _ := json.Marshal(s.st.fixOf(a.URL))
	return bridgeReply{Result: out}, true
}

// withOffer ends a pr_fix line with the pet's offer, cutting the pool line so both fit a bubble.
func withOffer(pick, name string) string {
	offer := fmt.Sprintf("Quer que eu corrija? Me chame no cartão ou com @%s.", name)
	return cut(pick, maxBubble-utf8.RuneCountInString(offer)-1) + " " + offer
}

var reasonLabels = map[string]string{"ci_failed": "CI failed", "conflict": "conflict", "changes_requested": "changes requested"}

// status is an ended fix's status in the card.
func (f *Fix) status() string {
	switch f.State {
	case "fixed":
		return "fixed: " + f.Report
	case "failed":
		return "couldn't fix: " + f.Report
	}
	return f.State
}

// fixSection is the card's Fixes: the running fix, the PRs needing attention by URL, then the other ended fixes, newest first.
func (s *server) fixSection() node {
	button := func(id, label string) node { return node{"type": "button", "id": id, "label": label} }
	show := func(f *Fix) any {
		if f == nil || f.Session == "" {
			return ""
		}
		return button("fix-show-"+f.URL, "Open session")
	}
	var rows []node
	run := s.st.fixing()
	if run != nil {
		rows = append(rows, node{"cells": []any{prName(run.URL), "fixing…", button("fix-cancel-"+run.URL, "Cancel"), show(run)}})
	}
	var urls []string
	for url, reason := range s.prs {
		if attention(reason) && (run == nil || url != run.URL) {
			urls = append(urls, url)
		}
	}
	slices.Sort(urls)
	for _, url := range urls {
		status, f := reasonLabels[s.prs[url]], s.st.fixOf(url)
		if f != nil {
			status += " · " + f.status()
		}
		start := button("fix-start-"+url, "Fix")
		start["confirm"] = node{"title": "Fix this PR?", "text": "A background session fixes " + prName(url) + " and pushes to its branch. It never merges or deploys.", "confirm_label": "Fix"}
		rows = append(rows, node{"cells": []any{prName(url), status, start, show(f)}})
	}
	ended := slices.DeleteFunc(slices.Clone(s.st.Fixes), func(f Fix) bool { return f.State == "running" || attention(s.prs[f.URL]) })
	slices.SortStableFunc(ended, func(a, b Fix) int { return b.Started.Compare(a.Started) })
	for i := range ended {
		rows = append(rows, node{"cells": []any{prName(ended[i].URL), ended[i].status(), "", show(&ended[i])}})
	}
	kids := []node{{"type": "text", "text": "No PR needs a fix.", "muted": true}}
	if len(rows) > 0 {
		kids = []node{{"type": "table", "columns": []node{{"title": "Pull request", "width": 120}, {"title": "Status"},
			{"title": "", "width": 64}, {"title": "", "width": 96}}, "rows": rows}}
	}
	return node{"type": "section", "id": "s-fix", "title": "Fixes", "badge": strconv.Itoa(s.countPRs(attention)), "children": kids}
}
