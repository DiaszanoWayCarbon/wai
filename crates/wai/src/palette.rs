//! The command palette (⌘⇧P): wai's own actions, the templates, the enabled extensions'
//! commands and a new session per agent, filtered as the user types.

use std::rc::Rc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::*;
use wai_ext::panel::clamp;
use wai_ext::{CommandSpec, ExtId};
use wai_settings::agent_label;

use crate::app::{NewSession, OpenFolder, OpenPalette, ToggleSidebar, ToggleTerminal};
use crate::appearance::fonts;
use crate::settings_view::Section;
use crate::sidebar::SidebarTab;
use crate::workspace::Workspace;
use crate::{aurora, campo};

/// The groups with the rows whose label holds `query` (lowercase); a group with none goes.
fn filter(groups: &[Group], query: &str) -> Vec<Group> {
    let rows = |rows: &Vec<(SharedString, Entry)>| {
        (rows.iter())
            .filter(|(label, _)| label.to_lowercase().contains(query))
            .cloned()
            .collect::<Vec<_>>()
    };
    (groups.iter())
        .map(|(heading, list)| (*heading, rows(list)))
        .filter(|(_, list)| !list.is_empty())
        .collect()
}

/// What the theme's accent was before the palette painted its selected row blue.
struct Accent(Hsla, Hsla);
impl Global for Accent {}

/// The command paints its selected row with the theme's `accent`: the palette's is the blue.
/// Menus and buttons read `tokens.accent` and keep the grey. `restore_accent` puts it back.
fn blue_rows(cx: &mut App) {
    if cx.has_global::<Accent>() {
        return;
    }
    let boreal = aurora::boreal(cx);
    let on = crate::appearance::colors::Palette::global(cx).on_boreal;
    let theme = gpui_kit::component::Theme::global_mut(cx);
    let saved = Accent(theme.accent, theme.accent_foreground);
    (theme.accent, theme.accent_foreground) = (boreal, on);
    cx.set_global(saved);
}

/// Gives the theme's accent back once no dialog is open.
pub(crate) fn restore_accent(cx: &mut App) {
    if let Some(Accent(accent, foreground)) = cx.try_global::<Accent>().map(|a| Accent(a.0, a.1)) {
        let theme = gpui_kit::component::Theme::global_mut(cx);
        (theme.accent, theme.accent_foreground) = (accent, foreground);
        cx.remove_global::<Accent>();
    }
}

/// A label an extension wrote (a title, a template or agent name), one line.
pub(crate) const TITLE_CHARS: usize = 80;

#[derive(Clone)]
pub(crate) enum Entry {
    NewSession,
    ToggleTerminal,
    ToggleSidebar,
    OpenFolder,
    Tab(SidebarTab),
    MoveAgents,
    Extensions,
    Settings,
    CopyDiagnostics,
    Template(usize),
    Command(ExtId, CommandSpec),
    NewSessionWith(String),
}

impl Entry {
    /// The icon at the start of the row.
    fn icon(&self) -> Lucide {
        match self {
            Entry::NewSession => Lucide::Plus,
            Entry::ToggleTerminal => Lucide::SquareTerminal,
            Entry::ToggleSidebar => Lucide::PanelLeft,
            Entry::OpenFolder => Lucide::FolderOpen,
            Entry::Tab(SidebarTab::Search) => Lucide::Search,
            Entry::Tab(SidebarTab::History) => Lucide::RotateCcwClock,
            Entry::Tab(SidebarTab::Files) => Lucide::FolderTree,
            Entry::Tab(_) => Lucide::Bot,
            Entry::MoveAgents => Lucide::PanelRight,
            Entry::Extensions => Lucide::Blocks,
            Entry::Settings => Lucide::Settings,
            Entry::CopyDiagnostics => Lucide::Copy,
            Entry::Template(_) => Lucide::LayoutTemplate,
            Entry::Command(..) => Lucide::Zap,
            Entry::NewSessionWith(_) => Lucide::Bot,
        }
    }

