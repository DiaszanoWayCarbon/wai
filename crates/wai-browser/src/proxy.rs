//! Scoped CDP proxy: an agent connects with its session's token and sees only that session's page.

use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use serde_json::{Value, json};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

/// Where a token's page lives: CEF's debug port and the page's CDP target id.
pub struct Upstream {
    pub debug_port: u16,
    pub target: String,
}

pub enum ProxyEvent {
    /// An agent connected with `token`; answer with its session's page or refuse.
    Connect {
        token: String,
        reply: mpsc::Sender<Result<Upstream, String>>,
    },
    Closed {
        token: String,
    },
    /// Where `token`'s agent put its mouse.
    Pointer {
        token: String,
        pointer: Pointer,
    },
}

/// The agent's mouse on its page, in CSS pixels from the page's top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    Move {
        x: f32,
        y: f32,
    },
    /// The element under the agent's last press.
    Ring {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
}

pub struct Proxy {
    port: u16,
    held: Arc<Mutex<HashSet<String>>>,
}

impl Proxy {
    /// Listens on `127.0.0.1:0`; each connection runs on its own thread.
    pub fn start() -> io::Result<(Proxy, async_channel::Receiver<ProxyEvent>)> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let held = Arc::new(Mutex::new(HashSet::new()));
        let (events, rx) = async_channel::unbounded();
        let shared = held.clone();
        std::thread::Builder::new()
            .name("wai-browser-proxy".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (events, held) = (events.clone(), shared.clone());
                    std::thread::spawn(move || connection(stream, events, held));
                }
            })?;
        Ok((Proxy { port, held }, rx))
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// While held, the token's agent messages wait unread (Take Control).
    pub fn hold(&self, token: &str, held: bool) {
        let mut set = self.held.lock().unwrap();
        if held {
            set.insert(token.to_string());
        } else {
            set.remove(token);
        }
    }
}

/// Generous limits: screenshots come back as one base64 frame.
fn config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(512 << 20))
        .max_frame_size(None)
}

fn connection(
    stream: TcpStream,
    events: async_channel::Sender<ProxyEvent>,
    held: Arc<Mutex<HashSet<String>>>,
) {
    let mut token = String::new();
    let mut upstream = None;
    // tungstenite's callback type fixes the error's size.
    #[allow(clippy::result_large_err)]
    let callback = |req: &Request, res: Response| -> Result<Response, ErrorResponse> {
        token = req.uri().path().trim_start_matches('/').to_string();
        let (reply, answer) = mpsc::channel();
        let asked = events.send_blocking(ProxyEvent::Connect {
            token: token.clone(),
            reply,
        });
        match asked
            .ok()
            .and_then(|_| answer.recv_timeout(Duration::from_secs(15)).ok())
        {
            Some(Ok(found)) => {
                upstream = Some(found);
                Ok(res)
            }
            Some(Err(why)) => Err(refuse(why)),
            None => Err(refuse("wai did not answer".into())),
        }
    };
    let Ok(mut agent) = tungstenite::accept_hdr_with_config(stream, callback, Some(config()))
    else {
        return;
    };
    let Some(upstream) = upstream else { return };
    if let Ok(mut browser) = open_browser(upstream.debug_port) {
        relay(
            &mut agent,
            &mut browser,
            Scope::new(upstream.target),
            &token,
            &held,
            &events,
        );
        let _ = browser.close(None);
        let _ = browser.flush();
    }
    let _ = agent.close(None);
    let _ = agent.flush();
    let _ = events.send_blocking(ProxyEvent::Closed { token });
}

fn refuse(why: String) -> ErrorResponse {
    let mut res = ErrorResponse::new(Some(why));
    *res.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
    res
}

const POLL: Duration = Duration::from_millis(10);

/// CEF's browser endpoint, from `/json/version` on its debug port.
fn open_browser(port: u16) -> io::Result<WebSocket<TcpStream>> {
    let version = http_get(port, "/json/version")?;
    let url = serde_json::from_slice::<Value>(&version)
        .ok()
        .and_then(|v| v["webSocketDebuggerUrl"].as_str().map(str::to_owned))
        .ok_or_else(|| io::Error::other("no webSocketDebuggerUrl"))?;
    let stream = TcpStream::connect(("127.0.0.1", port))?;
    let (ws, _) = tungstenite::client::client_with_config(url, stream, Some(config()))
        .map_err(|e| io::Error::other(e.to_string()))?;
    ws.get_ref().set_read_timeout(Some(POLL))?;
    Ok(ws)
}

