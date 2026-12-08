//! The extension host against `wai-fake-ext` (see its flags in `src/bin/wai-fake-ext.rs`).

use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use serde_json::{Value, json};
use wai_ext::*;

fn run(limit: Duration, test: impl Future<Output = ()>) {
    smol::block_on(smol::future::or(test, async move {
        smol::Timer::after(limit).await;
        panic!("test timed out after {limit:?}");
    }))
}

/// The fake extension `fake` in `dir`, with panel `main`, run with `args`.
fn installed(dir: &Path, args: &[&str], granted: Vec<Permission>) -> Installed {
    let manifest = Manifest {
        api: None,
        id: ExtId::new("fake").unwrap(),
        name: "Fake".into(),
        version: "1.0.0".into(),
        description: None,
        requires: Requires::default(),
        contributes: Contributes {
            panels: vec![PanelSpec {
                id: "main".into(),
                title: "Main".into(),
                icon: None,
                location: PanelLocation::Sidebar,
                width: None,
                wide: false,
                frame: None,
            }],
            items: vec![ItemSpec {
                id: "prs".into(),
                bar: Bar::Bottom,
                title: "PRs".into(),
            }],
            settings: vec![
                SettingSpec {
                    key: "vault".into(),
                    kind: SettingKind::Select(SelectOptions::Dynamic),
                    label: "Vault".into(),
                    description: None,
                },
                SettingSpec {
                    key: "token".into(),
                    kind: SettingKind::Secret,
                    label: "Token".into(),
                    description: None,
                },
            ],
            ..Default::default()
        },
        process: Some(ProcessSpec {
            command: env!("CARGO_BIN_EXE_wai-fake-ext").into(),
            args: args.iter().map(|a| a.to_string()).collect(),
        }),
        permissions: granted.clone(),
    };
    Installed {
        manifest,
        dir: dir.to_path_buf(),
        data: dir.join("data"),
        enabled: true,
        granted,
    }
}

/// Collects events until `pred` matches; the matching event is the last one returned.
async fn until(rx: &Receiver<ExtEvent>, mut pred: impl FnMut(&ExtEvent) -> bool) -> Vec<ExtEvent> {
    let mut seen = Vec::new();
    loop {
        let event = rx.recv().await.expect("event channel closed");
        let done = pred(&event);
        seen.push(event);
        if done {
            return seen;
        }
    }
}

fn title(event: &ExtEvent) -> Option<&str> {
    match event {
        ExtEvent::Notify { title, .. } => Some(title),
        _ => None,
    }
}

/// The fake reports what wai sent as a notification: title, then the body as JSON.
async fn reported(rx: &Receiver<ExtEvent>, what: &str) -> Value {
    let events = until(rx, |e| title(e) == Some(what)).await;
    match events.last() {
        Some(ExtEvent::Notify { body, .. }) => serde_json::from_str(body).unwrap(),
        _ => unreachable!(),
    }
}

#[cfg(unix)]
fn wait_gone(pid: &str) {
    let alive = || {
        std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    while alive() {
        assert!(Instant::now() < deadline, "process {pid} still alive");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn initialize_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("fake");
    std::fs::create_dir_all(&dir).unwrap();
    let granted = vec![Permission::Process, Permission::Notify, Permission::Panels];
    let mut ext = installed(&dir, &[], granted);
    let data = tmp.path().join("data");
    ext.data = data.clone();
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, Path::new("/some/project"), json!({}));
        let first = rx.recv().await.unwrap();
        assert!(
            matches!(&first, ExtEvent::Ready { id } if id.as_str() == "fake"),
            "{first:?}"
        );

        let init = reported(&rx, "initialize").await;
        let dir = dir.to_str().unwrap();
        assert_eq!(
            init["params"],
            json!({
                "protocol": 1,
                "api": "1.21",
                "wai_version": env!("CARGO_PKG_VERSION"),
                "ext_id": "fake",
                "granted": ["process", "notify", "panels"],
                "project": "/some/project",
                "ext_dir": dir,
                "data_dir": data.to_str().unwrap(),
                "settings": {},
            })
        );
        assert_eq!(init["env_ext_dir"], dir);
        assert_eq!(init["env_ext_data"], data.to_str().unwrap());
        assert_eq!(init["env_ext_instance"], handle.instance());
        assert_eq!(init["params"]["data_dir"], data.to_str().unwrap());
        assert!(data.is_dir());
        // R18: never the extension's folder.
        assert_ne!(init["cwd"], dir);

        handle.run_command("hello");
        assert_eq!(reported(&rx, "command/run").await, json!({"id": "hello"}));
        handle.panel_action("main", "go", json!({"q": "x"}));
        assert_eq!(
            reported(&rx, "panel/action").await,
            json!({"panel": "main", "action_id": "go", "values": {"q": "x"}})
        );
        handle.notify_event(HostEvent::FileSaved {
            path: "/p/a.rs".into(),
        });
        assert_eq!(
            reported(&rx, "event/file_saved").await,
            json!({"path": "/p/a.rs"})
        );
    });
}

/// Two processes of one extension (two wai windows) get different instances, so their files
/// in the shared data folder do not collide.
#[test]
fn instances_differ() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("fake");
    std::fs::create_dir_all(&dir).unwrap();
    let ext = installed(&dir, &[], vec![Permission::Process]);
    run(Duration::from_secs(10), async {
        let (a, _ra) = ExtHandle::spawn(&ext, Path::new("/p"), json!({}));
        let (b, _rb) = ExtHandle::spawn(&ext, Path::new("/p"), json!({}));
        let pid = format!("{}-", std::process::id());
        assert!(a.instance().starts_with(&pid), "{}", a.instance());
        assert!(b.instance().starts_with(&pid), "{}", b.instance());
        assert_ne!(a.instance(), b.instance());
    });
}

