use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::CursorBlink;
use gpui_kit::component::{Theme, TitleBar, WindowExt as _};
use gpui_kit::*;
use wai_settings::{Settings, Template, unapproved};

use crate::campo;
use crate::settings_view::Section;
use crate::workspace::{CHOOSE_AI, Workspace};

actions!(
    wai,
    [
        Quit,
        NewSession,
        ToggleTerminal,
        NewTerminal,
        CloseTerminal,
        NextTerminal,
        PrevTerminal,
        ClosePane,
        FocusNextPane,
        FocusPrevPane,
        OpenFolder,
        CancelTurn,
        Paste,
        CopySelection,
        Save,
        OpenPalette,
        OpenSettings,
        ToggleAgents,
        ToggleSidebar,
        FilterSessions,
        ToggleBrowser,
        ToggleDevTools
    ]
);

/// ⌘1…⌘4: focuses pane `.0` (from 0), as ⌘⌥→ does the next one.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = wai, no_json)]
pub struct FocusPane(pub usize);

/// Everything a window needs before it opens: components, theme, caret blink, keymap.
pub fn init(settings: &Settings, cx: &mut App) {
    gpui_kit::init(cx);
    // Tests never touch the real Keychain.
    let secrets = if cfg!(test) {
        wai_settings::Secrets::memory()
    } else {
        wai_settings::Secrets::os()
    };
    cx.set_global(crate::ext_host::ExtSecrets(secrets));
    crate::appearance::apply(settings, None, &[], None, cx);
    // Toasts sit above the status bar at the right, clear of the toolbar and the inspector's top.
    Theme::update(cx, |theme| {
        theme.notification.placement = Anchor::BottomRight;
        theme.notification.margins = gpui_kit::component::Edges {
            top: px(64.),
            right: px(16.),
            bottom: px(40.),
            left: px(16.),
        };
        theme.notification.width = px(340.);
    });
    // A focused editor otherwise blinks its caret forever (~0.9% CPU while idle).
    Theme::update(cx, |theme| {
        theme.cursor_blink = CursorBlink::default().with_idle_timeout(Duration::from_secs(5))
    });
    bind_keys(cx);
}

fn bind_keys(cx: &mut App) {
    let workspace = Some("Workspace");
    // ctrl-v (ctrl-c) reaches the shell as a literal ^V (^C), so other platforms paste (copy)
    // with ctrl-shift-v (ctrl-shift-c).
    let (paste, copy) = if cfg!(target_os = "macos") {
        ("cmd-v", "cmd-c")
    } else {
        ("ctrl-shift-v", "ctrl-shift-c")
    };
    let mut keymap: Vec<(&str, Box<dyn Action>, Option<&str>)> = vec![
        ("secondary-q", Box::new(Quit), None),
        ("secondary-n", Box::new(NewSession), workspace),
        ("ctrl-`", Box::new(ToggleTerminal), workspace),
        ("secondary-t", Box::new(NewTerminal), workspace),
        ("secondary-w", Box::new(CloseTerminal), Some("Terminal")),
        // GPUI reports a shifted symbol key as the symbol with `shift` cleared: cmd-shift-] is cmd-}.
        ("secondary-}", Box::new(NextTerminal), Some("Terminal")),
        ("secondary-{", Box::new(PrevTerminal), Some("Terminal")),
        ("secondary-alt-b", Box::new(ToggleAgents), workspace),
        ("secondary-b", Box::new(ToggleSidebar), workspace),
        // A session leaves the screen and stays open; R20: an editor closes its active tab.
        ("secondary-w", Box::new(ClosePane), workspace),
        ("secondary-s", Box::new(Save), workspace),
        ("secondary-alt-right", Box::new(FocusNextPane), workspace),
        ("secondary-alt-left", Box::new(FocusPrevPane), workspace),
        ("secondary-1", Box::new(FocusPane(0)), workspace),
        ("secondary-2", Box::new(FocusPane(1)), workspace),
        ("secondary-3", Box::new(FocusPane(2)), workspace),
        ("secondary-4", Box::new(FocusPane(3)), workspace),
        ("secondary-o", Box::new(OpenFolder), workspace),
        ("secondary-shift-p", Box::new(OpenPalette), workspace),
        ("secondary-,", Box::new(OpenSettings), workspace),
        ("secondary-k", Box::new(FilterSessions), workspace),
        // The prompt box lets Escape through (it has nothing to clear).
        ("escape", Box::new(CancelTurn), Some("ChatSession")),
        (paste, Box::new(Paste), Some("Terminal")),
        (copy, Box::new(CopySelection), Some("Terminal")),
    ];
    if crate::browser::BUILT {
        keymap.push(("secondary-shift-b", Box::new(ToggleBrowser), workspace));
        keymap.push(("alt-secondary-i", Box::new(ToggleDevTools), workspace));
    }
    if cfg!(not(target_os = "macos")) {
        let terminal = terminal_ctrl_keymap().into_iter();
        keymap.extend(terminal.map(|(keys, action)| (keys, action, Some("Terminal"))));
    }
    // `KeyBinding::new` rejects `secondary-`; `load` resolves it for the host OS.
    let bindings: Vec<_> = keymap
        .into_iter()
        .map(|(keys, action, context)| {
            let context = context.map(|c| Rc::new(KeyBindingContextPredicate::parse(c).unwrap()));
            KeyBinding::load(keys, action, context, false, None, cx).unwrap()
        })
        .collect();
    cx.bind_keys(bindings);
}

