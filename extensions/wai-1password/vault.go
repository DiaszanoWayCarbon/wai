package main

// The 1Password side: the vaults a service account token reaches, through the SDK.

import (
	"context"
	"errors"
	"strings"

	op "github.com/1password/onepassword-sdk-go"
)

type VaultInfo struct{ ID, Title string }

type Login struct {
	ID, Title, Username, Password, OneTimeCode, TOTPSecret string
	URLs                                                   []string
}

type Vaults interface {
	List(ctx context.Context) ([]VaultInfo, error)
	Create(ctx context.Context, name string) (VaultInfo, error)
	Logins(ctx context.Context, vault string) ([]Login, error)
	Get(ctx context.Context, vault, id string) (Login, error)
	Save(ctx context.Context, vault string, l Login) (string, error)
}

// What an SDK error becomes; its own text never leaves sdkErr.
var (
	errAuth     = errors.New("invalid token")
	errDenied   = errors.New("not allowed")
	errNotFound = errors.New("not found")
	errDown     = errors.New("unreachable")
)

// ponytail: the SDK's errors are plain strings but for a few types, so they are told apart by
// their words; checked against a real token in S4.
func sdkErr(err error) error {
	if err == nil {
		return nil
	}
	var expired *op.AuthExpiredError
	m := strings.ToLower(err.Error())
	has := func(words ...string) bool {
		for _, w := range words {
			if strings.Contains(m, w) {
				return true
			}
		}
		return false
	}
	switch {
	case errors.As(err, &expired):
		return errAuth
	case has("permission", "forbidden", "not authorized", "not allowed"):
		return errDenied
	case has("token", "unauthorized", "unauthenticated", "auth"):
		return errAuth
	case has("not found", "does not exist"):
		return errNotFound
	default:
		return errDown
	}
}

// note is the one line Settings shows under the vault field.
func note(err error, hasToken bool) string {
	switch {
	case !hasToken:
		return "No token yet"
	case err == nil:
		return "Connected"
	case errors.Is(err, errAuth):
		return "Invalid token"
	default:
		return "1Password unreachable"
	}
}

type sdkVault struct{ c *op.Client }

func openSDK(ctx context.Context, token string) (Vaults, error) {
	c, err := op.NewClient(ctx, op.WithServiceAccountToken(token), op.WithIntegrationInfo("wai-1password", version))
	if err != nil {
		return nil, sdkErr(err)
	}
	return sdkVault{c}, nil
}

func (s sdkVault) List(ctx context.Context) ([]VaultInfo, error) {
	vs, err := s.c.Vaults().List(ctx)
	if err != nil {
		return nil, sdkErr(err)
	}
	out := make([]VaultInfo, 0, len(vs))
	for _, v := range vs {
		out = append(out, VaultInfo{v.ID, v.Title})
	}
	return out, nil
}

func (s sdkVault) Create(ctx context.Context, name string) (VaultInfo, error) {
	v, err := s.c.Vaults().Create(ctx, op.VaultCreateParams{Title: name})
	if err != nil {
		return VaultInfo{}, sdkErr(err)
	}
	return VaultInfo{v.ID, v.Title}, nil
}

// Logins reads every login in the vault: the list has no usernames, so one GetAll follows.
// ponytail: two calls per find_logins; cache if S4 hits the rate limits.
func (s sdkVault) Logins(ctx context.Context, vault string) ([]Login, error) {
	list, err := s.c.Items().List(ctx, vault)
	if err != nil {
		return nil, sdkErr(err)
	}
	var ids []string
	for _, o := range list {
		if o.Category == op.ItemCategoryLogin && o.State != op.ItemStateArchived {
			ids = append(ids, o.ID)
		}
	}
	if len(ids) == 0 {
		return nil, nil
	}
	all, err := s.c.Items().GetAll(ctx, vault, ids)
	if err != nil {
		return nil, sdkErr(err)
	}
	var out []Login
	for _, r := range all.IndividualResponses {
		if r.Content != nil {
			out = append(out, login(*r.Content))
		}
	}
	return out, nil
}

func (s sdkVault) Get(ctx context.Context, vault, id string) (Login, error) {
	it, err := s.c.Items().Get(ctx, vault, id)
	if err != nil {
		return Login{}, sdkErr(err)
	}
	return login(it), nil
}

// Save creates the login, or rewrites the item `l.ID` with l's values.
func (s sdkVault) Save(ctx context.Context, vault string, l Login) (string, error) {
	if l.ID == "" {
		it, err := s.c.Items().Create(ctx, op.ItemCreateParams{
			Category: op.ItemCategoryLogin, VaultID: vault, Title: l.Title,
			Fields: fill(nil, l), Websites: websites(l.URLs, nil),
		})
		return it.ID, sdkErr(err)
	}
	it, err := s.c.Items().Get(ctx, vault, l.ID)
	if err != nil {
		return "", sdkErr(err)
	}
	it.Title, it.Fields, it.Websites = l.Title, fill(it.Fields, l), websites(l.URLs, it.Websites)
	_, err = s.c.Items().Put(ctx, it)
	return l.ID, sdkErr(err)
}

func login(it op.Item) Login {
	l := Login{ID: it.ID, Title: it.Title}
	for _, f := range it.Fields {
		switch {
		case f.ID == "username":
			l.Username = f.Value
		case f.ID == "password":
			l.Password = f.Value
		case f.FieldType == op.ItemFieldTypeTOTP && l.TOTPSecret == "":
			l.TOTPSecret = f.Value
			if f.Details != nil && f.Details.OTP() != nil && f.Details.OTP().Code != nil {
				l.OneTimeCode = *f.Details.OTP().Code
			}
		}
	}
	for _, w := range it.Websites {
		l.URLs = append(l.URLs, w.URL)
	}
	return l
}

// fill sets the username, password and (when l has one) one-time password fields, adding the missing ones.
func fill(fs []op.ItemField, l Login) []op.ItemField {
	set := func(match func(op.ItemField) bool, f op.ItemField) {
		for i := range fs {
			if match(fs[i]) {
				fs[i].Value = f.Value
				return
			}
		}
		fs = append(fs, f)
	}
	set(func(f op.ItemField) bool { return f.ID == "username" },
		op.ItemField{ID: "username", Title: "username", FieldType: op.ItemFieldTypeText, Value: l.Username})
	set(func(f op.ItemField) bool { return f.ID == "password" },
		op.ItemField{ID: "password", Title: "password", FieldType: op.ItemFieldTypeConcealed, Value: l.Password})
	if l.TOTPSecret != "" {
		set(func(f op.ItemField) bool { return f.FieldType == op.ItemFieldTypeTOTP },
			op.ItemField{ID: "onetimepassword", Title: "one-time password", FieldType: op.ItemFieldTypeTOTP, Value: l.TOTPSecret})
	}
	return fs
}

// websites keeps the entries of old whose URL stays, and adds the new ones.
func websites(urls []string, old []op.Website) []op.Website {
	out := []op.Website{}
	for _, u := range urls {
		w := op.Website{URL: u, Label: "website", AutofillBehavior: op.AutofillBehaviorAnywhereOnWebsite}
		for _, o := range old {
			if o.URL == u {
				w = o
			}
		}
		out = append(out, w)
	}
	return out
}