/// A granted ext→host request reaches wai with a reply, and wai's answer reaches the extension.
#[test]
fn granted_call_gets_reply() {
    let tmp = tempfile::tempdir().unwrap();
    let granted = vec![
        Permission::Process,
        Permission::Notify,
        Permission::SessionsRead,
    ];
    let ext = installed(tmp.path(), &["--call", "sessions/list"], granted);
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let events = until(&rx, |e| matches!(e, ExtEvent::ListSessions { .. })).await;
        let Some(ExtEvent::ListSessions { reply }) = events.into_iter().last() else {
            unreachable!()
        };
        reply.send(Ok(json!([{"agent": "claude", "session": "s1"}])));
        let answer = reported(&rx, "reply").await;
        assert_eq!(answer["id"], 1);
        assert_eq!(
            answer["result"],
            json!([{"agent": "claude", "session": "s1"}])
        );
    });
}

/// `panel/open` reaches wai for a contributed panel only.
#[test]
fn panel_open_needs_a_known_panel() {
    let tmp = tempfile::tempdir().unwrap();
    let args = [
        "--call",
        r#"panel/open {"panel": "nope"}"#,
        "--call",
        r#"panel/open {"panel": "main"}"#,
    ];
    let granted = vec![Permission::Process, Permission::Notify, Permission::Panels];
    let ext = installed(tmp.path(), &args, granted);
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let events = until(&rx, |e| matches!(e, ExtEvent::OpenPanel { .. })).await;
        // The first call's error may come back before or after the second reaches wai.
        let mut replies: Vec<Value> = (events.iter())
            .filter_map(|e| match e {
                ExtEvent::Notify { title, body } if title == "reply" => {
                    serde_json::from_str(body).ok()
                }
                _ => None,
            })
            .collect();
        let Some(ExtEvent::OpenPanel { panel, reply }) = events.into_iter().last() else {
            unreachable!()
        };
        assert_eq!(panel, "main");
        reply.send(Ok(Value::Null));
        while replies.len() < 2 {
            replies.push(reported(&rx, "reply").await);
        }
        replies.sort_by_key(|r| r["id"].as_u64());
        assert_eq!(
            replies[0]["error"],
            json!({"code": -32602, "message": "unknown panel \"nope\""})
        );
        assert_eq!(
            (replies[1]["id"].clone(), replies[1]["result"].clone()),
            (json!(2), Value::Null)
        );
    });
}

/// Review Focus 1: every ext→host call and host→ext event is checked against the granted set.
#[test]
fn ungranted_call_denied() {
    let tmp = tempfile::tempdir().unwrap();
    let calls = [
        "sessions/list",
        "sessions/open",
        "sessions/prompt",
        "panel/render",
        "fs/read",
        "panel/open",
        "item/update",
    ];
    let args: Vec<&str> = calls.iter().flat_map(|c| ["--call", *c]).collect();
    let ext = installed(
        tmp.path(),
        &args,
        vec![Permission::Process, Permission::Notify],
    );
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let mut errors = HashMap::new();
        let events = until(&rx, |e| {
            if let ExtEvent::Notify { title, body } = e
                && title == "reply"
            {
                let reply: Value = serde_json::from_str(body).unwrap();
                errors.insert(reply["id"].as_u64().unwrap(), reply["error"].clone());
            }
            errors.len() == calls.len()
        })
        .await;
        let denied = |permission: &str| json!({"code": -32001, "message": format!("Permission denied: {permission}")});
        assert_eq!(errors[&1], denied("sessions:read"));
        assert_eq!(errors[&2], denied("sessions:control"));
        assert_eq!(errors[&3], denied("sessions:control"));
        assert_eq!(errors[&4], denied("panels"));
        assert_eq!(errors[&5]["code"], -32601);
        assert_eq!(errors[&6], denied("panels"));
        assert_eq!(errors[&7], denied("bar"));
        assert!(
            events
                .iter()
                .all(|e| matches!(e, ExtEvent::Ready { .. } | ExtEvent::Notify { .. })),
            "a denied call reached wai: {events:?}"
        );

        // Host → ext: nothing the extension may not see is sent.
        let (agent, session) = ("claude".to_string(), "s1".to_string());
        handle.notify_event(HostEvent::SessionState {
            agent: agent.clone(),
            session: session.clone(),
            state: "Working".into(),
        });
        handle.notify_event(HostEvent::TurnEnded {
            agent: agent.clone(),
            session: session.clone(),
            reason: "end_turn".into(),
        });
        handle.notify_event(HostEvent::SessionFocused {
            agent: Some(agent),
            session: Some(session),
        });
        handle.panel_action("main", "go", json!({}));
        handle.run_command("probe");
        let events = until(&rx, |e| title(e) == Some("command/run")).await;
        let leaked: Vec<_> = events.iter().filter_map(title).collect();
        assert_eq!(leaked, ["command/run"], "sent without permission");
    });
}

#[test]
fn panel_key_notification() {
    let tmp = tempfile::tempdir().unwrap();
    let granted = vec![Permission::Process, Permission::Notify, Permission::Panels];
    let ext = installed(tmp.path(), &[], granted);
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, Path::new("/p"), json!({}));
        handle.panel_key("office", "map", "up", true);
        assert_eq!(
            reported(&rx, "panel/key").await,
            json!({"panel": "office", "scene": "map", "key": "up", "repeat": true})
        );
        assert_eq!(reported(&rx, "panel/key id").await, json!(null));
    });
}

#[test]
fn panel_key_needs_panels() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = installed(
        tmp.path(),
        &[],
        vec![Permission::Process, Permission::Notify],
    );
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, Path::new("/p"), json!({}));
        handle.panel_key("office", "map", "up", false);
        handle.run_command("probe");
        let events = until(&rx, |e| title(e) == Some("command/run")).await;
        let seen: Vec<_> = events.iter().filter_map(title).collect();
        assert_eq!(
            seen,
            ["initialize", "command/run"],
            "sent without permission"
        );
    });
}