/// Off macOS (Windows, and Linux alike), in the Terminal context: `NoAction` hides the app's
/// ctrl-c/v/n/w/t/o/q/k (`secondary-` is ctrl there), so they reach the shell, and the app's
/// actions move to ctrl-shift.
fn terminal_ctrl_keymap() -> [(&'static str, Box<dyn Action>); 14] {
    [
        ("ctrl-c", Box::new(NoAction)),
        ("ctrl-v", Box::new(NoAction)),
        ("ctrl-n", Box::new(NoAction)),
        ("ctrl-w", Box::new(NoAction)),
        ("ctrl-t", Box::new(NoAction)),
        ("ctrl-o", Box::new(NoAction)),
        ("ctrl-q", Box::new(NoAction)),
        ("ctrl-k", Box::new(NoAction)),
        ("ctrl-shift-n", Box::new(NewSession)),
        ("ctrl-shift-t", Box::new(NewTerminal)),
        ("ctrl-shift-w", Box::new(CloseTerminal)),
        ("ctrl-shift-o", Box::new(OpenFolder)),
        ("ctrl-shift-q", Box::new(Quit)),
        ("ctrl-shift-k", Box::new(FilterSessions)),
    ]
}

/// `notices`: what the settings left out, shown once in the window (a reload shows only new
/// ones); `template_notices`, what the templates did.
/// `state_path`: where the open sessions, the project and the terminal's visibility are kept.
// ponytail: one more launch input than clippy likes; a struct when the next one arrives.
#[allow(clippy::too_many_arguments)]
pub fn run(
    project: PathBuf,
    settings: Settings,
    templates: Vec<Template>,
    notices: Vec<String>,
    template_notices: Vec<String>,
    settings_error: Option<String>,
    state_path: PathBuf,
    update_notice: Option<(String, bool)>,
) {
    // Without the asset source every component icon (status, chevrons) renders blank.
    // The whole Lucide catalog: an extension may name any of its icons.
    let app = gpui_kit::application().with_assets(gpui_kit::assets::AllAssets);
    app.run(move |cx| {
        init(&settings, cx);
        // Quit is the workspace's: it asks about unsaved edits first.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        // macOS: the top bar is the title bar (transparent, traffic lights inline). It moves and
        // zooms the window itself, so AppKit must not as well (`app_owns_titlebar_drag`).
        let mut base = if cfg!(target_os = "macos") {
            TitleBar::window_options()
        } else {
            WindowOptions::default()
        };
        // The lights sit over the rail column's 44 px top row (`sidebar::TOP_ROW`), inside the
        // glass panel's 8 px inset: 14 px buttons 20 px apart, centred in the 72 px column.
        if let Some(titlebar) = base.titlebar.as_mut() {
            titlebar.traffic_light_position = Some(point(px(8. + 1. + 9.), px(8. + 1. + 15.)));
        }
        // `WAI_SHOT_SIZE=<w>x<h>` sizes the window of a screenshot build.
        #[cfg(feature = "screenshot")]
        let window_size = (std::env::var("WAI_SHOT_SIZE").ok())
            .and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some(size(px(w.parse().ok()?), px(h.parse().ok()?)))
            })
            .unwrap_or(size(px(1400.), px(900.)));
        #[cfg(not(feature = "screenshot"))]
        let window_size = size(px(1400.), px(900.));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                window_size,
                cx,
            ))),
            ..base
        };
        #[cfg(feature = "screenshot")]
        if let (Ok(json), Ok(png)) = (std::env::var("WAI_SHOT_TREE"), std::env::var("WAI_SHOT")) {
            shot_tree(PathBuf::from(json), png, options, cx);
            return;
        }
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Workspace::new(project, settings, Some(state_path), true, window, cx))
        })
        .expect("open window");
        let (window, workspace) = opened.clone();
        window
            .update(cx, |_, window, cx| {
                workspace.update(cx, |w, cx| {
                    w.templates = templates;
                    w.settings_error = settings_error;
                    w.show_load_notices(notices, window, cx);
                    // Before any agent or terminal: they take the links' `BROWSER` at spawn.
                    w.serve_links(window, cx);
                    if w.settings_error.is_none() {
                        w.start_agent(cx);
                    }
                    w.watch_project(window, cx);
                    w.watch_settings(window, cx);
                    // Before `restore`: a saved session may be an extension agent's.
                    w.start_extensions(cx);
                    // Before `restore`: restored sessions get their browser server.
                    w.serve_browser(window, cx);
                    // The user folder's and the extensions' themes need the real folders.
                    w.reapply_appearance(window, cx);
                    w.restore(window, cx);
                    // `restore` may have checked already, through `set_project`.
                    if matches!(w.mcp, crate::settings_view::claude::McpCheck::NotRun) {
                        w.check_mcp(cx);
                    }
                    w.suggest_extensions(window, cx);
                    if w.settings_error.is_some() {
                        w.open_settings(Section::Ai, None, window, cx);
                    } else if w.default_agent().is_none() {
                        w.open_settings(Section::Ai, Some(CHOOSE_AI), window, cx);
                    }
                    // After Settings opens, so the approval lands on top.
                    let pending = unapproved(&Settings::default(), &w.settings, &w.approved);
                    w.ask_approval(pending, window, cx);
                });
                if let Some((text, failed)) = update_notice {
                    let note = match failed {
                        true => campo::toast::warn(text, cx).autohide(false),
                        false => campo::toast::done(text, cx),
                    };
                    window.push_notification(note, cx);
                }
                for notice in template_notices {
                    window.push_notification(campo::toast::warn(notice, cx).autohide(false), cx);
                }
            })
            .expect("window just opened");
        window
            .update(cx, |_, window, cx| {
                workspace.update(cx, |w, cx| w.check_updates(true, window, cx))
            })
            .ok();
        cx.activate(true);

        #[cfg(feature = "demo")]
        if let Ok(prompt) = std::env::var("WAI_SHOT_PROMPT") {
            send_prompt(opened.clone(), prompt, cx);
        }
        #[cfg(feature = "demo")]
        if let Ok(command) = std::env::var("WAI_SHOT_TERMINAL") {
            let window = opened.0;
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                run_in_terminal(window, &command, cx).await;
            })
            .detach();
        }
        #[cfg(feature = "demo")]
        if std::env::var("WAI_SHOT_PANEL").is_ok() && cfg!(not(feature = "screenshot")) {
            let workspace = opened.1.clone();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                workspace.update(cx, |w, cx| {
                    let first = w.ext_host.read(cx).panels().first();
                    if let Some(panel) = first.map(|p| p.view.entity_id()) {
                        w.sidebar_tab = crate::sidebar::SidebarTab::Panel(panel);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        #[cfg(feature = "demo")]
        if let Ok(files) = std::env::var("WAI_SHOT_OPEN") {
            open_files(opened.clone(), files, cx);
        }
        #[cfg(feature = "screenshot")]
        if let Ok(path) = std::env::var("WAI_SHOT") {
            screenshot(opened, path, cx);
        }
    });
}

/// Scripted run (screen locked, no keyboard): after 2 s, opens a session and types `prompt`.
#[cfg(feature = "demo")]
fn send_prompt(
    (window, workspace): (AnyWindowHandle, Entity<Workspace>),
    prompt: String,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let executor = cx.background_executor().clone();
        executor.timer(Duration::from_secs(2)).await;
        window
            .update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(NewSession), cx)
            })
            .ok();
        // ponytail: a script-only wait; the product never polls.
        while workspace.read_with(cx, |w, _| w.panes[0].draft().is_none()) {
            executor.timer(Duration::from_millis(50)).await;
        }
        window
            .update(cx, |_, window, cx| type_text(&prompt, window, cx))
            .ok();
    })
    .detach();
}