fn http_get(port: u16, path: &str) -> io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )?;
    let mut buf = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let n = stream.read(&mut chunk)?;
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok());
            let body = end + 4;
            if n == 0 || length.is_some_and(|len| buf.len() >= body + len) {
                let len = length.unwrap_or(buf.len() - body).min(buf.len() - body);
                return Ok(buf[body..body + len].to_vec());
            }
        } else if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
}

enum Got {
    Text(String),
    Nothing,
    Closed,
}

fn read(ws: &mut WebSocket<TcpStream>) -> Got {
    match ws.read() {
        Ok(Message::Text(text)) => Got::Text(text.to_string()),
        Ok(Message::Close(_)) => Got::Closed,
        Ok(_) => Got::Nothing,
        Err(tungstenite::Error::Io(e))
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            Got::Nothing
        }
        Err(_) => Got::Closed,
    }
}

fn relay(
    agent: &mut WebSocket<TcpStream>,
    browser: &mut WebSocket<TcpStream>,
    mut scope: Scope,
    token: &str,
    held: &Mutex<HashSet<String>>,
    events: &async_channel::Sender<ProxyEvent>,
) {
    if agent.get_ref().set_read_timeout(Some(POLL)).is_err() {
        return;
    }
    let send =
        |ws: &mut WebSocket<TcpStream>, value: Value| ws.send(Message::text(value.to_string()));
    loop {
        if !held.lock().unwrap().contains(token) {
            match read(agent) {
                Got::Text(text) => {
                    let Ok(value) = serde_json::from_str::<Value>(&text) else {
                        continue;
                    };
                    let sent = match scope.agent_sent(&value) {
                        Ok(own) => (own.into_iter())
                            .try_for_each(|own| send(browser, own))
                            .and_then(|_| browser.send(Message::text(text))),
                        Err(reply) => send(agent, reply),
                    };
                    if sent.is_err() {
                        return;
                    }
                }
                Got::Closed => return,
                Got::Nothing => {}
            }
        } else {
            std::thread::sleep(POLL);
        }
        match read(browser) {
            // ponytail: every browser message is parsed and re-serialized; forward the raw text when unchanged if large frames ever show up in profiles.
            Got::Text(text) => {
                let Ok(value) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let (to_agent, to_browser) = scope.browser_sent(value);
                for own in to_browser {
                    if send(browser, own).is_err() {
                        return;
                    }
                }
                if let Some(value) = to_agent
                    && send(agent, value).is_err()
                {
                    return;
                }
            }
            Got::Closed => return,
            Got::Nothing => {}
        }
        for pointer in scope.pointers.drain(..) {
            let token = token.to_string();
            let _ = events.send_blocking(ProxyEvent::Pointer { token, pointer });
        }
    }
}

/// Methods an agent may not call: they reach past its own page.
const REFUSED: [&str; 5] = [
    "Browser.close",
    "Target.closeTarget",
    "Target.createTarget",
    "Target.createBrowserContext",
    "Target.disposeBrowserContext",
];

/// What a press means to hit: the ring goes around it rather than around the text inside it.
const CLICKABLE: &str = "a,button,input,select,textarea,label,summary,[role=button],[role=link],\
[role=checkbox],[role=radio],[role=switch],[role=tab],[role=menuitem],[role=option]";

/// `[left, top, width, height]` from the page.
fn ring(value: &Value) -> Option<Pointer> {
    let [x, y, width, height] = value.as_array()?.as_slice() else {
        return None;
    };
    let n = |v: &Value| v.as_f64().map(|n| n as f32);
    Some(Pointer::Ring {
        x: n(x)?,
        y: n(y)?,
        width: n(width)?,
        height: n(height)?,
    })
}

