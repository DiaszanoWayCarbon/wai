package main

// The agent's tools, over the vault in use. Errors are fixed sentences plus ids: never an SDK's text.

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"slices"
	"strings"
)

var errNoVault = errors.New("No vault: set one in Settings > 1Password or call create_vault")

type toolbox struct {
	v     Vaults
	vault string // the `vault` setting; "" picks the only vault the token sees
}

// fail turns a mapped SDK error into a sentence the agent can act on.
func fail(err error) error {
	switch {
	case errors.Is(err, errAuth):
		return errors.New("Invalid token: replace it in Settings > 1Password")
	case errors.Is(err, errDenied):
		return errors.New("The token is not allowed to do that")
	case errors.Is(err, errNotFound):
		return errors.New("Not found in the vault")
	default:
		return errors.New("1Password unreachable: try again later")
	}
}

func (b toolbox) pick(ctx context.Context) (string, error) {
	list, err := b.v.List(ctx)
	if err != nil {
		return "", fail(err)
	}
	if b.vault != "" {
		for _, v := range list {
			if v.ID == b.vault {
				return v.ID, nil
			}
		}
		return "", fmt.Errorf("Vault %s not found: pick one in Settings > 1Password", b.vault)
	}
	if len(list) == 1 {
		return list[0].ID, nil
	}
	return "", errNoVault
}

func (b toolbox) call(ctx context.Context, tool string, args json.RawMessage) (any, error) {
	var p struct {
		URL        *string `json:"url"`
		ID         string  `json:"id"`
		Name       string  `json:"name"`
		Title      *string `json:"title"`
		Username   *string `json:"username"`
		Password   *string `json:"password"`
		TOTPSecret *string `json:"totp_secret"`
	}
	if len(args) > 0 && json.Unmarshal(args, &p) != nil {
		return nil, fmt.Errorf("Bad arguments for %s", tool)
	}
	if tool == "create_vault" {
		if p.Name == "" {
			return nil, errors.New("create_vault needs a name")
		}
		v, err := b.v.Create(ctx, p.Name)
		if errors.Is(err, errDenied) {
			return nil, errors.New("The token cannot create vaults")
		}
		if err != nil {
			return nil, fail(err)
		}
		return node{"id": v.ID}, nil
	}
	vault, err := b.pick(ctx)
	if err != nil {
		return nil, err
	}
	get := func(id string) (Login, error) {
		l, err := b.v.Get(ctx, vault, id)
		if errors.Is(err, errNotFound) {
			return l, fmt.Errorf("No login %s in vault %s", id, vault)
		}
		if err != nil {
			return l, fail(err)
		}
		return l, nil
	}
	switch tool {
	case "find_logins":
		ls, err := b.v.Logins(ctx, vault)
		if err != nil {
			return nil, fail(err)
		}
		slices.SortFunc(ls, func(a, b Login) int { return cmp.Compare(a.Title, b.Title) })
		out := []node{}
		for _, l := range ls {
			if p.URL == nil || *p.URL == "" || slices.ContainsFunc(l.URLs, func(u string) bool { return matchHost(*p.URL, u) }) {
				out = append(out, node{"id": l.ID, "title": l.Title, "username": l.Username, "urls": l.URLs})
			}
		}
		return out, nil
	case "get_login":
		l, err := get(p.ID)
		if err != nil {
			return nil, err
		}
		r := node{"username": l.Username, "password": l.Password, "urls": l.URLs}
		if l.OneTimeCode != "" {
			r["one_time_code"] = l.OneTimeCode
		}
		return r, nil
	case "save_login":
		var l Login
		if p.ID != "" {
			if l, err = get(p.ID); err != nil {
				return nil, err
			}
		} else if p.Title == nil || *p.Title == "" {
			return nil, errors.New("save_login needs a title for a new login")
		}
		for _, f := range []struct {
			to   *string
			from *string
		}{{&l.Title, p.Title}, {&l.Username, p.Username}, {&l.Password, p.Password}, {&l.TOTPSecret, p.TOTPSecret}} {
			if f.from != nil {
				*f.to = *f.from
			}
		}
		if p.URL != nil {
			l.URLs = []string{*p.URL}
		}
		id, err := b.v.Save(ctx, vault, l)
		if err != nil {
			return nil, fail(err)
		}
		return node{"id": id}, nil
	}
	return nil, fmt.Errorf("Unknown tool %s", tool)
}

// matchHost: the item's host is the query's or a parent of it; an item URL with a port matches only that port.
func matchHost(query, itemURL string) bool {
	q, i := parseURL(query), parseURL(itemURL)
	if q == nil || i == nil || i.Hostname() == "" {
		return false
	}
	if i.Port() != "" && i.Port() != q.Port() {
		return false
	}
	qh, ih := strings.ToLower(q.Hostname()), strings.ToLower(i.Hostname())
	return qh == ih || strings.HasSuffix(qh, "."+ih)
}

func parseURL(s string) *url.URL {
	s = strings.TrimSpace(s)
	if !strings.Contains(s, "://") {
		s = "https://" + s
	}
	u, err := url.Parse(s)
	if err != nil {
		return nil
	}
	return u
}