    /// The shortcut shown at the right of the row, when the entry has one.
    fn keys(&self) -> Option<&'static str> {
        let mac = cfg!(target_os = "macos");
        let pick = |mac_keys, other| Some(if mac { mac_keys } else { other });
        match self {
            Entry::NewSession => pick("⌘N", "Ctrl+N"),
            Entry::ToggleTerminal => pick("⌃`", "Ctrl+`"),
            Entry::ToggleSidebar => pick("⌘B", "Ctrl+B"),
            Entry::OpenFolder => pick("⌘O", "Ctrl+O"),
            Entry::Settings => pick("⌘,", "Ctrl+,"),
            _ => None,
        }
    }
}

/// A heading and its rows, each a label and what it runs.
pub(crate) type Group = (&'static str, Vec<(SharedString, Entry)>);

impl Workspace {
    /// The palette's groups in order; empty ones are left out.
    pub(crate) fn palette(&self, cx: &App) -> Vec<Group> {
        let move_agents = match self.agents_right {
            true => "Move Agents to the sidebar",
            false => "Move Agents to the right",
        };
        let wai = vec![
            ("New session".into(), Entry::NewSession),
            ("Toggle terminal".into(), Entry::ToggleTerminal),
            ("Toggle sidebar".into(), Entry::ToggleSidebar),
            ("Open folder…".into(), Entry::OpenFolder),
            ("Search".into(), Entry::Tab(SidebarTab::Search)),
            ("History".into(), Entry::Tab(SidebarTab::History)),
            ("Files".into(), Entry::Tab(SidebarTab::Files)),
            ("Agents".into(), Entry::Tab(SidebarTab::Agents)),
            (move_agents.into(), Entry::MoveAgents),
            ("Extensions".into(), Entry::Extensions),
            ("Settings".into(), Entry::Settings),
            ("Copy diagnostics".into(), Entry::CopyDiagnostics),
        ];
        let templates = (self.all_templates(cx).into_iter().enumerate())
            .map(|(ix, t)| (clamp(&t.name, TITLE_CHARS).into(), Entry::Template(ix)));
        let commands = (self.ext_host.read(cx).commands().into_iter()).map(|(ext, command)| {
            let label = clamp(&command.title, TITLE_CHARS).into();
            (label, Entry::Command(ext, command))
        });
        let agents = (self.registry.read(cx).names().into_iter()).map(|a| {
            let label = clamp(
                &format!("New session with {}", agent_label(&a)),
                TITLE_CHARS,
            )
            .into();
            (label, Entry::NewSessionWith(a))
        });
        let groups = [
            ("wai", wai),
            ("Templates", templates.collect()),
            ("Commands", commands.collect()),
            ("Agents", agents.collect()),
        ];
        groups.into_iter().filter(|(_, g)| !g.is_empty()).collect()
    }

    /// Opens the palette over the window; Enter (or a click) runs the row and closes it,
    /// Escape closes it.
    pub(crate) fn open_palette(
        &mut self,
        _: &OpenPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let all = self.palette(cx);
        let state = cx.new(|cx| CommandState::new(window, cx));
        // The capsule field is ours (the command's own search row is a plain line), so the
        // palette filters too: the command shows the rows that hold what was typed.
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("Run a command…"));
        let typed = cx.subscribe_in(&field, window, |_, _, event: &InputEvent, window, _| {
            if matches!(event, InputEvent::Change) {
                window.refresh();
            }
        });
        let (this, palette) = (cx.entity().downgrade(), state.clone());
        let input = field.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let _typed = &typed;
            blue_rows(cx);
            let query = input.read(cx).value().trim().to_lowercase();
            let groups = Rc::new(filter(&all, &query));
            let this = this.clone();
            let input = input.clone();
            let command =
                (groups.iter()).fold(Command::new(&palette), |command, (heading, rows)| {
                    let items = rows.iter().map(|(label, entry)| {
                        let (text, icon, keys) = (label.clone(), entry.icon(), entry.keys());
                        // The row draws its own icon and shortcut; the label still filters.
                        CommandItem::new().label(label.clone()).child(move |_, cx| {
                            let faint = aurora::nevoa(cx);
                            h_flex()
                                .w_full()
                                .gap_2()
                                .items_center()
                                .child(Icon::new(icon).with_size(px(14.)).text_color(faint))
                                .child(div().flex_1().min_w_0().truncate().child(text.clone()))
                                .children(keys.map(|keys| {
                                    div()
                                        .flex_none()
                                        .text_size(fonts::ui(cx, 12.))
                                        .text_color(faint)
                                        .child(keys)
                                }))
                        })
                    });
                    command.group(CommandGroup::new().label(*heading).items(items))
                });
            let command = command
                .bordered(false)
                .searchable(false)
                // Room for the extensions' groups below wai's own.
                .max_h(px(480.))
                .bg(gpui_kit::transparent_black())
                .header(move |_, _, cx| {
                    let faint = aurora::nevoa(cx);
                    let field = campo::field(h_flex(), false, cx)
                        .h(px(36.))
                        .rounded_full()
                        .pl_3()
                        .pr_2()
                        .gap_2()
                        .items_center()
                        .child(
                            Icon::new(Lucide::Search)
                                .with_size(px(15.))
                                .text_color(faint),
                        )
                        .child(Input::new(&input).appearance(false).flex_1())
                        .child(
                            div()
                                .text_size(fonts::ui(cx, 12.))
                                .text_color(faint)
                                .child("Esc"),
                        );
                    div().px_3().pt_3().pb_2().child(field)
                })
                .footer(|_, _, cx| {
                    let hint = |keys: &'static str, what: &'static str| {
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(campo::keycap(keys, cx))
                            .child(what)
                    };
                    h_flex()
                        .px_3()
                        .py_2()
                        .gap_4()
                        .border_t_1()
                        .border_color(aurora::borda(cx))
                        .text_size(fonts::ui(cx, 12.))
                        .text_color(aurora::nevoa(cx))
                        .child(hint("↑↓", "to move"))
                        .child(hint("Return", "to run"))
                        .child(hint("Esc", "to close"))
                })
                .on_confirm(move |ix, window, cx| {
                    let entry = (groups.get(ix.section))
                        .and_then(|(_, rows)| rows.get(ix.row))
                        .map(|(_, entry)| entry.clone());
                    window.close_dialog(cx);
                    if let Some(entry) = entry {
                        this.update(cx, |this, cx| this.run_entry(entry, window, cx))
                            .ok();
                    }
                });
            dialog
                .close_button(false)
                .w(px(680.))
                .margin_top(px(72.))
                .rounded(px(16.))
                .p_0()
                .bg(aurora::glass(cx))
                .border_color(aurora::borda_forte(cx))
                .child(command)
        });
        field.update(cx, |f, cx| f.focus(window, cx));
    }

    fn run_entry(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        match entry {
            Entry::NewSession => self.new_session(&NewSession, window, cx),
            Entry::ToggleTerminal => self.toggle_terminal(&ToggleTerminal, window, cx),
            Entry::ToggleSidebar => self.toggle_sidebar(&ToggleSidebar, window, cx),
            Entry::OpenFolder => self.open_folder(&OpenFolder, window, cx),
            Entry::MoveAgents => self.move_agents(cx),
            // On the right, Agents has no tab: its panel shows.
            Entry::Tab(SidebarTab::Agents) if self.agents_right => {
                self.agents_collapsed = false;
                self.save_state(cx);
                cx.notify();
            }
            Entry::Tab(tab) => {
                self.show_tab(tab, cx);
                if tab == SidebarTab::Search {
                    let focus = self.search.read(cx).query_focus(cx);
                    window.focus(&focus, cx);
                }
            }
            Entry::Extensions => {
                self.show_extensions(window, cx);
            }
            Entry::Settings => self.open_settings(Section::Ai, None, window, cx),
            Entry::CopyDiagnostics => self.copy_diagnostics(window, cx),
            Entry::Template(ix) => self.start_template(ix, window, cx),
            Entry::Command(ext, command) => self.run_ext_command(&ext, command, window, cx),
            Entry::NewSessionWith(agent) => self.open_draft(agent, None, window, cx),
        }
    }
}