/// The proxy's filter, pure JSON: what the agent may send and see.
struct Scope {
    /// The session's page.
    target: String,
    /// The page and the children attached through its sessions.
    targets: HashSet<String>,
    /// CDP sessions on those targets.
    sessions: HashSet<String>,
    /// Ids of the proxy's own commands; their replies are swallowed.
    pending: HashSet<u64>,
    /// Agent `Target.getTargets` calls whose replies get filtered.
    listing: HashSet<u64>,
    /// The proxy's own element lookups under an agent press; their replies become rings.
    rings: HashSet<u64>,
    /// The agent's mouse, for wai to draw.
    pointers: Vec<Pointer>,
    next_own_id: u64,
}

impl Scope {
    fn new(target: String) -> Self {
        Self {
            targets: HashSet::from([target.clone()]),
            target,
            sessions: HashSet::new(),
            pending: HashSet::new(),
            listing: HashSet::new(),
            rings: HashSet::new(),
            pointers: Vec::new(),
            // Far above the agent's own counter, and inside i32: Chromium refuses larger ids.
            next_own_id: 1 << 30,
        }
    }

    /// `Ok` carries the proxy's own commands to send first; `Err` the error reply for a command
    /// that must not reach the browser.
    fn agent_sent(&mut self, msg: &Value) -> Result<Vec<Value>, Value> {
        let method = msg["method"].as_str().unwrap_or_default();
        let session = msg["sessionId"].as_str();
        let target = msg["params"]["targetId"].as_str();
        let why = if REFUSED.contains(&method) {
            Some(format!("{method} is not allowed in wai's browser"))
        } else if session.is_some_and(|s| !self.sessions.contains(s)) {
            Some("No session with given id".into())
        } else if target.is_some_and(|t| !self.targets.contains(t)) {
            Some("No target with given id found".into())
        } else {
            None
        };
        if let Some(message) = why {
            let mut reply = json!({"id": msg["id"], "error": {"code": -32000, "message": message}});
            if let Some(s) = session {
                reply["sessionId"] = s.into();
            }
            return Err(reply);
        }
        if method == "Target.getTargets"
            && let Some(id) = msg["id"].as_u64()
        {
            self.listing.insert(id);
        }
        Ok(self.agent_mouse(msg))
    }

    /// Notes where an agent's mouse event lands; a press also asks the page which element is
    /// under it, before the press can change the page.
    fn agent_mouse(&mut self, msg: &Value) -> Vec<Value> {
        let params = &msg["params"];
        let (Some(x), Some(y)) = (params["x"].as_f64(), params["y"].as_f64()) else {
            return vec![];
        };
        if msg["method"] != "Input.dispatchMouseEvent" {
            return vec![];
        }
        self.pointers.push(Pointer::Move {
            x: x as f32,
            y: y as f32,
        });
        let Some(session) = msg["sessionId"].as_str() else {
            return vec![];
        };
        if params["type"] != "mousePressed" {
            return vec![];
        }
        let id = self.own_id();
        self.rings.insert(id);
        let expression = format!(
            "(() => {{ const e = document.elementFromPoint({x}, {y}); \
             const t = e && (e.closest('{CLICKABLE}') || e); \
             const r = t && t.getBoundingClientRect(); \
             return r ? [r.left, r.top, r.width, r.height] : null; }})()"
        );
        vec![
            json!({"id": id, "method": "Runtime.evaluate", "sessionId": session,
            "params": {"expression": expression, "returnByValue": true}}),
        ]
    }