/// The fake's reports in its `--log` file, once `done` holds for them.
fn logged(log: &Path, mut done: impl FnMut(&[Value]) -> bool) -> Vec<Value> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = std::fs::read_to_string(log).unwrap_or_default();
        // Whole lines only: the fake may be writing the last one.
        let lines: Vec<Value> = (text.split_inclusive('\n').filter(|l| l.ends_with('\n')))
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        if done(&lines) {
            return lines;
        }
        assert!(Instant::now() < deadline, "timed out; logged: {lines:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `notify` needs its permission like the session methods (`ungranted_call_denied`): denied, it
/// never reaches wai. The fake reports to a file, since its `notify` reports are denied too.
#[test]
fn notify_denied_without_permission() {
    let tmp = tempfile::tempdir().unwrap();
    let log = tmp.path().join("log");
    let ext = installed(
        tmp.path(),
        &[
            "--log",
            log.to_str().unwrap(),
            "--call",
            r#"notify {"title": "hi", "body": "there"}"#,
        ],
        vec![Permission::Process],
    );
    let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
    let lines = logged(&log, |lines| lines.iter().any(|l| l["title"] == "reply"));
    let reply: Value = lines
        .iter()
        .find(|l| l["title"] == "reply")
        .map(|l| serde_json::from_str(l["body"].as_str().unwrap()).unwrap())
        .unwrap();
    assert_eq!(reply["id"], 1);
    assert_eq!(
        reply["error"],
        json!({"code": -32001, "message": "Permission denied: notify"})
    );
    let events: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
    assert!(
        events.iter().all(|e| matches!(e, ExtEvent::Ready { .. })),
        "a denied notify reached wai: {events:?}"
    );
}

fn text(text: &str) -> panel::Node {
    panel::Node::Text {
        text: text.into(),
        muted: false,
        mono: false,
        style: panel::TextStyle::Plain,
    }
}

/// At most 100 renders per second; the latest tree always arrives.
#[test]
fn flood_is_coalesced() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = installed(
        tmp.path(),
        &["--flood", "20000"],
        vec![Permission::Process, Permission::Panels],
    );
    run(Duration::from_secs(10), async {
        let start = Instant::now();
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let events = until(
            &rx,
            |e| matches!(e, ExtEvent::Render { tree, .. } if *tree == Ok(text("19999"))),
        )
        .await;
        let elapsed = start.elapsed();
        let renders: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                ExtEvent::Render { panel, tree } => Some((panel.as_str(), tree)),
                _ => None,
            })
            .collect();
        assert!(renders.iter().all(|(panel, _)| *panel == "main"));
        // Renders are at least 10 ms apart: n of them span (n - 1) * 10 ms.
        assert!(
            renders.len() as u128 <= elapsed.as_millis() / 10 + 1,
            "{} renders in {elapsed:?}",
            renders.len()
        );
    });
}

/// `item/update` reaches wai as the item's state.
#[test]
fn item_update_reaches_the_host() {
    let tmp = tempfile::tempdir().unwrap();
    let args = [
        "--call",
        r#"item/update {"item":"prs","text":"3 PRs","icon":"git-pull-request","tooltip":"2 green","tone":"warning"}"#,
    ];
    let ext = installed(
        tmp.path(),
        &args,
        vec![Permission::Process, Permission::Bar],
    );
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let events = until(&rx, |e| matches!(e, ExtEvent::Item { .. })).await;
        let Some(ExtEvent::Item { item, state }) = events.last() else {
            unreachable!()
        };
        assert_eq!(item, "prs");
        assert_eq!(
            *state,
            panel::ItemState {
                text: Some("3 PRs".into()),
                icon: Some("git-pull-request".into()),
                tooltip: Some("2 green".into()),
                tone: panel::Tone::Warning,
                card: None,
            }
        );
    });
}

/// `item/update` reaches wai for a contributed item only; one with neither text nor icon hides.
#[test]
fn item_update_needs_a_known_item() {
    let tmp = tempfile::tempdir().unwrap();
    let args = [
        "--call",
        r#"item/update {"item":"nope"}"#,
        "--call",
        r#"item/update {"item":"prs"}"#,
    ];
    let ext = installed(
        tmp.path(),
        &args,
        vec![Permission::Process, Permission::Notify, Permission::Bar],
    );
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let events = until(&rx, |e| matches!(e, ExtEvent::Item { .. })).await;
        let Some(ExtEvent::Item { item, state }) = events.last() else {
            unreachable!()
        };
        assert_eq!(item, "prs");
        assert!(!state.shown());
        let mut error = None;
        for event in &events {
            if let ExtEvent::Notify { title, body } = event
                && title == "reply"
            {
                error.get_or_insert(serde_json::from_str::<Value>(body).unwrap());
            }
        }
        let reply = match error {
            Some(reply) => reply,
            None => reported(&rx, "reply").await,
        };
        assert_eq!(reply["id"], 1);
        assert_eq!(
            reply["error"],
            json!({"code": -32602, "message": "unknown item \"nope\""})
        );
    });
}

/// `item/update` is coalesced like `panel/render`, and the last state lands.
#[test]
fn item_flood_is_coalesced() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = installed(
        tmp.path(),
        &["--flood-items", "20000"],
        vec![Permission::Process, Permission::Bar],
    );
    run(Duration::from_secs(10), async {
        let start = Instant::now();
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let events = until(
            &rx,
            |e| matches!(e, ExtEvent::Item { state, .. } if state.text.as_deref() == Some("19999")),
        )
        .await;
        let elapsed = start.elapsed();
        let items = events
            .iter()
            .filter(|e| matches!(e, ExtEvent::Item { .. }))
            .count();
        assert!(
            items as u128 <= elapsed.as_millis() / 10 + 1,
            "{items} items in {elapsed:?}"
        );
    });
}

/// `item/action` is sent only to an extension granted `bar`.
#[test]
fn item_action_needs_bar() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = installed(
        tmp.path(),
        &[],
        vec![Permission::Process, Permission::Notify],
    );
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        reported(&rx, "initialize").await;
        handle.item_action("prs");
        handle.run_command("x");
        let events = until(&rx, |e| title(e) == Some("command/run")).await;
        let sent: Vec<_> = events.iter().filter_map(title).collect();
        assert_eq!(sent, ["command/run"], "sent without permission");
    });
}