/// The real-process tests: extensions are `/bin/sh` scripts.
#[cfg(all(test, unix))]
mod tests {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use serde_json::json;
    use wai_settings::{Settings, Template};

    use crate::ext_host::tests::{bodies, install, log_path, logged, workspace_at};
    use crate::settings_view::Section;
    use crate::sidebar::SidebarTab;
    use crate::workspace::Workspace;
    use crate::workspace::tests::{fake_settings, open};

    const MANIFEST: &str = "id = \"sample\"\nname = \"Sample\"\nversion = \"1.0.0\"\n\
        permissions = [\"process\"]\n[process]\ncommand = \"bin/run\"\n\
        [[contributes.templates]]\nname = \"Triage\"\nprompt = \"Triage the new issues\"\n\
        [[contributes.commands]]\nid = \"review\"\ntitle = \"Review the diff\"\n\
        prompt = \"Review the open diff\"\n\
        [[contributes.commands]]\nid = \"sync\"\ntitle = \"Sync cards\"\n\
        [[contributes.agents]]\nname = \"echo\"\ncommand = \"bin/agent\"\n";

    fn labels(
        workspace: &Entity<Workspace>,
        cx: &mut VisualTestContext,
    ) -> Vec<(String, Vec<String>)> {
        workspace.read_with(cx, |w, cx| {
            let groups = w.palette(cx).into_iter();
            let label = |(heading, rows): (&str, Vec<_>)| {
                let rows = rows
                    .into_iter()
                    .map(|(l, _): (gpui_kit::SharedString, _)| l.to_string());
                (heading.to_string(), rows.collect())
            };
            groups.map(label).collect()
        })
    }

