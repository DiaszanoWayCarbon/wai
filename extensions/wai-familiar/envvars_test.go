package main

import (
	"fmt"
	"reflect"
	"regexp"
	"testing"
	"time"
)

const saveArgs = `{"env":"stg","service":"inventories","values":{"LOG_LEVEL":"debug"},"why":"pediu"}`

func (h *harness) saveResult(source, data string) {
	h.t.Helper()
	h.send(`{"jsonrpc":"2.0","method":"event/ext","params":{"source":"` + source + `","name":"envvars.save_result","data":` + data + `}}`)
}

func result(id, status, errText string) string {
	return fmt.Sprintf(`{"id":%q,"env":"stg","service":"inventories","status":%q,"added":[],"changed":["LOG_LEVEL"],"skipped":[],"error":%q}`, id, status, errText)
}

// parked starts a save and returns its id and reply.
func parked(t *testing.T, h *harness) (string, chan bridgeReply) {
	t.Helper()
	msgs, reply := h.bridged("save_env_vars", saveArgs)
	data, _ := paramsOf(find(msgs, "events/emit"))["data"].(map[string]any)
	id, _ := data["id"].(string)
	if id == "" {
		t.Fatalf("no emit %v", msgs)
	}
	return id, reply
}

func TestSaveEnvVarsEmitsAndWaits(t *testing.T) {
	h := petted(t)
	msgs, reply := h.bridged("save_env_vars", saveArgs)
	emit := find(msgs, "events/emit")
	p := paramsOf(emit)
	data, _ := p["data"].(map[string]any)
	id, _ := data["id"].(string)
	if p["name"] != "envvars.save" || !regexp.MustCompile(`^[0-9a-f]{16}$`).MatchString(id) {
		t.Fatalf("emit %v", msgs)
	}
	delete(data, "id")
	want := map[string]any{"env": "stg", "service": "inventories", "values": map[string]any{"LOG_LEVEL": "debug"}, "why": "pediu"}
	if !reflect.DeepEqual(data, want) {
		t.Errorf("data %v", data)
	}
	select {
	case r := <-reply:
		t.Fatalf("replied early %+v", r)
	default:
	}
	res := result(id, "saved", "")
	h.saveResult("wai-waycarbon", res)
	if r := got(t, reply); string(r.Result) != res || r.Error != "" {
		t.Errorf("reply %+v", r)
	}
}

func TestSaveEnvVarsFailedIsAnError(t *testing.T) {
	h := petted(t)
	id, reply := parked(t, h)
	h.saveResult("wai-waycarbon", result(id, "failed", "Sem sessão AWS SSO para o stg."))
	if r := got(t, reply); r.Error != "Sem sessão AWS SSO para o stg." || r.Result != nil {
		t.Errorf("reply %+v", r)
	}
}

func TestSaveEnvVarsTimesOut(t *testing.T) {
	h := petted(t)
	start := h.now
	id, reply := parked(t, h)
	h.now = start.Add(59 * time.Second)
	h.s.tick()
	select {
	case r := <-reply:
		t.Fatalf("replied early %+v", r)
	default:
	}
	h.now = start.Add(61 * time.Second)
	h.s.tick()
	if r := got(t, reply); r.Error != "o wai-waycarbon não respondeu em 60 s (instalado e rodando?)" {
		t.Errorf("reply %+v", r)
	}
	h.saveResult("wai-waycarbon", result(id, "saved", ""))
}

func TestSaveEnvVarsIgnoresOtherResults(t *testing.T) {
	h := petted(t)
	id, reply := parked(t, h)
	h.saveResult("wai-waycarbon", result("ffffffffffffffff", "saved", ""))
	h.saveResult("someone", result(id, "saved", ""))
	select {
	case r := <-reply:
		t.Fatalf("replied to a stranger %+v", r)
	default:
	}
	res := result(id, "drafted", "")
	h.saveResult("wai-waycarbon", res)
	if r := got(t, reply); string(r.Result) != res {
		t.Errorf("reply %+v", r)
	}
}

func TestSaveEnvVarsNeedsArguments(t *testing.T) {
	h := petted(t)
	msgs, reply := h.bridged("save_env_vars", `{"env":"stg"}`)
	if find(msgs, "events/emit") != nil {
		t.Errorf("emitted %v", msgs)
	}
	if r := got(t, reply); r.Error != "env, service and values are required" {
		t.Errorf("reply %+v", r)
	}
}

func TestSaveEnvVarsRefusesNonStringValues(t *testing.T) {
	h := petted(t)
	msgs, reply := h.bridged("save_env_vars", `{"env":"stg","service":"inventories","values":{"A":"x","PORT":5432}}`)
	if find(msgs, "events/emit") != nil {
		t.Errorf("emitted %v", msgs)
	}
	if r := got(t, reply); r.Error != "values must be strings" {
		t.Errorf("reply %+v", r)
	}
}