/// A tree still waiting for its render slot when the process ends is rendered, not lost.
#[test]
fn last_render_survives_exit() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = installed(
        tmp.path(),
        &["--flood", "50", "--exit"],
        vec![Permission::Process, Permission::Panels],
    );
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let mut last_trees = Vec::new();
        let mut tree = None;
        while let Ok(event) = rx.recv().await {
            match event {
                ExtEvent::Render { tree: t, .. } => tree = Some(t),
                ExtEvent::Ready { .. } => last_trees.extend(tree.take()),
                _ => {}
            }
        }
        last_trees.extend(tree);
        // Each of the 4 runs (the first and 3 restarts) ends on its last tree.
        assert_eq!(last_trees, vec![Ok(text("49")); 4]);
    });
}

/// A message above 4 MB is dropped with an error (its id unknown: null); the next one is read.
#[test]
fn oversized_message_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = installed(
        tmp.path(),
        &["--oversized"],
        vec![Permission::Process, Permission::Notify],
    );
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let events = until(&rx, |e| title(e) == Some("reply")).await;
        let titles: Vec<_> = events.iter().filter_map(title).collect();
        assert_eq!(titles, ["initialize", "after", "reply"]);
        let Some(ExtEvent::Notify { body, .. }) = events.last() else {
            unreachable!()
        };
        let reply: Value = serde_json::from_str(body).unwrap();
        assert_eq!(reply["id"], Value::Null);
        assert_eq!(
            reply["error"],
            json!({"code": -32600, "message": "Message larger than 4 MB"})
        );
    });
}

#[test]
fn initialize_timeout_marks_failed() {
    let tmp = tempfile::tempdir().unwrap();
    let pid_file = tmp.path().join("ext.pid");
    let ext = installed(
        tmp.path(),
        &["--no-init", "--pid-file", pid_file.to_str().unwrap()],
        vec![Permission::Process],
    );
    run(Duration::from_secs(20), async {
        let start = Instant::now();
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let event = rx.recv().await.unwrap();
        assert!(
            matches!(&event, ExtEvent::Failed { id, error }
                if id.as_str() == "fake" && error.contains("initialize")),
            "{event:?}"
        );
        assert!(start.elapsed() >= Duration::from_secs(10));
        assert!(rx.recv().await.is_err(), "nothing after Failed");
    });
    #[cfg(unix)]
    wait_gone(&std::fs::read_to_string(&pid_file).unwrap());
}

#[test]
fn crash_loop_stops_after_three() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = installed(tmp.path(), &["--crash"], vec![Permission::Process]);
    // a hang guard on four process starts, not a speed limit
    run(Duration::from_secs(30), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let mut events = Vec::new();
        while let Ok(event) = rx.recv().await {
            events.push(event);
        }
        let readies = events
            .iter()
            .filter(|e| matches!(e, ExtEvent::Ready { .. }))
            .count();
        assert_eq!(readies, 4, "the first run and 3 restarts: {events:?}");
        assert!(
            matches!(events.last(), Some(ExtEvent::Crashed { id, stderr_tail })
                if id.as_str() == "fake" && stderr_tail.contains("fake ext crashed")),
            "{events:?}"
        );
    });
}

/// The extension and what it started (its process group) are gone.
#[cfg(unix)]
#[test]
fn shutdown_kills_process() {
    let tmp = tempfile::tempdir().unwrap();
    let (pid_file, sleep_file) = (tmp.path().join("ext.pid"), tmp.path().join("sleep.pid"));
    let ext = installed(
        tmp.path(),
        &[
            "--pid-file",
            pid_file.to_str().unwrap(),
            "--spawn-sleep",
            sleep_file.to_str().unwrap(),
        ],
        vec![Permission::Process],
    );
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        until(&rx, |e| matches!(e, ExtEvent::Ready { .. })).await;

        handle.shutdown();
        wait_gone(&std::fs::read_to_string(&pid_file).unwrap());
        wait_gone(&std::fs::read_to_string(&sleep_file).unwrap());
        assert!(rx.recv().await.is_err(), "the channel closes");
    });
}

/// Events and replies until `n` replies came back, by id.
async fn until_replies(rx: &Receiver<ExtEvent>, n: usize) -> (Vec<ExtEvent>, HashMap<u64, Value>) {
    let mut replies = HashMap::new();
    let events = until(rx, |e| {
        if let ExtEvent::Notify { title, body } = e
            && title == "reply"
        {
            let reply: Value = serde_json::from_str(body).unwrap();
            replies.insert(reply["id"].as_u64().unwrap(), reply);
        }
        replies.len() == n
    })
    .await;
    (events, replies)
}

fn emitted(events: &[ExtEvent]) -> Vec<(&str, &Value)> {
    (events.iter())
        .filter_map(|e| match e {
            ExtEvent::Emit { name, data } => Some((name.as_str(), data)),
            _ => None,
        })
        .collect()
}

#[test]
fn emit_reaches_the_host() {
    let tmp = tempfile::tempdir().unwrap();
    let args = [
        "--call",
        r#"events/emit {"name": "pr.review", "data": {"n": 1}}"#,
        "--call",
        r#"events/emit {"name": "ping"}"#,
    ];
    let ext = installed(
        tmp.path(),
        &args,
        vec![Permission::Process, Permission::Notify],
    );
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let (events, replies) = until_replies(&rx, 2).await;
        assert_eq!(
            emitted(&events),
            [("pr.review", &json!({"n": 1})), ("ping", &Value::Null)]
        );
        assert_eq!(replies[&1]["result"], Value::Null);
        assert_eq!(replies[&2]["result"], Value::Null);
    });
}

