//! A scripted wai extension for wai-ext's tests: line-delimited JSON-RPC 2.0 on stdio.
//!
//! It answers `initialize` with `{"panels": []}`, then reports it as a `notify` notification
//! titled `initialize` whose body is `{params, env_ext_dir, cwd}`. Every later message from wai
//! is reported the same way (title: the method, body: its params); requests are answered with
//! `null`. A response from wai (to a call, or an error with a null id) is reported titled `reply`,
//! with the whole response as the body. A `panel/key` is also reported titled `panel/key id`, with
//! the message's `id` (`null` for a notification). Flags:
//!
//! - `--pid-file <path>`: write the process id there at start.
//! - `--spawn-sleep <path>`: start `sleep 600` (unix) and write its process id there.
//! - `--no-init`: never answer `initialize`.
//! - `--crash`: right after answering and reporting `initialize`, print `fake ext crashed` to
//!   stderr, exit 3.
//! - `--flood <n>`: after `initialize`, send n `panel/render` notifications for panel `main`,
//!   with text trees `0` to `n - 1`.
//! - `--flood-items <n>`: after `initialize`, send n `item/update` notifications for item `prs`,
//!   with the texts `0` to `n - 1`.
//! - `--panel`: after `initialize`, render the sample tree (`sample` below) on panel `main`; each
//!   `panel/action` renders it again, its last text saying `last action: <id> <values as JSON>`.
//!   Its form's initial values are `query` "is:open", `scope` "Mine", `done` false; after action
//!   `reset`, they are "", "Team" and true.
//! - `--api119`: after `initialize`, render the API 1.19 sample (`api119` below) on panel `main`:
//!   a table with a selected, toned and nested rows and an `input` cell, a checkbox with `action`,
//!   a select with swatches, copy buttons and an open `sheet` with id `pair`. The `panel/action`
//!   `pair` (the sheet was closed) renders it again without the sheet.
//! - `--oversized`: after `initialize`, send a 5 MB `notify` request titled `big`, then a `notify`
//!   notification titled `after`.
//! - `--call <method>[ <params>]` (repeatable): after `initialize`, call each method with its JSON
//!   params (default `{}`), with ids from 1.
//! - `--serial`: send the `--call`s one at a time, each after the reply to the one before.
//! - `--notification <method>[ <params>]` (repeatable): after `initialize`, send each as a
//!   notification (no id), before the `--call`s.
//! - `--on-action <method>[ <params>]` (repeatable): the n-th `item/action` makes the n-th
//!   call (the last repeats), with ids from 1000.
//! - `--log <path>`: report to that file instead, one JSON line `{"title", "body"}` per report
//!   (for a host that rate-limits or denies `notify`).
//! - `--exit`: after all of the above, exit 0.

use std::io::{BufRead as _, Write as _};

use serde_json::{Value, json};

fn send(msg: Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{msg}").and_then(|()| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn notify(title: &str, body: String) -> Value {
    json!({"jsonrpc": "2.0", "method": "notify", "params": {"title": title, "body": body}})
}

/// A report: a `notify` notification, or a line of the `--log` file.
fn report(log: Option<&str>, title: &str, body: String) {
    let Some(path) = log else {
        return send(notify(title, body));
    };
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    // One write per line, so a reader never sees half of one between two writes.
    let line = format!("{}\n", json!({"title": title, "body": body}));
    file.write_all(line.as_bytes()).unwrap();
}

/// One node of each type, an unknown one included.
fn sample(last: &str, reset: bool) -> Value {
    let (query, scope, done) = if reset {
        ("", "Team", true)
    } else {
        ("is:open", "Mine", false)
    };
    json!({"type": "column", "children": [
        {"type": "row", "children": [
            {"type": "text", "text": "My cards"},
            {"type": "badge", "text": "3 open"},
        ]},
        {"type": "markdown", "text": "Cards assigned to **you**, newest first."},
        {"type": "input", "id": "query", "placeholder": "Filter cards", "value": query},
        {"type": "row", "children": [
            {"type": "select", "id": "scope", "options": ["Mine", "Team"], "value": scope},
            {"type": "checkbox", "id": "done", "label": "Include done", "checked": done},
        ]},
        {"type": "list", "fill": true, "items": [
            {"id": "card-1", "title": "Fix the login timeout", "subtitle": "In progress", "badge": "P1"},
            {"id": "card-2", "title": "Add the export button", "subtitle": "To do"},
            {"id": "card-3", "title": "Update the docs", "subtitle": "In review", "badge": "P3"},
        ]},
        {"type": "progress", "value": 0.4},
        {"type": "row", "children": [
            {"type": "button", "id": "refresh", "label": "Refresh", "style": "primary"},
            {"type": "button", "id": "reset", "label": "Reset", "style": "danger"},
        ]},
        {"type": "sparkline", "points": [1, 2, 3]},
        {"type": "text", "text": last, "muted": true},
    ]})
}

