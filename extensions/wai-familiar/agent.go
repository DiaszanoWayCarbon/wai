package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
	"unicode/utf8"
)

type Note struct {
	At   time.Time `json:"at"`
	Text string    `json:"text"`
}

const (
	maxDiary      = 30
	diaryInPrompt = 15
	linesEvery    = 6 * time.Hour
	genBackoff    = 30 * time.Minute
	genTimeout    = 90 * time.Second
	maxLineLen    = 80
	model         = "claude-haiku-5-5"
	linesVersion  = 2 // 2: the assistant persona; 1 (unset) pools are baby talk
)

// runner runs one Claude request and returns the CLI's stdout.
type runner func(ctx context.Context, system, prompt, schema string) ([]byte, error)

type pools struct {
	lines map[string][]string
	born  time.Time
	level int
	err   error
}

// ends: what each stat's two ends mean, in statNames order; the model reads the values between.
var ends = [4]struct{ what, high, low string }{
	{"what you talk about and how long", "only work, short, only what is needed", "chats and drifts"},
	{"your tone when things go wrong", "calm", "dramatic"},
	{"how much you talk", "comments on everything, all the time", "speaks when something happens"},
	{"how kind you are", "gentle", "grumpy, never offensive"},
}

// role is who the pet is: its creature and its four stats. It feeds both the pooled lines and the @ chat.
func role(p *Pet) string {
	sp := lineByID(p.Species)
	var b strings.Builder
	fmt.Fprintf(&b, "You are %s, a %s, a %s creature of myth, the sea, tech or fantasy; let its nature show.", p.Name, formOf(p).Name, strings.ToLower(rarities[sp.Rarity].name))
	switch sp.Rarity {
	case Epic:
		b.WriteString(" You are proud.")
	case Legendary:
		b.WriteString(" You are grandiose and speak of yourself as a legend.")
	}
	if p.Shiny {
		b.WriteString(" You are a little vain about your shine.")
	}
	b.WriteString(" You are the owner's assistant inside wai; talk like an assistant, never in baby talk.")
	b.WriteString("\nYour temperament, from four stats rolled when you hatched (1 to 10; read the values between the ends yourself):")
	for i, e := range ends {
		fmt.Fprintf(&b, "\n- %s %d/10, %s. 10: %s. 1: %s.", statNames[i], p.Stats[i], e.what, e.high, e.low)
	}
	b.WriteString("\nYour temperament changes your tone and length, never what is true: you still report every problem and still answer right.")
	return b.String()
}

func persona(p *Pet) string {
	return role(p) + "\n\nRules: write in Brazilian Portuguese. Full short sentences, which may recall your diary. At most 60 characters per line. No emoji except ♥, and no quotes. Never mention being an AI and never give coding advice. Never mention the owner's email, account, name or any other personal data from your context; talk only about yourself."
}

func request(p *Pet, mood string, diary []Note) string {
	var b strings.Builder
	fmt.Fprintf(&b, "Familiar: %s, a %s, level %d. Mood now: %s.\n", p.Name, formOf(p).Name, level(p.XP), mood)
	if len(diary) > 0 {
		b.WriteString("\nYour diary, oldest first:\n")
		for _, n := range diary {
			fmt.Fprintf(&b, "- %s: %s\n", n.At.Format("2006-01-02"), n.Text)
		}
	}
	b.WriteString("\nWrite 6 different lines for each event kind below, in character. Kind: when it is said.\n")
	for _, k := range kinds {
		fmt.Fprintf(&b, "- %s: %s\n", k.Kind, k.Means)
	}
	return b.String()
}

func schema() string {
	props := map[string]any{}
	var req []string
	for _, k := range kinds {
		props[k.Kind] = map[string]any{"type": "array", "items": map[string]any{"type": "string"}}
		req = append(req, k.Kind)
	}
	b, _ := json.Marshal(map[string]any{"type": "object", "properties": props, "required": req, "additionalProperties": false})
	return string(b)
}

