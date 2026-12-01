package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"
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

const fixText = `You are fixing one of the owner's GitHub pull requests, for their pet assistant inside wai. The owner said yes to this fix.
Pull request: %s (%s)
Why it needs attention: %s
1. Find the owner's local clone of this repository (use gh to learn the repository and the PR's branch). If there is none, clone it into a temporary folder.
2. Check the PR's branch out in a new git worktree; never touch the owner's checkouts or uncommitted work.
3. Fix only what it needs: %s
4. Run the repository's tests.
5. Commit following the repository's conventions and the owner's instructions, and push to the PR's own branch.
6. Remove the worktree.
Never merge, deploy, force-push, delete a branch or remove a feature. When one of them seems needed, or the fix is unclear, stop and explain instead. Do not use the bichinho tools.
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
		if f == nil || f.State != "running" {
			return
		}
		if !ok {
			s.endFix(f, "failed", "não consegui abrir a sessão", true)
			return
		}
		f.Agent, f.Session = r.Agent, r.Session
		if today := s.now().Format("2006-01-02"); s.st.FixDay != today {
			s.st.FixDay, s.st.FixesToday = today, 0
		}
		s.st.FixesToday++
		s.fixSince = call.id
		s.note("started fixing PR " + prName(f.URL))
		s.save()
	}
}

// endFix ends the fix, with its report bubble when bubble is set.
func (s *server) endFix(f *Fix, state, report string, bubble bool) {
	f.State, f.Report = state, report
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