/// Scripted run (`WAI_SHOT_OPEN=<files>`): after 1 s, opens `files` (comma-separated, relative
/// to the project) in the editor, the one read last focused; each logs its main-thread time.
#[cfg(feature = "demo")]
fn open_files(
    (window, workspace): (AnyWindowHandle, Entity<Workspace>),
    files: String,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(1)).await;
        window
            .update(cx, |_, window, cx| {
                workspace.update(cx, |w, cx| {
                    for file in files.split(',') {
                        w.open_file(w.project.join(file), None, window, cx);
                    }
                })
            })
            .ok();
    })
    .detach();
}

/// Scripted run: shows the terminal and types `command` and Enter into it
/// (`WAI_SHOT_TERMINAL=<command>`, after 2 s).
#[cfg(feature = "demo")]
async fn run_in_terminal(window: AnyWindowHandle, command: &str, cx: &mut AsyncApp) {
    let executor = cx.background_executor().clone();
    window
        .update(cx, |_, window, cx| {
            window.dispatch_action(Box::new(ToggleTerminal), cx)
        })
        .ok();
    executor.timer(Duration::from_millis(500)).await;
    window
        .update(cx, |_, window, cx| type_text(command, window, cx))
        .ok();
    executor.timer(Duration::from_millis(500)).await;
}

