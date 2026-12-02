package main

import (
	crand "crypto/rand"
	"encoding/hex"
	"encoding/json"
	"time"
)

// saveWait is how long a save_env_vars call waits for wai-waycarbon's envvars.save_result.
const saveWait = 60 * time.Second

// saveWaiting is a save_env_vars call parked until its result arrives or until passes.
type saveWaiting struct {
	reply chan<- bridgeReply
	until time.Time
}

// saveEnvVars emits the user's order to wai-waycarbon and parks the reply; the main loop never waits.
// The values go only into the event: never logged, never in argv.
func (s *server) saveEnvVars(args json.RawMessage, reply chan<- bridgeReply) {
	var a struct {
		Env, Service string
		Values       map[string]string
		Why          string
	}
	if json.Unmarshal(args, &a) != nil {
		reply <- bridgeReply{Error: "values must be strings"}
		return
	}
	if a.Env == "" || a.Service == "" || len(a.Values) == 0 {
		reply <- bridgeReply{Error: "env, service and values are required"}
		return
	}
	b := make([]byte, 8)
	crand.Read(b)
	id := hex.EncodeToString(b)
	s.call("events/emit", node{"name": "envvars.save", "data": node{"id": id, "env": a.Env, "service": a.Service, "values": a.Values, "why": a.Why}})
	s.saves[id] = saveWaiting{reply, s.now().Add(saveWait)}
}

// gotSaveResult hands wai-waycarbon's result to the call parked under its id.
func (s *server) gotSaveResult(data json.RawMessage) {
	var r struct{ ID, Status, Error string }
	if json.Unmarshal(data, &r) != nil {
		return
	}
	w, ok := s.saves[r.ID]
	if !ok {
		return
	}
	delete(s.saves, r.ID)
	if r.Status == "failed" {
		w.reply <- bridgeReply{Error: r.Error}
		return
	}
	w.reply <- bridgeReply{Result: data}
}

// expireSaves answers the calls wai-waycarbon left unanswered.
func (s *server) expireSaves() {
	for id, w := range s.saves {
		if s.now().After(w.until) {
			delete(s.saves, id)
			w.reply <- bridgeReply{Error: "o wai-waycarbon não respondeu em 60 s (instalado e rodando?)"}
		}
	}
}