    /// What reaches the agent, and the proxy's own commands for the browser.
    fn browser_sent(&mut self, mut msg: Value) -> (Option<Value>, Vec<Value>) {
        if let Some(id) = msg["id"].as_u64() {
            if self.pending.remove(&id) {
                if self.rings.remove(&id)
                    && let Some(ring) = ring(&msg["result"]["result"]["value"])
                {
                    self.pointers.push(ring);
                }
                return (None, vec![]);
            }
            if self.listing.remove(&id)
                && let Some(infos) = msg["result"]["targetInfos"].as_array_mut()
            {
                infos.retain(|t| self.allowed(&t["targetId"]));
            }
        }
        let in_session = match msg["sessionId"].as_str() {
            Some(s) if !self.sessions.contains(s) => return (None, vec![]),
            Some(_) => true,
            None => false,
        };
        let params = &msg["params"];
        match msg["method"].as_str().unwrap_or_default() {
            "Target.attachedToTarget" => {
                let child = params["sessionId"].as_str().unwrap_or_default().to_string();
                let target = params["targetInfo"]["targetId"]
                    .as_str()
                    .unwrap_or_default();
                if in_session || target == self.target {
                    self.targets.insert(target.to_string());
                    self.sessions.insert(child);
                    return (Some(msg), vec![]);
                }
                // Someone else's target: let it run and let go of it.
                let mut own = Vec::new();
                if params["waitingForDebugger"].as_bool() == Some(true) {
                    own.push(json!({"id": self.own_id(), "method": "Runtime.runIfWaitingForDebugger", "sessionId": child}));
                }
                own.push(json!({"id": self.own_id(), "method": "Target.detachFromTarget", "params": {"sessionId": child}}));
                (None, own)
            }
            "Target.detachedFromTarget" => {
                let gone = params["sessionId"].as_str().unwrap_or_default();
                (self.sessions.remove(gone).then_some(msg), vec![])
            }
            "Target.targetCreated" | "Target.targetInfoChanged" => (
                self.allowed(&params["targetInfo"]["targetId"])
                    .then_some(msg),
                vec![],
            ),
            "Target.targetDestroyed" | "Target.targetCrashed" => {
                (self.allowed(&params["targetId"]).then_some(msg), vec![])
            }
            _ => (Some(msg), vec![]),
        }
    }

    fn allowed(&self, target: &Value) -> bool {
        target.as_str().is_some_and(|t| self.targets.contains(t))
    }

    fn own_id(&mut self) -> u64 {
        self.next_own_id += 1;
        self.pending.insert(self.next_own_id);
        self.next_own_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A stand-in for CEF: `/json/version` over HTTP, then a browser socket answering `Target.getTargets`.
    fn fake_browser() -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut incoming = listener.incoming().flatten();
            let mut http = incoming.next().unwrap();
            let mut buf = [0; 1024];
            let _ = http.read(&mut buf).unwrap();
            let body =
                format!(r#"{{"webSocketDebuggerUrl":"ws://127.0.0.1:{port}/devtools/browser/x"}}"#);
            write!(
                http,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            let mut ws = tungstenite::accept(incoming.next().unwrap()).unwrap();
            while let Ok(Message::Text(text)) = ws.read() {
                let msg: Value = serde_json::from_str(&text).unwrap();
                let infos =
                    json!([{"targetId": "P", "type": "page"}, {"targetId": "B", "type": "page"}]);
                let reply = json!({"id": msg["id"], "result": {"targetInfos": infos}});
                ws.send(Message::text(reply.to_string())).unwrap();
            }
        });
        port
    }