/// Review Focus 2 and 3: the name and size boundaries.
#[test]
fn emit_checks_name_and_size() {
    let tmp = tempfile::tempdir().unwrap();
    let names = [
        "a".repeat(64),
        "a".repeat(65),
        "PR".into(),
        "pr review".into(),
        ".pr".into(),
        "-pr".into(),
    ];
    let big = |len| {
        format!(
            "events/emit {}",
            json!({"name": "big", "data": "x".repeat(len)})
        )
    };
    let mut calls: Vec<String> = (names.iter())
        .map(|n| format!("events/emit {}", json!({"name": n})))
        .collect();
    calls.push(big(16_382));
    // Windows caps a command line near 32 Ki characters: one 16 KiB payload per process.
    let spawn = |calls: &[String]| {
        let args: Vec<&str> = calls.iter().flat_map(|c| ["--call", c.as_str()]).collect();
        let ext = installed(
            tmp.path(),
            &args,
            vec![Permission::Process, Permission::Notify],
        );
        ExtHandle::spawn(&ext, tmp.path(), json!({}))
    };
    run(Duration::from_secs(10), async {
        let (_handle, rx) = spawn(&calls);
        let (events, replies) = until_replies(&rx, 7).await;
        let data = json!("x".repeat(16_382));
        assert_eq!(
            emitted(&events),
            [(names[0].as_str(), &Value::Null), ("big", &data)]
        );
        for id in [1u64, 7] {
            assert_eq!(replies[&id]["result"], Value::Null);
        }
        for (i, name) in names.iter().enumerate().skip(1) {
            assert_eq!(
                replies[&(i as u64 + 1)]["error"],
                json!({"code": -32602, "message": format!("invalid event name {name:?}")})
            );
        }

        let (_handle, rx) = spawn(&[big(16_383)]);
        let (events, replies) = until_replies(&rx, 1).await;
        assert!(emitted(&events).is_empty());
        assert_eq!(
            replies[&1]["error"],
            json!({"code": -32602, "message": "event data larger than 16 KiB"})
        );
    });
}

/// Review Focus 1: a notification has nowhere to report its error; it is dropped.
#[test]
fn emit_notification_with_bad_name_is_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let args = [
        "--notification",
        r#"events/emit {"name": "Bad"}"#,
        "--call",
        r#"events/emit {"name": "good"}"#,
    ];
    let ext = installed(
        tmp.path(),
        &args,
        vec![Permission::Process, Permission::Notify],
    );
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let (events, replies) = until_replies(&rx, 1).await;
        assert_eq!(emitted(&events), [("good", &Value::Null)]);
        assert_eq!(replies[&1]["result"], Value::Null);
    });
}

#[test]
fn ext_event_needs_its_permission() {
    let tmp = tempfile::tempdir().unwrap();
    let a = ExtId::new("a").unwrap();
    let granted = vec![
        Permission::Process,
        Permission::Notify,
        Permission::Events(a.clone()),
    ];
    let ext = installed(tmp.path(), &[], granted);
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        reported(&rx, "initialize").await;
        let ext_event = |source: ExtId| HostEvent::Ext {
            source,
            name: "x".into(),
            data: json!(1),
        };
        handle.notify_event(ext_event(a));
        handle.notify_event(ext_event(ExtId::new("b").unwrap()));
        handle.notify_event(HostEvent::FileSaved {
            path: "/fence".into(),
        });
        let events = until(&rx, |e| title(e) == Some("event/file_saved")).await;
        let bodies: Vec<_> = (events.iter())
            .filter_map(|e| match e {
                ExtEvent::Notify { title, body } if title == "event/ext" => Some(body.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(bodies.len(), 1, "{bodies:?}");
        let body: Value = serde_json::from_str(bodies[0]).unwrap();
        assert_eq!(body, json!({"source": "a", "name": "x", "data": 1}));
    });
}

/// One of each content event (HOST-02, HOST-04, HOST-06, QST-01, QST-03), and the
/// notification and params each one is sent as.
fn content_events() -> Vec<(HostEvent, &'static str, Value)> {
    let (agent, session) = (String::from("claude"), String::from("s1"));
    let options = json!([{"id": "allow", "name": "Allow", "kind": "allow_once"}]);
    let fields = json!([{"key": "b", "title": "Branch", "description": null, "required": true,
        "kind": "single", "choices": [{"value": "main", "label": "main", "description": null}]}]);
    let item = json!({"kind": "agent", "text": "hi"});
    vec![
        (
            HostEvent::SessionUpdate {
                agent: agent.clone(),
                session: session.clone(),
                total: 4,
                items: vec![(3, item.clone())],
            },
            "event/session_update",
            json!({"agent": "claude", "session": "s1", "total": 4,
                "items": [{"index": 3, "item": item}]}),
        ),
        (
            HostEvent::PermissionRequested {
                agent: agent.clone(),
                session: session.clone(),
                request: 7,
                title: "Run cargo test".into(),
                options: options.clone(),
            },
            "event/permission_requested",
            json!({"agent": "claude", "session": "s1", "request": 7,
                "title": "Run cargo test", "options": options}),
        ),
        (
            HostEvent::PermissionResolved {
                agent: agent.clone(),
                session: session.clone(),
                request: 7,
                option: Some("allow".into()),
            },
            "event/permission_resolved",
            json!({"agent": "claude", "session": "s1", "request": 7, "option": "allow"}),
        ),
        (
            HostEvent::QuestionRequested {
                agent: agent.clone(),
                session: session.clone(),
                request: 3,
                message: "Which branch?".into(),
                fields: fields.clone(),
            },
            "event/question_requested",
            json!({"agent": "claude", "session": "s1", "request": 3,
                "message": "Which branch?", "fields": fields}),
        ),
        (
            HostEvent::QuestionResolved {
                agent,
                session,
                request: 3,
                answer: "decline".into(),
            },
            "event/question_resolved",
            json!({"agent": "claude", "session": "s1", "request": 3, "answer": "decline"}),
        ),
    ]
}

/// HOST-02/04/06, QST-01/03: an extension granted `sessions:content` gets each content event,
/// with every field.
#[test]
fn content_events_reach_content_extension() {
    let tmp = tempfile::tempdir().unwrap();
    let granted = vec![
        Permission::Process,
        Permission::Notify,
        Permission::SessionsContent,
    ];
    let ext = installed(tmp.path(), &[], granted);
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        reported(&rx, "initialize").await;
        for (event, method, params) in content_events() {
            handle.notify_event(event);
            assert_eq!(reported(&rx, method).await, params, "{method}");
        }
        // A permission request resolved by the agent (a cancelled turn) has no option.
        handle.notify_event(HostEvent::PermissionResolved {
            agent: "claude".into(),
            session: "s1".into(),
            request: 8,
            option: None,
        });
        assert_eq!(
            reported(&rx, "event/permission_resolved").await,
            json!({"agent": "claude", "session": "s1", "request": 8, "option": null})
        );
    });
}