    fn dialog(cx: &mut VisualTestContext) -> bool {
        cx.update(|window, cx| window.has_active_dialog(cx))
    }

    /// ⌘⇧P, `query`, Enter: runs the first row that matches.
    fn run(query: &str, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("secondary-shift-p");
        assert!(dialog(cx), "the palette opens");
        cx.simulate_input(query);
        cx.simulate_keystrokes("enter");
        assert!(!dialog(cx), "Enter closes the palette");
    }

    /// Built-ins, then the user's and the extensions' templates, the extensions' commands, and a
    /// new session per agent (the settings' and the extensions').
    #[gpui_kit::test]
    fn palette_lists_builtin_templates_and_ext_commands(cx: &mut TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config");
        install(tmp.path(), &config, MANIFEST, "", "");
        let (workspace, cx) = workspace_at(&config, fake_settings(""), cx);
        workspace.update(cx, |w, _| {
            w.templates = vec![Template {
                name: "Release notes".into(),
                agent: None,
                prompt: "Write them".into(),
            }]
        });

        let strings = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            labels(&workspace, cx),
            [
                (
                    "wai".into(),
                    strings(&[
                        "New session",
                        "Toggle terminal",
                        "Toggle sidebar",
                        "Open folder…",
                        "Search",
                        "History",
                        "Files",
                        "Agents",
                        "Move Agents to the right",
                        "Extensions",
                        "Settings",
                        "Copy diagnostics"
                    ])
                ),
                ("Templates".into(), strings(&["Release notes", "Triage"])),
                (
                    "Commands".into(),
                    strings(&["Review the diff", "Sync cards"])
                ),
                (
                    "Agents".into(),
                    strings(&["New session with fake", "New session with sample/echo"])
                ),
            ]
        );