    #[test]
    fn end_to_end_with_a_fake_browser() {
        let browser = fake_browser();
        let (proxy, events) = Proxy::start().unwrap();
        std::thread::spawn(move || {
            while let Ok(event) = events.recv_blocking() {
                if let ProxyEvent::Connect { token, reply } = event {
                    let found = (token == "good").then(|| Upstream {
                        debug_port: browser,
                        target: "P".into(),
                    });
                    reply
                        .send(found.ok_or_else(|| "unknown token".to_string()))
                        .unwrap();
                }
            }
        });
        let url = format!("ws://127.0.0.1:{}/", proxy.port());
        match tungstenite::connect(format!("{url}bad")) {
            Err(tungstenite::Error::Http(res)) => assert_eq!(res.status(), 403),
            _ => panic!("a wrong token must be refused"),
        }
        let (mut agent, _) = tungstenite::connect(format!("{url}good")).unwrap();
        agent
            .send(Message::text(r#"{"id":1,"method":"Target.getTargets"}"#))
            .unwrap();
        let reply: Value = serde_json::from_str(agent.read().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(
            reply["result"]["targetInfos"],
            json!([{"targetId": "P", "type": "page"}])
        );
    }

    fn scope() -> Scope {
        Scope::new("P".into())
    }

    #[test]
    fn refuses_browser_close() {
        let err = scope()
            .agent_sent(&json!({"id": 3, "method": "Browser.close"}))
            .unwrap_err();
        assert_eq!(err["id"], 3);
        assert!(err["error"]["message"].is_string());
        for method in [
            "Target.closeTarget",
            "Target.createTarget",
            "Target.createBrowserContext",
            "Target.disposeBrowserContext",
        ] {
            assert!(
                scope()
                    .agent_sent(&json!({"id": 1, "method": method}))
                    .is_err()
            );
        }
        assert!(
            scope()
                .agent_sent(&json!({"id": 1, "method": "Browser.getVersion"}))
                .is_ok()
        );
    }

    #[test]
    fn refuses_other_session_ids() {
        let mut s = scope();
        let err = s
            .agent_sent(&json!({"id": 4, "method": "Runtime.evaluate", "sessionId": "B"}))
            .unwrap_err();
        assert_eq!(err["sessionId"], "B");
        assert!(
            s.agent_sent(&json!({"id": 5, "method": "Target.attachToTarget", "params": {"targetId": "OTHER", "flatten": true}}))
                .is_err()
        );
        assert!(
            s.agent_sent(&json!({"id": 6, "method": "Target.attachToTarget", "params": {"targetId": "P", "flatten": true}}))
                .is_ok()
        );
    }

    #[test]
    fn get_targets_shows_only_the_page() {
        let mut s = scope();
        s.agent_sent(&json!({"id": 7, "method": "Target.getTargets"}))
            .unwrap();
        let (to_agent, to_browser) = s.browser_sent(json!({"id": 7, "result": {"targetInfos": [
            {"targetId": "P", "type": "page"},
            {"targetId": "OTHER", "type": "page"},
            {"targetId": "SW", "type": "service_worker"},
        ]}}));
        assert!(to_browser.is_empty());
        let infos = to_agent.unwrap()["result"]["targetInfos"].clone();
        assert_eq!(infos, json!([{"targetId": "P", "type": "page"}]));
    }

    #[test]
    fn attach_to_the_page_adds_its_session() {
        let mut s = scope();
        let event = json!({"method": "Target.attachedToTarget", "params": {
            "sessionId": "S1", "targetInfo": {"targetId": "P", "type": "page"}, "waitingForDebugger": false,
        }});
        let (to_agent, to_browser) = s.browser_sent(event.clone());
        assert_eq!(to_agent, Some(event));
        assert!(to_browser.is_empty());
        assert!(
            s.agent_sent(&json!({"id": 8, "method": "Runtime.evaluate", "sessionId": "S1"}))
                .is_ok()
        );
    }

    #[test]
    fn hidden_paused_target_is_resumed_and_detached() {
        let mut s = scope();
        let (to_agent, to_browser) = s.browser_sent(json!({"method": "Target.attachedToTarget", "params": {
            "sessionId": "H", "targetInfo": {"targetId": "OTHER", "type": "page"}, "waitingForDebugger": true,
        }}));
        assert_eq!(to_agent, None);
        assert_eq!(to_browser.len(), 2);
        assert_eq!(to_browser[0]["method"], "Runtime.runIfWaitingForDebugger");
        assert_eq!(to_browser[0]["sessionId"], "H");
        assert_eq!(to_browser[1]["method"], "Target.detachFromTarget");
        assert_eq!(to_browser[1]["params"]["sessionId"], "H");
        for own in &to_browser {
            assert!(
                own["id"].as_i64().is_some_and(|id| id <= i32::MAX.into()),
                "Chromium refuses ids past i32: {own}"
            );
            let reply = json!({"id": own["id"], "result": {}, "sessionId": own["sessionId"]});
            assert_eq!(s.browser_sent(reply), (None, vec![]));
        }
        assert!(
            s.agent_sent(&json!({"id": 9, "method": "Runtime.evaluate", "sessionId": "H"}))
                .is_err()
        );
    }

    #[test]
    fn child_of_the_page_is_kept() {
        let mut s = scope();
        s.browser_sent(json!({"method": "Target.attachedToTarget", "params": {
            "sessionId": "S1", "targetInfo": {"targetId": "P", "type": "page"}, "waitingForDebugger": false,
        }}));
        let child = json!({"method": "Target.attachedToTarget", "sessionId": "S1", "params": {
            "sessionId": "C1", "targetInfo": {"targetId": "F1", "type": "iframe"}, "waitingForDebugger": true,
        }});
        assert_eq!(s.browser_sent(child.clone()), (Some(child), vec![]));
        assert!(
            s.agent_sent(
                &json!({"id": 10, "method": "Runtime.runIfWaitingForDebugger", "sessionId": "C1"})
            )
            .is_ok()
        );
        let detached = json!({"method": "Target.detachedFromTarget", "sessionId": "S1", "params": {"sessionId": "C1"}});
        assert_eq!(s.browser_sent(detached.clone()), (Some(detached), vec![]));
        assert!(
            s.agent_sent(&json!({"id": 11, "method": "Runtime.evaluate", "sessionId": "C1"}))
                .is_err()
        );
    }

    /// A scope whose page is attached as session `S1`.
    fn attached() -> Scope {
        let mut s = scope();
        s.browser_sent(json!({"method": "Target.attachedToTarget", "params": {
            "sessionId": "S1", "targetInfo": {"targetId": "P", "type": "page"}, "waitingForDebugger": false,
        }}));
        s
    }

    #[test]
    fn agent_press_rings_the_element_under_it() {
        let mut s = attached();
        let own = s
            .agent_sent(
                &json!({"id": 12, "method": "Input.dispatchMouseEvent", "sessionId": "S1",
                "params": {"type": "mousePressed", "x": 10.5, "y": 20, "button": "left"}}),
            )
            .unwrap();
        assert_eq!(s.pointers, [Pointer::Move { x: 10.5, y: 20. }]);
        assert_eq!(own.len(), 1, "asked before the press reaches the page");
        assert_eq!(own[0]["method"], "Runtime.evaluate");
        assert_eq!(own[0]["sessionId"], "S1");
        let expression = own[0]["params"]["expression"].as_str().unwrap();
        assert!(
            expression.contains("elementFromPoint(10.5, 20)"),
            "{expression}"
        );
        let reply = json!({"id": own[0]["id"], "sessionId": "S1",
            "result": {"result": {"type": "object", "value": [1, 2, 30, 40]}}});
        assert_eq!(
            s.browser_sent(reply),
            (None, vec![]),
            "the agent never sees it"
        );
        assert_eq!(
            s.pointers[1],
            Pointer::Ring {
                x: 1.,
                y: 2.,
                width: 30.,
                height: 40.
            }
        );
    }

    #[test]
    fn agent_move_only_moves_the_mouse() {
        let mut s = attached();
        let own = s
            .agent_sent(
                &json!({"id": 13, "method": "Input.dispatchMouseEvent", "sessionId": "S1",
                "params": {"type": "mouseMoved", "x": 5, "y": 6}}),
            )
            .unwrap();
        assert!(own.is_empty());
        assert_eq!(s.pointers, [Pointer::Move { x: 5., y: 6. }]);
    }

    #[test]
    fn press_on_nothing_rings_nothing() {
        let mut s = attached();
        let own = s
            .agent_sent(
                &json!({"id": 14, "method": "Input.dispatchMouseEvent", "sessionId": "S1",
                "params": {"type": "mousePressed", "x": 5, "y": 6}}),
            )
            .unwrap();
        let reply = json!({"id": own[0]["id"], "sessionId": "S1",
            "result": {"result": {"type": "object", "subtype": "null", "value": null}}});
        assert_eq!(s.browser_sent(reply), (None, vec![]));
        assert_eq!(s.pointers, [Pointer::Move { x: 5., y: 6. }]);
    }

    #[test]
    fn target_events_for_other_targets_are_dropped() {
        let mut s = scope();
        for event in [
            json!({"method": "Target.targetCreated", "params": {"targetInfo": {"targetId": "OTHER"}}}),
            json!({"method": "Target.targetInfoChanged", "params": {"targetInfo": {"targetId": "OTHER"}}}),
            json!({"method": "Target.targetDestroyed", "params": {"targetId": "OTHER"}}),
            json!({"method": "Target.detachedFromTarget", "params": {"sessionId": "H"}}),
            json!({"method": "Page.loadEventFired", "sessionId": "H", "params": {}}),
        ] {
            assert_eq!(s.browser_sent(event), (None, vec![]));
        }
        let mine = json!({"method": "Target.targetInfoChanged", "params": {"targetInfo": {"targetId": "P"}}});
        assert_eq!(s.browser_sent(mine.clone()), (Some(mine), vec![]));
    }
}