// parseLines reads the CLI's JSON: structured_output when present, else the result decoded as JSON.
// Unknown kinds, empty lines and lines over maxLineLen are dropped.
// structured is the answer in the CLI's JSON envelope: its structured output, or else its text.
func structured(out []byte) ([]byte, error) {
	var env struct {
		IsError bool            `json:"is_error"`
		Result  string          `json:"result"`
		Struct  json.RawMessage `json:"structured_output"`
	}
	if err := json.Unmarshal(out, &env); err != nil {
		return nil, err
	}
	if env.IsError {
		return nil, errors.New("claude: " + env.Result)
	}
	if len(env.Struct) > 0 && string(env.Struct) != "null" {
		return env.Struct, nil
	}
	return []byte(env.Result), nil
}

func parseLines(out []byte) (map[string][]string, error) {
	raw, err := structured(out)
	if err != nil {
		return nil, err
	}
	var got map[string][]string
	if err := json.Unmarshal(raw, &got); err != nil {
		return nil, err
	}
	lines := map[string][]string{}
	for _, k := range kinds {
		for _, l := range got[k.Kind] {
			if l = strings.TrimSpace(l); l != "" && utf8.RuneCountInString(l) <= maxLineLen {
				lines[k.Kind] = append(lines[k.Kind], l)
			}
		}
	}
	return lines, nil
}

func findClaude() string {
	if p, err := exec.LookPath("claude"); err == nil {
		return p
	}
	if home, err := os.UserHomeDir(); err == nil {
		p := filepath.Join(home, ".local", "bin", "claude")
		if fi, err := os.Stat(p); err == nil && fi.Mode()&0o111 != 0 {
			return p
		}
	}
	return ""
}

func claudeRunner(bin, dir, model string) runner {
	return func(ctx context.Context, system, prompt, schema string) ([]byte, error) {
		cmd := exec.CommandContext(ctx, bin, "-p", "--safe-mode", "--model", model, "--effort", "low",
			"--output-format", "json", "--json-schema", schema, "--system-prompt", system,
			"--tools", "", "--no-session-persistence", "--max-budget-usd", "0.10", prompt)
		cmd.Dir = dir
		return cmd.Output()
	}
}

// note adds a line to the diary, keeping the last maxDiary.
func (s *server) note(text string) {
	s.st.Diary = append(s.st.Diary, Note{At: s.now(), Text: text})
	if n := len(s.st.Diary); n > maxDiary {
		s.st.Diary = append([]Note(nil), s.st.Diary[n-maxDiary:]...)
	}
}

// maybeGenerate starts one background run when the pools are missing, stale or for another pet.
// A switched-in pet waits out linesEvery after the last run (Hatch zeroes LinesAt, so a hatch does not).
// The goroutine touches nothing of the server but s.gen.
func (s *server) maybeGenerate(now time.Time) {
	p := s.st.Pet
	if s.run == nil || s.genBusy || p == nil || now.Sub(s.genFailed) < genBackoff {
		return
	}
	lv := level(p.XP)
	if now.Sub(s.st.LinesAt) < linesEvery && (!s.st.LinesBorn.Equal(p.Born) || s.st.LinesLevel == lv) {
		return
	}
	pet := *p
	mood := s.mood(now)
	diary := s.st.Diary[max(0, len(s.st.Diary)-diaryInPrompt):]
	diary = append([]Note(nil), diary...)
	run, gen := s.run, s.gen
	s.genBusy = true
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), genTimeout)
		defer cancel()
		res := pools{born: pet.Born, level: lv}
		out, err := run(ctx, persona(&pet), request(&pet, mood, diary), schema())
		if err == nil {
			res.lines, err = parseLines(out)
		}
		res.err = err
		gen <- res
	}()
}

// gotPools takes a finished run on the serve goroutine.
func (s *server) gotPools(p pools, now time.Time) {
	s.genBusy = false
	if s.st.Pet == nil || !s.st.Pet.Born.Equal(p.born) {
		return
	}
	if p.err != nil || len(p.lines) == 0 {
		s.genFailed = now
		if p.err != nil {
			fmt.Fprintln(os.Stderr, "wai-familiar: lines:", p.err)
		}
		return
	}
	s.st.Lines, s.st.LinesBorn, s.st.LinesLevel, s.st.LinesAt, s.st.LinesV = p.lines, p.born, p.level, now, linesVersion
	s.save()
}