        run("files", cx);
        assert_eq!(
            workspace.read_with(cx, |w, _| w.sidebar_tab),
            SidebarTab::Files
        );
        cx.simulate_keystrokes("secondary-shift-p");
        cx.simulate_input("extensions");
        cx.simulate_keystrokes("enter");
        workspace.read_with(cx, |w, cx| {
            let section = w.settings_view().map(|v| v.read(cx).section());
            assert_eq!(section, Some(Section::Extensions));
        });
        cx.simulate_keystrokes("escape");
        assert!(!dialog(cx));
        // Moved to the right, "Agents" shows the panel: the sidebar has no such tab.
        run("move agents", cx);
        assert!(workspace.read_with(cx, |w, _| w.agents_right));
        workspace.update(cx, |w, _| w.agents_collapsed = true);
        run("agents", cx);
        workspace.read_with(cx, |w, _| {
            assert!(!w.agents_collapsed);
            assert_eq!(w.sidebar_tab, SidebarTab::Files);
        });
        let (_, wai) = labels(&workspace, cx).remove(0);
        assert!(wai.contains(&"Move Agents to the sidebar".to_string()));
        run("move agents", cx);
        assert!(workspace.read_with(cx, |w, _| !w.agents_right));
        cx.simulate_keystrokes("secondary-shift-p");
        cx.simulate_keystrokes("escape");
        assert!(!dialog(cx), "Escape closes it");
    }

    #[gpui_kit::test]
    fn palette_lists_copy_diagnostics(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx, Settings::default());
        let (_, wai) = labels(&workspace, cx).remove(0);
        assert!(wai.contains(&"Copy diagnostics".to_string()));
    }

    /// A built-in shows its name, not its id.
    #[gpui_kit::test]
    fn palette_names_builtin_agents(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx, Settings::default());
        let groups = labels(&workspace, cx);
        let (_, agents) = groups.iter().find(|(h, _)| h == "Agents").unwrap();
        assert_eq!(
            agents,
            &[
                "New session with Antigravity",
                "New session with Claude",
                "New session with Codex",
                "New session with Copilot"
            ]
        );
    }

    /// A command without a prompt goes to the extension's process as `command/run`.
    #[gpui_kit::test]
    fn process_command_sends_command_run(cx: &mut TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config");
        install(tmp.path(), &config, MANIFEST, "", "");
        let (_, cx) = workspace_at(&config, fake_settings(""), cx);
        let log = log_path(tmp.path(), "sample");
        logged(&log, "initialize", cx, |l| {
            !bodies(l, "initialize").is_empty()
        });

        run("sync cards", cx);
        let lines = logged(&log, "command/run", cx, |l| {
            !bodies(l, "command/run").is_empty()
        });
        assert_eq!(bodies(&lines, "command/run"), [json!({"id": "sync"})]);
    }

    /// A prompt-only command (no process needed) starts a session with its prompt pre-filled,
    /// not sent, like a template.
    #[gpui_kit::test]
    fn prompt_only_command_prefills(cx: &mut TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("config");
        let manifest = "id = \"prompts\"\nname = \"Prompts\"\nversion = \"1.0.0\"\n\
            [[contributes.commands]]\nid = \"review\"\ntitle = \"Review the diff\"\n\
            prompt = \"Review the open diff\"\n";
        let src = tmp.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join(wai_ext::MANIFEST_FILE), manifest).unwrap();
        let mut store = wai_ext::ExtStore::open(&config);
        let staged = store.stage(&wai_ext::Source::Folder(src)).unwrap();
        store.commit(staged, vec![]).unwrap();
        let (workspace, cx) = workspace_at(&config, fake_settings(""), cx);

        run("review the diff", cx);
        let draft = workspace.read_with(cx, |w, _| w.panes[0].draft().cloned().unwrap());
        assert_eq!(
            draft.read_with(cx, |d, cx| d.text(cx)),
            "Review the open diff"
        );
        assert!(workspace.read_with(cx, |w, _| w.sessions.is_empty()));
    }

    /// "New session with X" opens a draft of X; nothing starts.
    #[gpui_kit::test]
    fn palette_new_session_with_opens_a_draft(cx: &mut TestAppContext) {
        let mut settings = fake_settings("");
        let agent = settings.agents["fake"].clone();
        settings.agents.insert("b".into(), agent);
        let (workspace, cx) = open(cx, settings);
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| {
                w.run_entry(super::Entry::NewSessionWith("b".into()), window, cx)
            })
        });
        workspace.read_with(cx, |w, cx| {
            let draft = w.panes[0].draft().expect("a draft");
            assert_eq!(draft.read(cx).agent, "b");
            assert!(w.sessions.is_empty());
            assert!(w.registry.read(cx).status("b").is_none());
        });
    }
}
