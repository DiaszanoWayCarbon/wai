package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"reflect"
	"strings"
	"testing"
)

type fakeVault struct {
	vaults    []VaultInfo
	logins    map[string][]Login // by vault id
	createErr error
	next      int
}

func (f *fakeVault) List(context.Context) ([]VaultInfo, error) { return f.vaults, nil }

func (f *fakeVault) Create(_ context.Context, name string) (VaultInfo, error) {
	if f.createErr != nil {
		return VaultInfo{}, f.createErr
	}
	v := VaultInfo{ID: fmt.Sprintf("v%d", len(f.vaults)+1), Title: name}
	f.vaults = append(f.vaults, v)
	return v, nil
}

func (f *fakeVault) Logins(_ context.Context, vault string) ([]Login, error) {
	return f.logins[vault], nil
}

func (f *fakeVault) Get(_ context.Context, vault, id string) (Login, error) {
	for _, l := range f.logins[vault] {
		if l.ID == id {
			return l, nil
		}
	}
	return Login{}, errNotFound
}

func (f *fakeVault) Save(_ context.Context, vault string, l Login) (string, error) {
	if l.ID == "" {
		f.next++
		l.ID = fmt.Sprintf("i%d", f.next)
		f.logins[vault] = append(f.logins[vault], l)
		return l.ID, nil
	}
	for i := range f.logins[vault] {
		if f.logins[vault][i].ID == l.ID {
			f.logins[vault][i] = l
		}
	}
	return l.ID, nil
}

func staging() *fakeVault {
	return &fakeVault{
		vaults: []VaultInfo{{ID: "v1", Title: "Agent"}},
		logins: map[string][]Login{"v1": {
			{ID: "b", Title: "B staging", Username: "b@x", Password: "pb", URLs: []string{"https://staging.example.com"}},
			{ID: "a", Title: "A staging", Username: "a@x", Password: "pa", URLs: []string{"https://staging.example.com/login"}},
			{ID: "c", Title: "C other", Username: "c@x", Password: "pc", OneTimeCode: "123456", URLs: []string{"https://other.com"}},
		}},
	}
}

// run calls a tool and returns its result as JSON, the way the agent sees it.
func run(t *testing.T, b toolbox, tool, args string) (any, error) {
	t.Helper()
	res, err := b.call(context.Background(), tool, json.RawMessage(args))
	if err != nil {
		return nil, err
	}
	raw, _ := json.Marshal(res)
	var out any
	json.Unmarshal(raw, &out)
	return out, nil
}

func titles(t *testing.T, res any) []string {
	t.Helper()
	var got []string
	for _, l := range res.([]any) {
		l := l.(map[string]any)
		if _, ok := l["password"]; ok {
			t.Errorf("find_logins leaks the password: %v", l)
		}
		got = append(got, l["title"].(string))
	}
	return got
}

func TestMatchHost(t *testing.T) {
	for _, c := range []struct {
		query, item string
		want        bool
	}{
		{"https://staging.example.com/login", "https://staging.example.com", true},
		{"Staging.Example.com/login", "https://staging.example.com", true},
		{"app.staging.example.com", "https://staging.example.com", true},
		{"example.com", "https://staging.example.com", false},
		{"localhost:3000", "http://localhost:3000", true},
		{"localhost:4000", "http://localhost:3000", false},
		{"localhost:4000", "http://localhost", true},
	} {
		if got := matchHost(c.query, c.item); got != c.want {
			t.Errorf("matchHost(%q, %q) = %v", c.query, c.item, got)
		}
	}
}

func TestFindLoginsSortedByTitle(t *testing.T) {
	res, err := run(t, toolbox{v: staging()}, "find_logins", `{"url":"https://staging.example.com/login"}`)
	if err != nil {
		t.Fatal(err)
	}
	if got := titles(t, res); !reflect.DeepEqual(got, []string{"A staging", "B staging"}) {
		t.Errorf("titles %v", got)
	}
	first := res.([]any)[0].(map[string]any)
	if first["id"] != "a" || first["username"] != "a@x" || first["urls"] == nil {
		t.Errorf("first %v", first)
	}
}

func TestFindLoginsWithoutURLListsAll(t *testing.T) {
	res, err := run(t, toolbox{v: staging()}, "find_logins", `{}`)
	if err != nil {
		t.Fatal(err)
	}
	if got := titles(t, res); !reflect.DeepEqual(got, []string{"A staging", "B staging", "C other"}) {
		t.Errorf("titles %v", got)
	}
}