/// HOST-10: `sessions:read` without `sessions:content` gets none of the five content events.
#[test]
fn content_events_skip_read_only_extension() {
    let tmp = tempfile::tempdir().unwrap();
    let granted = vec![
        Permission::Process,
        Permission::Notify,
        Permission::SessionsRead,
    ];
    let ext = installed(tmp.path(), &[], granted);
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        reported(&rx, "initialize").await;
        for (event, ..) in content_events() {
            handle.notify_event(event);
        }
        // Sent after them, so it arrives after any of them that were sent.
        handle.notify_event(HostEvent::SessionState {
            agent: "claude".into(),
            session: "s1".into(),
            state: "Working".into(),
        });
        let events = until(&rx, |e| title(e) == Some("event/session_state")).await;
        let titles: Vec<_> = events.iter().filter_map(title).collect();
        assert_eq!(
            titles,
            ["event/session_state"],
            "content sent without permission"
        );
    });
}

/// The four session methods of API 1.10, with params.
const CONTENT_AND_CONTROL: [&str; 4] = [
    r#"sessions/read {"agent": "claude", "session": "s1", "from": 2, "limit": 50}"#,
    r#"sessions/cancel {"agent": "claude", "session": "s1"}"#,
    r#"permission/answer {"agent": "claude", "session": "s1", "request": 7, "option": "allow"}"#,
    r#"question/answer {"agent": "claude", "session": "s1", "request": 3, "answer": "accept", "values": {"b": "main"}}"#,
];

/// HOST-09: `sessions/read` needs `sessions:content`; `sessions/cancel`, `permission/answer`
/// and `question/answer` need `sessions:control`. Each one without it answers `-32001` and
/// never reaches wai, even with the other session permissions granted.
#[test]
fn content_and_control_methods_need_permissions() {
    let tmp = tempfile::tempdir().unwrap();
    let args: Vec<&str> = (CONTENT_AND_CONTROL.iter())
        .flat_map(|c| ["--call", *c])
        .collect();
    let denied = |permission: &str| json!({"code": -32001, "message": format!("Permission denied: {permission}")});
    let only_ready_and_reports = |events: &[ExtEvent]| {
        assert!(
            (events.iter()).all(|e| matches!(e, ExtEvent::Ready { .. } | ExtEvent::Notify { .. })),
            "a denied call reached wai: {events:?}"
        );
    };
    run(Duration::from_secs(10), async {
        // Everything but `sessions:content`.
        let granted = vec![
            Permission::Process,
            Permission::Notify,
            Permission::SessionsRead,
            Permission::SessionsControl,
        ];
        let ext = installed(&tmp.path().join("a"), &args[..2], granted);
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let (events, replies) = until_replies(&rx, 1).await;
        assert_eq!(replies[&1]["error"], denied("sessions:content"));
        only_ready_and_reports(&events);

        // Everything but `sessions:control`.
        let granted = vec![
            Permission::Process,
            Permission::Notify,
            Permission::SessionsRead,
            Permission::SessionsContent,
        ];
        let ext = installed(&tmp.path().join("b"), &args[2..], granted);
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let (events, replies) = until_replies(&rx, 3).await;
        for id in 1..=3 {
            assert_eq!(replies[&id]["error"], denied("sessions:control"), "{id}");
        }
        only_ready_and_reports(&events);
    });
}

/// HOST-01/05/08, QST-02: granted, each method reaches wai with its params, and wai's answer
/// (a result or an error) reaches the extension.
#[test]
fn content_and_control_methods_reach_wai() {
    let tmp = tempfile::tempdir().unwrap();
    let mut calls = CONTENT_AND_CONTROL.to_vec();
    // `from`, `limit` and `values` are optional.
    calls.push(r#"sessions/read {"agent": "claude", "session": "s2"}"#);
    calls.push(r#"question/answer {"agent": "claude", "session": "s1", "request": 4, "answer": "decline"}"#);
    let args: Vec<&str> = calls.iter().flat_map(|c| ["--call", *c]).collect();
    let granted = vec![
        Permission::Process,
        Permission::Notify,
        Permission::SessionsContent,
        Permission::SessionsControl,
    ];
    let ext = installed(tmp.path(), &args, granted);
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let (mut calls, mut replies) = (Vec::new(), HashMap::new());
        while calls.len() < 6 || replies.len() < 6 {
            match rx.recv().await.expect("event channel closed") {
                ExtEvent::Notify { title, body } if title == "reply" => {
                    let reply: Value = serde_json::from_str(&body).unwrap();
                    replies.insert(reply["id"].as_u64().unwrap(), reply);
                }
                ExtEvent::ReadSession {
                    agent,
                    session,
                    from,
                    limit,
                    reply,
                } => {
                    let page = json!({"items": [], "total": 0});
                    calls.push(json!(["read", agent, session, from, limit]));
                    reply.send(Ok(page));
                }
                ExtEvent::CancelSession {
                    agent,
                    session,
                    reply,
                } => {
                    calls.push(json!(["cancel", agent, session]));
                    reply.send(Ok(Value::Null));
                }
                ExtEvent::AnswerPermission {
                    agent,
                    session,
                    request,
                    option,
                    reply,
                } => {
                    calls.push(json!(["permission", agent, session, request, option]));
                    reply.send(Err("Request 7 is already answered".into()));
                }
                ExtEvent::AnswerQuestion {
                    agent,
                    session,
                    request,
                    answer,
                    values,
                    reply,
                } => {
                    calls.push(json!(["question", agent, session, request, answer, values]));
                    reply.send(Ok(Value::Null));
                }
                _ => {}
            }
        }
        assert_eq!(
            calls,
            [
                json!(["read", "claude", "s1", 2, 50]),
                json!(["cancel", "claude", "s1"]),
                json!(["permission", "claude", "s1", 7, "allow"]),
                json!(["question", "claude", "s1", 3, "accept", {"b": "main"}]),
                json!(["read", "claude", "s2", null, null]),
                json!(["question", "claude", "s1", 4, "decline", null]),
            ]
        );
        assert_eq!(replies[&1]["result"], json!({"items": [], "total": 0}));
        assert_eq!(replies[&2]["result"], Value::Null);
        assert_eq!(
            replies[&3]["error"]["message"],
            "Request 7 is already answered"
        );
        assert_eq!(replies[&4]["result"], Value::Null);
        assert_eq!(replies[&5]["result"], json!({"items": [], "total": 0}));
        assert_eq!(replies[&6]["result"], Value::Null);
    });
}

