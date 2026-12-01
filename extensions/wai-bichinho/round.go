package main

// Rounds: while the owner works, the pet reads their Teams for commitments (commit.go) through
// their claude.ai Microsoft 365 connector, with `claude -p` on Sonnet and only the Teams read tools.
// The call runs in the background; its result comes back to the serve loop on s.rounds.

import (
	"context"
	"encoding/json"
	"fmt"
	"net/url"
	"os"
	"os/exec"
	"slices"
	"strings"
	"time"
)

const (
	roundModel   = "claude-sonnet-5-5"
	roundEvery   = 2 * time.Hour
	maxRounds    = 5 // a local day; every round that starts counts
	roundBack    = 7 * 24 * time.Hour
	roundTimeout = 5 * time.Minute
	maxRoundAdds = 10
	teamsPrefix  = "mcp__claude_ai_Microsoft_365__"
)

// teamsTools are the connector's Teams read tools; never read_resource (it reaches email).
var teamsTools = []string{"get_me", "chat_message_search", "teams_list_chats", "teams_list_teams", "teams_list_channels", "teams_list_channel_messages"}

// teamsAllowed: ToolSearch, which only loads tool definitions, then the Teams tools.
func teamsAllowed() []string {
	out := []string{"ToolSearch"}
	for _, t := range teamsTools {
		out = append(out, teamsPrefix+t)
	}
	return out
}

// roundRunner: --restricted skips the owner's settings (plugins, hooks), and ToolSearch with
// ENABLE_TOOL_SEARCH keeps the connector's tools deferred, so a request carries ~8k tokens of
// context instead of ~110k: measured $0.10 a round instead of $0.48.
func roundRunner(bin, dir string) runner {
	return func(ctx context.Context, system, prompt, schema string) ([]byte, error) {
		cmd := exec.CommandContext(ctx, bin, "-p", "--restricted", "--model", roundModel, "--effort", "low",
			"--output-format", "json", "--json-schema", schema, "--system-prompt", system,
			"--tools", "ToolSearch", "--allowedTools", strings.Join(teamsAllowed(), ","),
			"--permission-prompts", "none", "--no-session-persistence", "--disable-slash-commands",
			"--max-budget-usd", "0.50", prompt)
		cmd.Dir = dir
		cmd.Env = append(cmd.Environ(), "ENABLE_TOOL_SEARCH=true")
		return cmd.Output()
	}
}

var roundSystem = `First load your tools with one ToolSearch call, query "select:` + strings.Join(teamsAllowed()[1:], ",") + `". ` +
	`You keep track of the owner's commitments for their pet assistant inside wai. You may only read the owner's Microsoft Teams with the tools you are given; never write, send or react. ` +
	`Call get_me to know who the owner is, then read the owner's own messages in Teams chats and channels inside the window (chat_message_search with the owner as sender and the window's dates). ` +
	`A commitment is something the owner promised or arranged with someone: "te mando amanhã", "fica comigo", "marquei com o Bruno". ` +
	`Return each new one as what (one short line in Brazilian Portuguese, at most 80 characters, never the message body), who (the person or the chat), due (YYYY-MM-DD when a date is said or implied, else ""), link (the message's web link, else its id) and said (the message's date, YYYY-MM-DD). Skip ones whose link is known. ` +
	`For each open commitment you are given, look for evidence it was done or is no longer needed: a later message of the owner sending the thing, or one of the pull requests listed. Return it as id, one short line in Brazilian Portuguese of at most 80 characters, and its link; never a link listed as turned down. ` +
	`Never copy secrets, tokens, passwords, email addresses or phone numbers. Return teams=false when the Teams tools are missing or fail. Requests others made to the owner are not commitments unless the owner said yes.`

const roundSchema = `{"type":"object","properties":{"teams":{"type":"boolean"},"new":{"type":"array","items":{"type":"object","properties":{"what":{"type":"string"},"who":{"type":"string"},"due":{"type":"string"},"link":{"type":"string"},"said":{"type":"string"}},"required":["what","who","due","link","said"],"additionalProperties":false}},"evidence":{"type":"array","items":{"type":"object","properties":{"id":{"type":"integer"},"text":{"type":"string"},"link":{"type":"string"}},"required":["id","text","link"],"additionalProperties":false}}},"required":["teams","new","evidence"],"additionalProperties":false}`

type found struct{ What, Who, Due, Link, Said string }

type proof struct {
	ID         int
	Text, Link string
}

type roundResult struct {
	start    time.Time // the window of the next round starts here once this one succeeds
	teams    bool
	add      []found
	evidence []proof
	err      error
}

func parseRound(out []byte) (roundResult, error) {
	raw, err := structured(out)
	if err != nil {
		return roundResult{}, err
	}
	var got struct {
		Teams    bool
		New      []found
		Evidence []proof
	}
	if err := json.Unmarshal(raw, &got); err != nil {
		return roundResult{}, err
	}
	return roundResult{teams: got.Teams, add: got.New, evidence: got.Evidence}, nil
}