func TestGetLoginReturnsCode(t *testing.T) {
	res, err := run(t, toolbox{v: staging()}, "get_login", `{"id":"c"}`)
	if err != nil {
		t.Fatal(err)
	}
	got := res.(map[string]any)
	if got["username"] != "c@x" || got["password"] != "pc" || got["one_time_code"] != "123456" || got["urls"] == nil {
		t.Errorf("get_login %v", got)
	}
	if _, err := run(t, toolbox{v: staging()}, "get_login", `{"id":"zz"}`); err == nil || !strings.Contains(err.Error(), "zz") {
		t.Errorf("missing login: %v", err)
	}
}

func TestSaveLoginPatchesOnlyGivenFields(t *testing.T) {
	f := staging()
	res, err := run(t, toolbox{v: f}, "save_login", `{"id":"a","password":"pa2"}`)
	if err != nil || res.(map[string]any)["id"] != "a" {
		t.Fatalf("save_login %v %v", res, err)
	}
	got, _ := f.Get(context.Background(), "v1", "a")
	want := Login{ID: "a", Title: "A staging", Username: "a@x", Password: "pa2", URLs: []string{"https://staging.example.com/login"}}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("patched %+v", got)
	}

	res, err = run(t, toolbox{v: f}, "save_login", `{"title":"New","url":"https://new.example.com","username":"n","password":"pn","totp_secret":"JBSWY3DPEHPK3PXP"}`)
	if err != nil {
		t.Fatal(err)
	}
	got, _ = f.Get(context.Background(), "v1", res.(map[string]any)["id"].(string))
	want = Login{ID: got.ID, Title: "New", Username: "n", Password: "pn", TOTPSecret: "JBSWY3DPEHPK3PXP", URLs: []string{"https://new.example.com"}}
	if got.ID == "" || !reflect.DeepEqual(got, want) {
		t.Errorf("created %+v", got)
	}
}

func TestCreateVaultWithoutPermission(t *testing.T) {
	f := &fakeVault{createErr: errDenied}
	if _, err := run(t, toolbox{v: f}, "create_vault", `{"name":"wai agent"}`); err == nil || err.Error() != "The token cannot create vaults" {
		t.Errorf("err %v", err)
	}
	f.createErr = nil
	res, err := run(t, toolbox{v: f}, "create_vault", `{"name":"wai agent"}`)
	if err != nil || res.(map[string]any)["id"] != "v1" {
		t.Errorf("create_vault %v %v", res, err)
	}
}

func TestNoVault(t *testing.T) {
	const want = "No vault: set one in Settings > 1Password or call create_vault"
	for _, vaults := range [][]VaultInfo{nil, {{ID: "v1"}, {ID: "v2"}}} {
		f := &fakeVault{vaults: vaults}
		if _, err := run(t, toolbox{v: f}, "find_logins", `{}`); err == nil || err.Error() != want {
			t.Errorf("%d vaults: %v", len(vaults), err)
		}
	}
}

func TestSingleVaultIsUsed(t *testing.T) {
	res, err := run(t, toolbox{v: staging()}, "find_logins", `{"url":"other.com"}`)
	if err != nil {
		t.Fatal(err)
	}
	if got := titles(t, res); !reflect.DeepEqual(got, []string{"C other"}) {
		t.Errorf("titles %v", got)
	}
}

func TestMissingVaultIsAnError(t *testing.T) {
	_, err := run(t, toolbox{v: staging(), vault: "v9"}, "find_logins", `{}`)
	if err == nil || err.Error() != "Vault v9 not found: pick one in Settings > 1Password" {
		t.Errorf("err %v", err)
	}
}

func TestNoteNeverEchoesError(t *testing.T) {
	notes := []string{"Connected", "No token yet", "Invalid token", "1Password unreachable"}
	for _, err := range []error{errors.New("ops_secret_token_text"), errAuth, errDown, errDenied, nil} {
		got := note(err, true)
		if !contains(notes, got) || strings.Contains(got, "ops_") {
			t.Errorf("note(%v) = %q", err, got)
		}
	}
	if got := note(nil, false); got != "No token yet" {
		t.Errorf("no token: %q", got)
	}
	if note(errAuth, true) != "Invalid token" || note(nil, true) != "Connected" || note(errDown, true) != "1Password unreachable" {
		t.Error("notes")
	}
}

func TestSDKErrorsMapWithoutTheirText(t *testing.T) {
	for msg, want := range map[string]error{
		"invalid service account token":                         errAuth,
		"you do not have permission to do that":                 errDenied,
		"item not found":                                        errNotFound,
		"dial tcp: lookup my.1password.com: no such host ops_x": errDown,
	} {
		if got := sdkErr(errors.New(msg)); got != want {
			t.Errorf("sdkErr(%q) = %v", msg, got)
		}
	}
	if sdkErr(nil) != nil {
		t.Error("nil")
	}
}

func contains(list []string, s string) bool {
	for _, x := range list {
		if x == s {
			return true
		}
	}
	return false
}