/// The nodes API 1.19 added, with the sheet `pair` open or not.
fn api119(sheet: bool) -> Value {
    let mut kids = vec![
        json!({"type": "table", "columns": [{"title": "Key"}, {"title": "Value", "width": 160}], "rows": [
            {"id": "pr-1", "selected": true, "cells": ["EC-1 Fix login", {"type": "badge", "text": "3 PRs"}],
             "children": [
                {"cells": ["wai#12", {"type": "button", "id": "merge", "label": "Merge"}], "tone": "success"},
                {"cells": ["wai#13", {"type": "button", "id": "fix", "label": "Fix CI"}], "tone": "danger"}]},
            {"cells": ["API_URL", {"type": "input", "id": "api-url", "placeholder": "Value", "value": "https://x.y"}],
             "tone": "added"},
            {"cells": ["OLD_KEY", "removed"], "tone": "removed"},
            {"cells": ["TOKEN", "held"], "tone": "warning"}]}),
        json!({"type": "checkbox", "id": "deploy", "label": "Deploy this card", "checked": false, "action": true}),
        json!({"type": "select", "id": "avatar", "value": "Sky",
               "options": [{"label": "Sky", "swatch": "plate-1"}, {"label": "Plum", "swatch": "plate-2"}, "Plain"]}),
        json!({"type": "row", "children": [
            {"type": "button", "id": "copy-cmd", "label": "Copy", "icon": "copy", "copy": "tailscale serve 8080"},
            {"type": "link", "text": "Copy URL", "copy": "https://example.com"}]}),
    ];
    if sheet {
        kids.push(json!({"type": "sheet", "id": "pair", "title": "Pair a device", "icon": "smartphone",
            "children": [
                {"type": "text", "text": "Scan the code with the phone.", "muted": true},
                {"type": "pixels", "scale": 3, "rows": ["#+#+#", "+###+", "#+#+#"]},
                {"type": "progress", "value": 0.6}],
            "actions": [{"type": "button", "id": "regen", "label": "New code", "style": "primary"}]}));
    }
    json!({"type": "column", "children": kids})
}

fn render(tree: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": "panel/render", "params": {"panel": "main", "tree": tree}})
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let values = |name: &str| -> Vec<String> {
        (args.windows(2))
            .filter(|w| w[0] == name)
            .map(|w| w[1].clone())
            .collect()
    };
    let value = |name: &str| values(name).pop();

    if let Some(path) = value("--pid-file") {
        std::fs::write(path, std::process::id().to_string()).unwrap();
    }
    if let Some(path) = value("--spawn-sleep") {
        let sleep = std::process::Command::new("sleep").arg("600").spawn();
        std::fs::write(path, sleep.unwrap().id().to_string()).unwrap();
    }

    let call = |id: usize, call: &str| {
        let (method, params) = call.split_once(' ').unwrap_or((call, "{}"));
        let params: Value = serde_json::from_str(params).unwrap();
        send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    };
    let mut actions = 0;
    let log = value("--log");
    let report = |title: &str, body: String| report(log.as_deref(), title, body);
    let mut reset = false;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        match msg["method"].as_str() {
            Some("initialize") if flag("--no-init") => {}
            Some("initialize") => {
                send(json!({"jsonrpc": "2.0", "id": msg["id"], "result": {"panels": []}}));
                let init = json!({
                    "params": msg["params"],
                    "env_ext_dir": std::env::var("WAI_EXT_DIR").ok(),
                    "env_ext_data": std::env::var("WAI_EXT_DATA").ok(),
                    "env_ext_instance": std::env::var("WAI_EXT_INSTANCE").ok(),
                    "cwd": std::env::current_dir().ok(),
                });
                report("initialize", init.to_string());
                if flag("--crash") {
                    eprintln!("fake ext crashed");
                    std::process::exit(3);
                }
                if let Some(n) = value("--flood") {
                    for n in 0..n.parse::<u64>().unwrap() {
                        send(render(json!({"type": "text", "text": n.to_string()})));
                    }
                }
                if let Some(n) = value("--flood-items") {
                    for n in 0..n.parse::<u64>().unwrap() {
                        send(json!({"jsonrpc": "2.0", "method": "item/update",
                            "params": {"item": "prs", "text": n.to_string()}}));
                    }
                }
                if flag("--panel") {
                    send(render(sample("last action: none", reset)));
                }
                if flag("--api119") {
                    send(render(api119(true)));
                }
                if flag("--oversized") {
                    let big = "x".repeat(5 << 20);
                    send(json!({"jsonrpc": "2.0", "id": 99, "method": "notify",
                        "params": {"title": "big", "body": big}}));
                    send(notify("after", "{}".into()));
                }
                for n in values("--notification") {
                    let (method, params) = n.split_once(' ').unwrap_or((&n, "{}"));
                    let params: Value = serde_json::from_str(params).unwrap();
                    send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
                }
                let take = if flag("--serial") { 1 } else { usize::MAX };
                for (ix, c) in values("--call").iter().take(take).enumerate() {
                    call(ix + 1, c);
                }
                if flag("--exit") {
                    std::process::exit(0);
                }
            }
            Some(method) => {
                report(method, msg["params"].to_string());
                if let Some(id) = msg.get("id") {
                    send(json!({"jsonrpc": "2.0", "id": id, "result": null}));
                }
                if method == "panel/key" {
                    report(
                        "panel/key id",
                        msg.get("id").unwrap_or(&Value::Null).to_string(),
                    );
                }
                if method == "item/action" {
                    let on = values("--on-action");
                    if let Some(c) = on.get(actions).or(on.last()) {
                        call(1000 + actions, c);
                    }
                    actions += 1;
                }
                if method == "panel/action" && flag("--api119") {
                    send(render(api119(msg["params"]["action_id"] != "pair")));
                }
                if method == "panel/action" && flag("--panel") {
                    let p = &msg["params"];
                    let action_id = p["action_id"].as_str().unwrap_or_default();
                    reset |= action_id == "reset";
                    let last = format!("last action: {action_id} {}", p["values"]);
                    send(render(sample(&last, reset)));
                }
            }
            None => {
                report("reply", line);
                let next = msg["id"].as_u64().map_or(0, |id| id as usize);
                if flag("--serial")
                    && let Some(c) = values("--call").get(next)
                {
                    call(next + 1, c);
                }
            }
        }
    }
}