/// `mentions/set` replaces the extension's mentions; a name is 1 to 32 characters, no blanks.
#[test]
fn mentions_set_reaches_the_host() {
    let tmp = tempfile::tempdir().unwrap();
    let args = [
        "--call",
        r#"mentions/set {"names":[{"id":"pet","name":"Bolota"}]}"#,
    ];
    let granted = vec![
        Permission::Process,
        Permission::Notify,
        Permission::Mentions,
    ];
    let ext = installed(tmp.path(), &args, granted);
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let events = until(&rx, |e| matches!(e, ExtEvent::Mentions { .. })).await;
        let Some(ExtEvent::Mentions { names }) = events.into_iter().last() else {
            unreachable!()
        };
        let pet = Mention {
            id: "pet".into(),
            name: "Bolota".into(),
        };
        assert_eq!(names, vec![pet]);
        assert_eq!(reported(&rx, "reply").await["result"], Value::Null);
    });

    let ext = installed(
        tmp.path(),
        &args,
        vec![Permission::Process, Permission::Notify],
    );
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        assert!(reported(&rx, "reply").await["error"].is_object());
    });
}

#[test]
fn mentions_set_refuses_bad_names() {
    let tmp = tempfile::tempdir().unwrap();
    let long = "a".repeat(33);
    let calls: Vec<String> = ["Bolota Jr", long.as_str(), ""]
        .iter()
        .map(|n| format!(r#"mentions/set {{"names":[{{"id":"pet","name":"{n}"}}]}}"#))
        .chain([r#"mentions/set {"names":[]}"#.to_string()])
        .collect();
    let args: Vec<&str> = calls.iter().flat_map(|c| ["--call", c.as_str()]).collect();
    let granted = vec![
        Permission::Process,
        Permission::Notify,
        Permission::Mentions,
    ];
    let ext = installed(tmp.path(), &args, granted);
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let events = until(&rx, |e| matches!(e, ExtEvent::Mentions { .. })).await;
        let Some(ExtEvent::Mentions { names }) = events.iter().last() else {
            unreachable!()
        };
        assert!(names.is_empty());
        let mut replies = Vec::new();
        for e in &events {
            if let ExtEvent::Notify { title, body } = e
                && title == "reply"
            {
                replies.push(serde_json::from_str::<Value>(body).unwrap());
            }
        }
        while replies.len() < 3 {
            replies.push(reported(&rx, "reply").await);
        }
        replies.sort_by_key(|r| r["id"].as_u64());
        for (reply, name) in replies.iter().zip(["Bolota Jr", long.as_str(), ""]) {
            let message = reply["error"]["message"].as_str().unwrap();
            assert!(message.contains(&format!("{name:?}")), "{message}");
        }
    });
}

/// `mention/message` is sent only to an extension granted `mentions`.
#[test]
fn mention_message_needs_the_permission() {
    let tmp = tempfile::tempdir().unwrap();
    let granted = vec![
        Permission::Process,
        Permission::Notify,
        Permission::Mentions,
    ];
    let ext = installed(tmp.path(), &[], granted);
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        reported(&rx, "initialize").await;
        handle.mention_message("pet", "oi", Some("claude"), Some("s1"));
        assert_eq!(
            reported(&rx, "mention/message").await,
            json!({"id": "pet", "text": "oi", "agent": "claude", "session": "s1"})
        );
        handle.mention_message("pet", "oi", None, None);
        assert_eq!(
            reported(&rx, "mention/message").await,
            json!({"id": "pet", "text": "oi", "agent": null, "session": null})
        );
    });

    let ext = installed(
        tmp.path(),
        &[],
        vec![Permission::Process, Permission::Notify],
    );
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        reported(&rx, "initialize").await;
        handle.mention_message("pet", "oi", None, None);
        handle.run_command("x");
        let events = until(&rx, |e| title(e) == Some("command/run")).await;
        let sent: Vec<_> = events.iter().filter_map(title).collect();
        assert_eq!(sent, ["command/run"], "sent without permission");
    });
}

