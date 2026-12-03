package main

import (
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"
	"unicode"
)

const (
	kindEvery = "Every"
	kindAt    = "At a time"
	// maxRuns is how many runs of a routine the history keeps.
	maxRuns = 20
	// maxLog is the tail of an output the panel's log shows; wai keeps 100,000 characters anyway.
	maxLog    = 100_000
	outputDir = "rotinas-output"
)

// draft is the edit form: what the user typed, as strings.
type draft struct{ name, script, kind, when string }

func draftOf(r Routine) draft {
	if r.Every > 0 {
		return draft{r.Name, r.Script, kindEvery, fmtEvery(r.Every)}
	}
	return draft{r.Name, r.Script, kindAt, fmt.Sprintf("%02d:%02d", r.At/60, r.At%60)}
}

func newDraft() draft { return draft{kind: kindEvery, when: "1h"} }

// fmtEvery is a duration as a person writes it: "1h", "90m", "2h30m", not "1h0m0s".
func fmtEvery(d time.Duration) string {
	s := d.String()
	if strings.HasSuffix(s, "m0s") {
		s = s[:len(s)-2]
	}
	if strings.HasSuffix(s, "h0m") {
		s = s[:len(s)-2]
	}
	return s
}

// check is one line of the form's safety list.
type check struct {
	ok   bool
	text string
}

// validate is the form's safety checks, the same rules rotinas.toml is read with: it returns the
// routine when every check passes. self is the name being edited ("" for a new routine).
func (d draft) validate(others []Routine, self string) (Routine, []check, string) {
	r := Routine{Name: strings.TrimSpace(d.name), Script: strings.TrimSpace(d.script)}
	var checks []check
	var warn string
	add := func(ok bool, text string) { checks = append(checks, check{ok, text}) }

	nameOK := r.Name != "" && len(r.Name) <= 100 && strings.IndexFunc(r.Name, unicode.IsControl) < 0
	if nameOK {
		for _, o := range others {
			if o.Name == r.Name && o.Name != self {
				nameOK = false
			}
		}
	}
	add(nameOK, "The name is unique, one line of at most 100 bytes")

	abs := filepath.IsAbs(r.Script)
	add(abs, "The path is absolute")
	trustedOK := false
	if abs {
		if _, err := trusted(r.Script); err != nil {
			warn = "Refused: " + err.Error()
		} else {
			trustedOK = true
		}
	}
	add(trustedOK, "Only you can change the script and its folders")

	schedOK := false
	if d.kind == kindAt {
		hm, err := time.Parse("15:04", strings.TrimSpace(d.when))
		if schedOK = err == nil; schedOK {
			r.At = hm.Hour()*60 + hm.Minute()
		}
		add(schedOK, "The time of day is HH:MM, like 09:30")
	} else {
		dur, err := time.ParseDuration(strings.TrimSpace(d.when))
		if schedOK = err == nil && dur >= minEvery; schedOK {
			r.Every = dur
		}
		add(schedOK, "The interval is 1m or longer, like 90m or 6h")
	}
	if !nameOK || !abs || !trustedOK || !schedOK {
		return Routine{}, checks, warn
	}
	return r, checks, warn
}

// formatConfig writes routines as rotinas.toml, in the subset parseConfig reads.
func formatConfig(routines []Routine) string {
	var b strings.Builder
	for i, r := range routines {
		if i > 0 {
			b.WriteByte('\n')
		}
		b.WriteString("[[routine]]\n")
		fmt.Fprintf(&b, "name   = %s\nscript = %s\n", strconv.Quote(r.Name), strconv.Quote(r.Script))
		if r.Every > 0 {
			fmt.Fprintf(&b, "every  = %s\n", strconv.Quote(fmtEvery(r.Every)))
		} else {
			fmt.Fprintf(&b, "at     = %q\n", fmt.Sprintf("%02d:%02d", r.At/60, r.At%60))
		}
	}
	return b.String()
}

// writeConfig replaces rotinas.toml with routines, safely: the text must read back as the same
// routines, an existing file must pass the read-time checks (trusted) and keeps its mode, its old
// content is kept in rotinas.toml.bak (comments are not rewritten), and the swap is one rename.
func writeConfig(path string, routines []Routine) error {
	text := formatConfig(routines)
	back, err := parseConfig(text)
	if err != nil || len(back) != len(routines) {
		return fmt.Errorf("refusing to write a file that does not read back: %v", err)
	}
	for i := range back {
		if back[i] != routines[i] {
			return fmt.Errorf("refusing to write: %q does not read back the same", routines[i].Name)
		}
	}
	mode, target := os.FileMode(0o600), path
	if _, err := os.Lstat(path); err == nil {
		real, err := trusted(path)
		if err != nil {
			return fmt.Errorf("refusing to write %s: %w", path, err)
		}
		fi, err := os.Stat(real)
		if err != nil {
			return err
		}
		mode, target = fi.Mode().Perm(), real
		old, err := os.ReadFile(real)
		if err != nil {
			return err
		}
		if err := replaceFile(real+".bak", old, mode); err != nil {
			return err
		}
	} else if !errors.Is(err, os.ErrNotExist) {
		return err
	}
	return replaceFile(target, []byte(text), mode)
}

// replaceFile writes data to a temp file beside path, with mode, and renames it over path.
func replaceFile(path string, data []byte, mode os.FileMode) error {
	tmp, err := os.CreateTemp(filepath.Dir(path), filepath.Base(path)+".*")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name())
	if err := tmp.Chmod(mode); err != nil {
		tmp.Close()
		return err
	}
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	return os.Rename(tmp.Name(), path)
}

// outputPath is where a routine's last output lives, named by a hash so no name can escape.
func outputPath(dir, name string) string {
	sum := sha256.Sum256([]byte(name))
	return filepath.Join(dir, outputDir, hex.EncodeToString(sum[:8])+".log")
}

func saveOutput(dir, name string, o outcome) error {
	if err := os.MkdirAll(filepath.Join(dir, outputDir), 0o700); err != nil {
		return err
	}
	b := o.output
	if o.truncated {
		b = append(append([]byte{}, b...), "\n(output cut at 1 MB)\n"...)
	}
	return replaceFile(outputPath(dir, name), b, 0o600)
}

// loadOutput is the tail of the last output, at most maxLog bytes, from a character boundary.
func loadOutput(dir, name string) string {
	b, err := os.ReadFile(outputPath(dir, name))
	if err != nil {
		return ""
	}
	if len(b) > maxLog {
		b = b[len(b)-maxLog:]
		for len(b) > 0 && b[0]&0xC0 == 0x80 {
			b = b[1:]
		}
	}
	return string(b)
}

// span is a run's length as a person reads it: "4 s", "3 min 20 s", "60 min".
func span(ms int64) string {
	s := (ms + 500) / 1000
	switch {
	case s < 60:
		return fmt.Sprintf("%d s", s)
	case s%60 == 0:
		return fmt.Sprintf("%d min", s/60)
	}
	return fmt.Sprintf("%d min %d s", s/60, s%60)
}