func (s *server) roundPrompt(now, from time.Time) string {
	var open, known, prs []string
	for _, c := range s.st.Commitments {
		known = append(known, c.Link)
		if c.State != "open" {
			continue
		}
		due := c.Due
		if due == "" {
			due = "none"
		}
		open = append(open, fmt.Sprintf("#%d %s — %s — due %s — %s", c.ID, c.What, c.Who, due, c.Link))
		for _, r := range c.Refused {
			open = append(open, "  turned down as evidence: "+r)
		}
	}
	for u, r := range s.prs {
		prs = append(prs, fmt.Sprintf("%s (%s)", u, r))
	}
	slices.Sort(prs)
	list := func(l []string) string {
		if len(l) == 0 {
			return "none"
		}
		return strings.Join(l, "\n")
	}
	pulls := list(prs)
	if s.prs == nil {
		pulls = "unknown"
	}
	return fmt.Sprintf("Now: %s.\nWindow: the owner's messages from %s until now.\nOpen commitments:\n%s\nKnown links, do not add again:\n%s\nThe owner's open pull requests:\n%s",
		now.Format("2006-01-02 15:04 -0700 (Monday)"), from.Format(time.RFC3339), list(open), list(known), pulls)
}

// maybeRound starts a round when the pet is hatched and awake, none runs, the last failure is past
// its backoff, and the day changed or roundEvery passed since the last one, at most maxRounds a day.
func (s *server) maybeRound(now time.Time) {
	today := now.Format("2006-01-02")
	if s.round == nil || s.roundBusy || s.st.Pet == nil || now.Sub(s.roundFailed) < genBackoff || now.Sub(s.lastEvent) > sleepGap ||
		s.st.RoundDay == today && (s.st.Rounds >= maxRounds || now.Sub(s.st.RoundAt) < roundEvery) {
		return
	}
	if s.st.RoundDay != today {
		s.st.RoundDay, s.st.Rounds = today, 0
	}
	s.st.Rounds++
	s.st.RoundAt = now
	s.save() // counted before it runs, so a restart mid-round still counts it
	from := s.st.RoundFrom
	if back := now.Add(-roundBack); from.Before(back) {
		from = back
	}
	prompt := s.roundPrompt(now, from)
	s.roundBusy = true
	run, out := s.round, s.rounds
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), roundTimeout)
		defer cancel()
		raw, err := run(ctx, roundSystem, prompt, roundSchema)
		var r roundResult
		if err == nil {
			r, err = parseRound(raw)
		}
		r.start, r.err = now, err
		out <- r
	}()
}

// gotRound keeps what a round found; a failed round keeps the window, to read it again.
func (s *server) gotRound(r roundResult, now time.Time) {
	s.roundBusy = false
	switch today := now.Format("2006-01-02"); {
	case r.err != nil:
		s.roundFailed = now
		fmt.Fprintln(os.Stderr, "wai-bichinho: round:", r.err)
	case !r.teams:
		if s.st.TeamsWarned != today {
			s.st.TeamsWarned = today
			s.talk.say(line{Kind: "teams_off", Text: "Não consigo ver o Teams: conecte o Microsoft 365 no claude.ai.", Prio: 2, Sticky: true}, now, s.asleep)
		}
	default:
		added := 0
		for _, f := range r.add {
			if added < maxRoundAdds && s.st.addCommitment(f.What, f.Who, f.Due, f.Link, f.Said) {
				added++
			}
		}
		for _, e := range r.evidence {
			s.st.giveEvidence(e.ID, e.Text, e.Link)
		}
		s.st.RoundFrom = r.start
	}
	// reminders need no Teams: a failed round still reminds what is already known
	s.st.cleanCommitments(now)
	s.remind(now)
	s.save()
}

// remind says the day's summary once, then the asking ones and the ones due today or late, each
// once a day, at most maxQueue bubbles a round; the rest wait for the next round.
func (s *server) remind(now time.Time) {
	today := now.Format("2006-01-02")
	pending := s.st.pending()
	var out []line
	if s.st.SummaryDay != today {
		s.st.SummaryDay = today
		due, waiting := 0, 0
		for _, c := range pending {
			if c.Due != "" && c.Due <= today {
				due++
			}
		}
		for _, st := range s.states {
			if st == "needs_you" {
				waiting++
			}
		}
		out = append(out, line{Kind: "commit_summary", Text: fmt.Sprintf("Resumo do dia — pendências: %d (pra hoje ou atrasadas: %d) · sessões esperando você: %d · PRs pra consertar: %d",
			len(pending), due, waiting, s.countPRs(attention))})
	}
	for _, c := range pending {
		if len(out) == maxQueue {
			break
		}
		if c.Reminded == today {
			continue
		}
		who := ""
		if c.Who != "" {
			who = " (" + c.Who + ")"
		}
		switch {
		case c.State == "asking":
			out = append(out, line{Kind: "commit_ask", Text: fmt.Sprintf("Parece feito: %s (%s). É isso mesmo?", c.What, c.Evidence.Text), URL: webLink(c.Evidence.Link), Commit: c.ID})
		case c.Due != "" && c.Due < today:
			out = append(out, line{Kind: "commit_due", Text: "Atrasado: " + c.What + who + ".", URL: webLink(c.Link), Commit: c.ID})
		case c.Due == today:
			out = append(out, line{Kind: "commit_due", Text: "Pra hoje: " + c.What + who + ".", URL: webLink(c.Link), Commit: c.ID})
		default:
			continue
		}
		s.st.Commitments[s.st.commitmentAt(c.ID)].Reminded = today
	}
	for _, l := range out {
		l.Text, l.Prio, l.Sticky = cut(l.Text, maxBubble), 2, true
		s.talk.say(l, now, s.asleep)
	}
}

// webLink is link when it is an https URL, else "": the model writes links from Teams messages
// anyone can send, and a click on the bubble opens its link.
func webLink(link string) string {
	if u, err := url.Parse(link); err == nil && u.Scheme == "https" && u.Host != "" {
		return link
	}
	return ""
}