/// API 1.19: the sheet, table and select additions arrive as typed nodes, and closing the sheet
/// (its id as the action) lets the extension render again without it.
#[test]
fn api_1_19_nodes_arrive_and_the_sheet_closes() {
    use wai_ext::panel::{Node, RowTone, Swatch};

    let tmp = tempfile::tempdir().unwrap();
    let granted = vec![Permission::Process, Permission::Notify, Permission::Panels];
    let ext = installed(tmp.path(), &["--api119"], granted);
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, Path::new("/p"), json!({}));
        let events = until(&rx, |e| matches!(e, ExtEvent::Render { .. })).await;
        let Some(ExtEvent::Render { tree: Ok(tree), .. }) = events.last() else {
            panic!("no tree")
        };
        let (mut sheets, mut swatches, mut copies, mut actions) = (0, 0, 0, 0);
        let mut tones = Vec::new();
        tree.walk(&mut |n| match n {
            Node::Sheet { id, .. } => sheets += (id == "pair") as usize,
            Node::Select { swatches: s, .. } => swatches += s.iter().flatten().count(),
            Node::Button { copy: Some(_), .. } | Node::Link { copy: Some(_), .. } => copies += 1,
            Node::Checkbox { action: true, .. } => actions += 1,
            Node::Table { rows, .. } => {
                tones.extend(rows.iter().flatten().filter_map(|r| r.tone));
                let first = rows[0].as_ref().unwrap();
                assert!(first.selected && first.children.len() == 2);
            }
            _ => {}
        });
        assert_eq!((sheets, swatches, copies, actions), (1, 2, 2, 1));
        assert_eq!(tones, [RowTone::Added, RowTone::Removed, RowTone::Warning]);
        assert_eq!(
            panel::parse(
                &json!({"type": "select", "id": "s", "options": [{"label": "A", "swatch": "plate-1"}]})
            ),
            Ok(Node::Select {
                id: "s".into(),
                options: vec!["A".into()],
                swatches: vec![Some(Swatch::Plate(0))],
                value: None,
                segmented: false
            })
        );

        handle.panel_action("main", "pair", json!({}));
        let events = until(&rx, |e| matches!(e, ExtEvent::Render { .. })).await;
        let Some(ExtEvent::Render { tree: Ok(tree), .. }) = events.last() else {
            panic!("no tree")
        };
        let mut sheets = 0;
        tree.walk(&mut |n| sheets += matches!(n, Node::Sheet { .. }) as usize);
        assert_eq!(sheets, 0);
    });
}

#[test]
fn initialize_carries_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = installed(
        tmp.path(),
        &[],
        vec![Permission::Process, Permission::Notify],
    );
    run(Duration::from_secs(10), async {
        let settings = json!({"token": "t", "vault": "v"});
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), settings.clone());
        assert_eq!(
            reported(&rx, "initialize").await["params"]["settings"],
            settings
        );
    });
}

#[test]
fn settings_changed_reaches_running_ext() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = installed(
        tmp.path(),
        &[],
        vec![Permission::Process, Permission::Notify],
    );
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        until(&rx, |e| matches!(e, ExtEvent::Ready { .. })).await;
        handle.set_settings(json!({"vault": "w"}));
        assert_eq!(
            reported(&rx, "event/settings_changed").await,
            json!({"settings": {"vault": "w"}})
        );
    });
}

/// A restarted process gets the settings set while the first one ran.
#[test]
fn restart_uses_latest_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let granted = vec![Permission::Process, Permission::Notify];
    let ext = installed(tmp.path(), &["--crash"], granted);
    run(Duration::from_secs(10), async {
        let (handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({"vault": "v"}));
        let first = reported(&rx, "initialize").await;
        assert_eq!(first["params"]["settings"], json!({"vault": "v"}));
        handle.set_settings(json!({"vault": "w"}));
        // A restart racing `set_settings` may still carry the old value; a later one cannot.
        loop {
            let next = reported(&rx, "initialize").await;
            if next["params"]["settings"] == json!({"vault": "w"}) {
                break;
            }
            assert_eq!(next["params"]["settings"], json!({"vault": "v"}));
        }
    });
}

#[test]
fn settings_options_reaches_host() {
    let tmp = tempfile::tempdir().unwrap();
    let call = r#"settings/options {"key":"vault","options":[{"value":"1","label":"Dev"}],"note":"Connected"}"#;
    let granted = vec![Permission::Process, Permission::Notify];
    let ext = installed(tmp.path(), &["--call", call], granted);
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let events = until(&rx, |e| matches!(e, ExtEvent::SettingsOptions { .. })).await;
        let Some(ExtEvent::SettingsOptions { key, options, note }) = events.into_iter().last()
        else {
            unreachable!()
        };
        assert_eq!(key, "vault");
        let dev = SettingOption {
            value: "1".into(),
            label: "Dev".into(),
        };
        assert_eq!(options, vec![dev]);
        assert_eq!(note.as_deref(), Some("Connected"));
        let reply = reported(&rx, "reply").await;
        assert_eq!(reply["result"], Value::Null, "{reply}");
        assert!(reply.get("error").is_none(), "{reply}");
    });
}

#[test]
#[cfg_attr(windows, ignore = "1001 options overflow the 32K Windows command line")]
fn settings_options_needs_a_dynamic_select() {
    let tmp = tempfile::tempdir().unwrap();
    let many: Vec<Value> = (0..1001)
        .map(|i| json!({"value": i.to_string(), "label": i.to_string()}))
        .collect();
    let many = format!(
        "settings/options {}",
        json!({"key": "vault", "options": many})
    );
    let calls = [
        r#"settings/options {"key":"nope","options":[]}"#,
        r#"settings/options {"key":"token","options":[]}"#,
        many.as_str(),
    ];
    let args: Vec<&str> = calls.iter().flat_map(|c| ["--call", c]).collect();
    let ext = installed(
        tmp.path(),
        &args,
        vec![Permission::Process, Permission::Notify],
    );
    run(Duration::from_secs(10), async {
        let (_handle, rx) = ExtHandle::spawn(&ext, tmp.path(), json!({}));
        let (events, replies) = until_replies(&rx, 3).await;
        let error = |id: u64| {
            let e = &replies[&id]["error"];
            assert_eq!(e["code"], -32602, "{e}"); // invalid params
            e["message"].as_str().unwrap().to_string()
        };
        assert_eq!(error(1), r#""nope" is not a dynamic select setting"#);
        assert_eq!(error(2), r#""token" is not a dynamic select setting"#);
        assert_eq!(error(3), "more than 1000 options");
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, ExtEvent::SettingsOptions { .. }))
        );
    });
}