/// Types `text` and Enter into the focused element, as the keyboard would.
#[cfg(feature = "demo")]
fn type_text(text: &str, window: &mut Window, cx: &mut App) {
    let os = cx.platform_info().os;
    for ch in text.chars() {
        let key = if ch == ' ' {
            "space".into()
        } else {
            ch.to_string()
        };
        let mut keystroke = Keystroke::parse_with_os(&key, os).expect("a typed character");
        keystroke.key_char = Some(ch.to_string());
        window.dispatch_keystroke(keystroke, cx);
    }
    let enter = Keystroke::parse_with_os("enter", os).expect("enter");
    window.dispatch_keystroke(enter, cx);
}

/// Saves the window to `path` and quits, offscreen so it also works with the screen locked.
/// With `WAI_SHOT_PROMPT`, once that turn needs the user (a permission or question card) or ends
/// with an Edits block (fase-2-edits.png); otherwise after 2 s,
/// with the terminal panel shown and `echo wai` run in it.
/// `WAI_SHOT=docs/screens/fase-1-sidebar.png WAI_SHOT_PROMPT=… WAI_SHOT_SIDE=1` with a fake
/// agent run with `--sessions 8 --ask-permission --reply-file …`.
/// `WAI_SHOT_AGENTS=1` (with `WAI_SHOT_PROMPT`): the Agents tab (fase-2-agents.png).
/// `WAI_SHOT_FILES=<dir>`: the Files tab with `<dir>` (relative to the project) expanded, and
/// no terminal (fase-2-files.png).
/// `WAI_SHOT_EDITOR=1` (with `WAI_SHOT_OPEN`): the Files tab with `crates/wai/src` expanded,
/// the terminal under the editor, and the "changed on disk" banner on the active tab.
/// `WAI_SHOT_SEARCH=<query>`: the Search tab with `<query>` searched.
/// `WAI_SHOT_SETTINGS=<page key>[?<search>]`: Settings open on that page (`ai`, `appearance`,
/// `mcp`...), with the search typed.
/// `WAI_SHOT_TEMPLATES=1`: the open template menu (fase-2-templates.png).
/// `WAI_SHOT_SCROLLBACK=<command>`: the terminal scrolled back with a selection
/// (fase-2-terminal.png).
/// `WAI_SHOT_CONSENT=<absolute extension folder>`: the Extensions view with the consent dialog
/// for that folder (fase-3-consent.png).
/// `WAI_SHOT_EXTENSIONS=<id>[:<tab>][@available]`: Settings > Extensions on that extension and tab.
/// `WAI_SHOT_PANEL=1`: the first extension panel's tab, an enabled extension having rendered it
/// (fase-3-panel.png).
/// `WAI_SHOT_PALETTE=1`: the command palette open (fase-3-palette.png).
/// `WAI_SHOT_DRAFT=1`: the new-session draft (fix-draft.png).
/// `WAI_SHOT_TREE=<file.json>` (and `WAI_SHOT_SIZE=<w>x<h>`): that panel tree alone, in a 1320x620 window, drawn as a wide
/// sidebar panel is (see `shot_tree`).
/// `WAI_SHOT_HISTORY=1`, with any of the above: the sidebar's History tab.
/// `WAI_SHOT_DRAG=left|center|right`: see `drag_open_row`.
#[cfg(feature = "screenshot")]
fn screenshot(
    (window, workspace): (AnyWindowHandle, Entity<Workspace>),
    path: String,
    cx: &mut App,
) {
    let chat = std::env::var("WAI_SHOT_PROMPT").is_ok();
    cx.spawn(async move |cx| {
        let executor = cx.background_executor().clone();
        executor.timer(Duration::from_secs(2)).await;
        if chat {
            let needs_you = |w: &Workspace, cx: &App| {
                w.panes[0].session().is_some_and(|s| {
                    let model = &s.read(cx).model;
                    model.state == crate::chat::TurnState::NeedsYou
                        || (model.state == crate::chat::TurnState::Idle
                            && (model.items.iter()).any(|i| {
                                matches!(
                                    i,
                                    crate::chat::ChatItem::Edits { .. }
                                        | crate::chat::ChatItem::Agent { .. }
                                )
                            }))
                })
            };
            while !workspace.read_with(cx, needs_you) {
                executor.timer(Duration::from_millis(50)).await;
            }
            // `WAI_SHOT_SIDE`: the first history row opens to the side (fase-1-sidebar.png).
            if std::env::var("WAI_SHOT_SIDE").is_ok() {
                for _ in 0..80 {
                    if workspace.read_with(cx, |w, _| !w.history_rows().is_empty()) {
                        break;
                    }
                    executor.timer(Duration::from_millis(50)).await;
                }
                window
                    .update(cx, |_, window, cx| {
                        workspace.update(cx, |w, cx| {
                            if let Some(row) = w.history_rows().first().map(|&row| row.clone()) {
                                w.resume(&row, true, window, cx);
                            }
                        })
                    })
                    .ok();
                executor.timer(Duration::from_millis(500)).await;
            }
            // `WAI_SHOT_SPLIT`: a second session beside the first.
            if std::env::var("WAI_SHOT_SPLIT").is_ok() {
                window
                    .update(cx, |_, window, cx| {
                        workspace.update(cx, |w, cx| {
                            if let Some(agent) = w.default_agent() {
                                w.start_session(agent, None, true, None, window, cx);
                            }
                            // The first session beside the new one.
                            if let Some(first) = w.sessions.first().cloned() {
                                w.show(first, true, window, cx);
                            }
                        })
                    })
                    .ok();
                executor.timer(Duration::from_secs(3)).await;
            }
            // `WAI_SHOT_AGENTS`: the Agents tab (fase-2-agents.png).
            if std::env::var("WAI_SHOT_AGENTS").is_ok() {
                workspace.update(cx, |w, cx| {
                    w.sidebar_tab = crate::sidebar::SidebarTab::Agents;
                    cx.notify();
                });
                executor.timer(Duration::from_millis(500)).await;
            }
        } else if std::env::var("WAI_SHOT_EDITOR").is_ok() {
            executor.timer(Duration::from_secs(1)).await;
            workspace.update(cx, |w, cx| {
                w.sidebar_tab = crate::sidebar::SidebarTab::Files;
                for dir in ["crates", "crates/wai", "crates/wai/src"] {
                    let dir = w.project.join(dir);
                    w.files.update(cx, |files, cx| files.toggle(dir, cx));
                }
            });
            run_in_terminal(window, "echo wai", cx).await;
            workspace.update(cx, |w, cx| {
                for pane in &w.panes {
                    if let crate::workspace::Pane::Editor(pane) = pane {
                        let tab = pane.read(cx).tabs[pane.read(cx).active].clone();
                        tab.update(cx, |tab, cx| {
                            tab.disk_changed = true;
                            tab.dirty = true;
                            cx.notify();
                        });
                    }
                }
            });
            executor.timer(Duration::from_millis(500)).await;
        } else if let Ok(query) = std::env::var("WAI_SHOT_SEARCH") {
            window
                .update(cx, |_, window, cx| {
                    workspace.update(cx, |w, cx| {
                        w.sidebar_tab = crate::sidebar::SidebarTab::Search;
                        w.search
                            .update(cx, |search, cx| search.type_query(&query, window, cx));
                    })
                })
                .ok();
            executor.timer(Duration::from_secs(1)).await;
        } else if let Ok(spec) = std::env::var("WAI_SHOT_SETTINGS") {
            let (key, query) = spec.split_once('?').unwrap_or((&spec, ""));
            let section = crate::settings_view::NAV
                .iter()
                .flat_map(|(_, sections)| sections.iter().copied())
                .find(|s| s.key() == key)
                .unwrap_or(crate::settings_view::Section::Ai);
            window
                .update(cx, |_, window, cx| {
                    workspace.update(cx, |w, cx| {
                        w.open_settings(section, None, window, cx);
                        if let Some(view) = w.settings_view() {
                            view.update(cx, |v, cx| {
                                v.search.update(cx, |s, cx| s.set_value(query, window, cx))
                            });
                        }
                    })
                })
                .ok();
            executor.timer(Duration::from_secs(2)).await;
        } else if std::env::var("WAI_SHOT_TEMPLATES").is_ok() {
            // `WAI_SHOT_TEMPLATES=1`: the "New from template" menu open (fase-2-templates.png).
            window
                .update(cx, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    gpui_kit::test::TestWindowExt::click(window, "sidebar-templates", cx)
                })
                .ok();
            executor.timer(Duration::from_millis(500)).await;
        } else if let Ok(dir) = std::env::var("WAI_SHOT_CONSENT") {
            window
                .update(cx, |_, window, cx| {
                    workspace.update(cx, |w, cx| {
                        let view = w.show_extensions(window, cx);
                        let source = wai_ext::Source::Folder(dir.into());
                        view.update(cx, |v, cx| v.review(source, None, window, cx));
                    })
                })
                .ok();
            executor.timer(Duration::from_secs(1)).await;
        } else if let Ok(spec) = std::env::var("WAI_SHOT_EXTENSIONS") {
            window
                .update(cx, |_, window, cx| {
                    workspace.update(cx, |w, cx| {
                        let view = w.show_extensions(window, cx);
                        view.update(cx, |v, cx| v.pick(&spec, cx));
                    })
                })
                .ok();
            executor.timer(Duration::from_secs(1)).await;
        } else if let Ok(kind) = std::env::var("WAI_SHOT_DIALOG") {
            // The clone sheet lives in a draft: open one first.
            if kind.starts_with("clone") {
                window
                    .update(cx, |_, window, cx| {
                        window.dispatch_action(Box::new(NewSession), cx)
                    })
                    .ok();
                while workspace.read_with(cx, |w, _| w.panes[0].draft().is_none()) {
                    executor.timer(Duration::from_millis(50)).await;
                }
                window
                    .update(cx, |_, window, cx| {
                        let draft = workspace.read(cx).panes[0].draft().cloned();
                        if let Some(draft) = draft {
                            draft.update(cx, |d, cx| d.clone_dialog(window, cx));
                        }
                    })
                    .ok();
                executor.timer(Duration::from_millis(500)).await;
                if kind == "clone-error" {
                    window
                        .update(cx, |_, window, cx| {
                            window.draw(cx).clear(cx);
                            gpui_kit::test::TestWindowExt::click(window, "clone-choose", cx)
                        })
                        .ok();
                }
            }
            window
                .update(cx, |_, window, cx| {
                    workspace.update(cx, |w, cx| match kind.as_str() {
                        "confirm" => w.confirm(
                            "This session is still working".into(),
                            "Ending it stops its turn. End it anyway?",
                            "End session",
                            |_, _, _| {},
                            window,
                            cx,
                        ),
                        "elsewhere" => {
                            let summary = wai_agent::SessionSummary {
                                id: "shot".into(),
                                cwd: w.project.clone(),
                                title: Some("Palette fuzzy ranking".into()),
                                updated_at: None,
                            };
                            w.warn_elsewhere(summary, |_, _, _| {}, window, cx)
                        }
                        "approval" => {
                            let approval = wai_settings::Approval::Shell {
                                old: None,
                                new: "/opt/homebrew/bin/fish".into(),
                            };
                            w.ask_approval(vec![approval], window, cx)
                        }
                        _ => {}
                    })
                })
                .ok();
            executor.timer(Duration::from_millis(800)).await;
        } else if std::env::var("WAI_SHOT_EMPTY").is_ok() {
            // `WAI_SHOT_EMPTY=1`: the empty pane once the agent is ready (the first-run card), or
            // with an agent whose CLI is missing (its not-installed card).
            executor.timer(Duration::from_secs(2)).await;
        } else if std::env::var("WAI_SHOT_TOAST").is_ok() {
            window
                .update(cx, |_, window, cx| {
                    use crate::campo::toast;
                    let notes = [
                        toast::needs_you("Fix flaky ext_host tests needs you", cx)
                            .message("Claude wants to edit 2 files.")
                            .autohide(false),
                        toast::warn("At most 8 terminals", cx)
                            .message("Close one to open another.")
                            .autohide(false),
                        toast::fail("Could not install Remote", cx)
                            .message("The download failed. Check your network and try again.")
                            .autohide(false),
                        toast::done("Updated Routines to 0.4.0", cx).autohide(false),
                        toast::info("wai 0.34.0 is available", cx)
                            .message("It downloads in the background.")
                            .autohide(false),
                    ];
                    for note in notes {
                        window.push_notification(note, cx);
                    }
                })
                .ok();
            executor.timer(Duration::from_secs(1)).await;
        } else if std::env::var("WAI_SHOT_PALETTE").is_ok() {
            window
                .update(cx, |_, window, cx| {
                    window.dispatch_action(Box::new(OpenPalette), cx)
                })
                .ok();
            executor.timer(Duration::from_millis(500)).await;
        } else if std::env::var("WAI_SHOT_PANEL").is_ok() {
            workspace.update(cx, |w, cx| {
                let first = w.ext_host.read(cx).panels().first();
                if let Some(panel) = first.map(|p| p.view.entity_id()) {
                    w.sidebar_tab = crate::sidebar::SidebarTab::Panel(panel);
                    cx.notify();
                }
            });
            executor.timer(Duration::from_millis(500)).await;
        } else if let Ok(dir) = std::env::var("WAI_SHOT_FILES") {
            workspace.update(cx, |w, cx| {
                w.sidebar_tab = crate::sidebar::SidebarTab::Files;
                let dir = w.project.join(dir);
                w.files.update(cx, |files, cx| files.toggle(dir, cx));
            });
            executor.timer(Duration::from_millis(500)).await;
        } else if let Ok(zone) = std::env::var("WAI_SHOT_DRAG") {
            drag_open_row((window, workspace.clone()), &zone, cx).await;
        } else if let Ok(command) = std::env::var("WAI_SHOT_SCROLLBACK") {
            // `WAI_SHOT_SCROLLBACK=<command>`: its output scrolled back 20 lines, one row
            // selected (fase-2-terminal.png).
            run_in_terminal(window, &command, cx).await;
            executor.timer(Duration::from_millis(500)).await;
            workspace.update(cx, |w, cx| {
                if let Some(terminal) = w.terminal() {
                    terminal.update(cx, |t, cx| t.show_history(20, 3, cx));
                }
            });
        } else if std::env::var("WAI_SHOT_DRAFT").is_err() {
            run_in_terminal(window, "echo wai", cx).await;
        }
        // `WAI_SHOT_DRAFT=1`: the new-session draft, nothing sent.
        if std::env::var("WAI_SHOT_DRAFT").is_ok() {
            window
                .update(cx, |_, window, cx| {
                    window.dispatch_action(Box::new(NewSession), cx)
                })
                .ok();
            while workspace.read_with(cx, |w, _| w.panes[0].draft().is_none()) {
                executor.timer(Duration::from_millis(50)).await;
            }
            executor.timer(Duration::from_millis(500)).await;
        }
        if std::env::var("WAI_SHOT_HISTORY").is_ok() {
            workspace.update(cx, |w, cx| {
                w.sidebar_tab = crate::sidebar::SidebarTab::History;
                cx.notify();
            });
        }
        // A resizable group settles its sizes in a notify deferred past the draw, so each
        // draw gets its own update.
        for _ in 0..3 {
            window
                .update(cx, |_, window, cx| window.draw(cx).clear(cx))
                .ok();
            executor.timer(Duration::from_millis(100)).await;
        }
        let image = window.update(cx, |_, window, _| window.render_to_image());
        match image.and_then(|image| Ok(image?.save(&path)?)) {
            Ok(()) => eprintln!("wai: screenshot saved to {path}"),
            Err(e) => eprintln!("wai: screenshot failed: {e}"),
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// `WAI_SHOT_TREE`: the panel tree in `json` (the `panel` value an extension sends), under the
/// sidebar's card, saved to `png` after 1 s; wai quits.
#[cfg(feature = "screenshot")]
struct ShotTree(Entity<crate::ext_panel::ExtPanel>);

#[cfg(feature = "screenshot")]
impl Render for ShotTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .p_1()
            .bg(gpui_kit::component::ActiveTheme::theme(&**cx).sidebar)
            .child(
                crate::aurora::card(false, cx)
                    .size_full()
                    .py_2()
                    .child(self.0.clone()),
            )
    }
}

#[cfg(feature = "screenshot")]
fn shot_tree(json: PathBuf, png: String, options: WindowOptions, cx: &mut App) {
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&json).expect("read WAI_SHOT_TREE"))
            .expect("WAI_SHOT_TREE json");
    // `WAI_SHOT_SIZE=<w>x<h>` resizes the window (default 1320x620).
    let (w, h) = (std::env::var("WAI_SHOT_SIZE").ok())
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((1320., 620.));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(w), px(h)),
            cx,
        ))),
        ..options
    };
    let (window, _) = gpui_kit::open_window(options, cx, |_, cx| {
        let panel = cx.new(|_| crate::ext_panel::ExtPanel::new("WayCarbon".into()));
        panel.update(cx, |p, cx| p.set_tree(wai_ext::panel::parse(&value), cx));
        cx.new(|_| ShotTree(panel))
    })
    .expect("open window");
    cx.activate(true);
    cx.spawn(async move |cx| {
        let executor = cx.background_executor().clone();
        executor.timer(Duration::from_secs(1)).await;
        for _ in 0..3 {
            window
                .update(cx, |_, window, cx| window.draw(cx).clear(cx))
                .ok();
            executor.timer(Duration::from_millis(100)).await;
        }
        let image = window.update(cx, |_, window, _| window.render_to_image());
        match image.and_then(|image| Ok(image?.save(&png)?)) {
            Ok(()) => eprintln!("wai: screenshot saved to {png}"),
            Err(e) => eprintln!("wai: screenshot failed: {e}"),
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// R89, scripted: the last Open row dragged over the first pane's `zone` (`left`, `center` or
/// `right`) and held, the zone lit under the preview; with `WAI_SHOT_DROP=1`, dropped there.
/// Each pointer event gets its own update, as a real pointer's do.
#[cfg(feature = "screenshot")]
async fn drag_open_row(
    (window, workspace): (AnyWindowHandle, Entity<Workspace>),
    zone: &str,
    cx: &mut AsyncApp,
) {
    use gpui_kit::test::TestWindowExt as _;
    let x = match zone {
        "left" => 0.1,
        "right" => 0.9,
        _ => 0.5,
    };
    let points = window.update(cx, |_, window, cx| {
        window.draw(cx).clear(cx);
        let w = workspace.read(cx);
        let row = w.sessions.len().checked_sub(1)?;
        let first = w.panes[0].session()?.entity_id();
        let from = window.try_find(("open", row))?.bounds().center();
        let (title, close) = {
            let pane = window.within(ElementId::View(first));
            (
                pane.find("session-title").bounds(),
                pane.find("session-close").bounds(),
            )
        };
        // The header's 12 px padding on each side.
        let (left, right) = (title.left() - px(12.), close.right() + px(12.));
        let to = point(
            left + (right - left) * x,
            window.viewport_size().height / 2.,
        );
        Some((from, to))
    });
    let Ok(Some((from, to))) = points else {
        return eprintln!("wai: no Open row or session pane to drag");
    };
    let (none, left) = (Modifiers::none(), Some(MouseButton::Left));
    let mouse_move = |position, pressed_button| {
        let modifiers = none;
        MouseMoveEvent {
            position,
            pressed_button,
            modifiers,
        }
        .to_platform_input()
    };
    let mut events = vec![
        mouse_move(from, None),
        MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers: none,
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input(),
        mouse_move(from + point(px(8.), px(0.)), left),
        mouse_move(to, left),
    ];
    if std::env::var("WAI_SHOT_DROP").is_ok() {
        let up = MouseUpEvent {
            button: MouseButton::Left,
            position: to,
            modifiers: none,
            click_count: 1,
        };
        events.push(up.to_platform_input());
    }
    for event in events {
        window
            .update(cx, |_, window, cx| {
                window.dispatch_event(event, cx);
                window.draw(cx).clear(cx);
            })
            .ok();
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
}

#[cfg(test)]
mod tests {
    /// Off macOS, terminal focused: the shell gets ctrl-c/v/n/w/t/o/q, the app's actions move to
    /// ctrl-shift (copy and paste are ctrl-shift-c/v off macOS already).
    #[test]
    fn windows_terminal_keymap_table() {
        let table: Vec<(&str, &str)> = super::terminal_ctrl_keymap()
            .iter()
            .map(|(keys, action)| (*keys, action.name()))
            .collect();
        let shell = "zed::NoAction";
        let expected = [
            ("ctrl-c", shell),
            ("ctrl-v", shell),
            ("ctrl-n", shell),
            ("ctrl-w", shell),
            ("ctrl-t", shell),
            ("ctrl-o", shell),
            ("ctrl-q", shell),
            ("ctrl-k", shell),
            ("ctrl-shift-n", "wai::NewSession"),
            ("ctrl-shift-t", "wai::NewTerminal"),
            ("ctrl-shift-w", "wai::CloseTerminal"),
            ("ctrl-shift-o", "wai::OpenFolder"),
            ("ctrl-shift-q", "wai::Quit"),
            ("ctrl-shift-k", "wai::FilterSessions"),
        ];
        assert_eq!(table, expected);
    }
}
