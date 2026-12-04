use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;
use wai_agent::SessionSummary;

use crate::app::{CloseTerminal, NewTerminal, NextTerminal, PrevTerminal, ToggleTerminal};
use crate::appearance::fonts;
use crate::aurora;
use crate::campo;
use crate::terminal_view::{TerminalChanged, TerminalView};
use crate::workspace::Workspace;

pub(crate) const MAX_TERMINALS: usize = 8;

/// One shell in the bottom panel; `number` is its label and is never reused.
pub(crate) struct TerminalTab {
    pub(crate) view: Entity<TerminalView>,
    pub(crate) number: u32,
    /// The Claude Code conversation wai resumed in it: "Continue in chat" takes it back.
    pub(crate) claude: Option<SessionSummary>,
    _changed: Subscription,
}

/// A small clickable icon in the terminal's foreground colour.
fn strip_icon(id: impl Into<ElementId>, icon: IconName, fg: Hsla) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .p_1()
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(fg.alpha(0.7))
        .hover(|el| el.text_color(fg).bg(fg.alpha(0.1)))
        .child(Icon::new(icon).with_size(px(12.)))
}

/// The tab's text: the shell's title without control characters, cut to 24 characters, else
/// "Terminal N".
fn tab_label(number: u32, title: Option<&str>) -> String {
    let title: String = title
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let title = title.trim();
    match title.chars().count() {
        0 => format!("Terminal {number}"),
        1..=24 => title.to_string(),
        _ => title.chars().take(23).chain(['…']).collect(),
    }
}

impl Workspace {
    /// The active terminal.
    pub(crate) fn terminal(&self) -> Option<&Entity<TerminalView>> {
        self.terminals.get(self.active_terminal).map(|t| &t.view)
    }

    /// The panel's content: the tab strip over the active terminal.
    pub(crate) fn render_terminal_panel(
        &self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let fg = aurora::tinta_2(cx);
        let selected = aurora::noite_2(cx);
        let tabs = self.terminals.iter().enumerate().map(|(ix, tab)| {
            let label = tab_label(tab.number, tab.view.read(cx).title());
            let active = ix == self.active_terminal;
            let mut chip = h_flex()
                .id(("terminal-tab", ix))
                .role(Role::Tab)
                .aria_label(label.clone())
                .h(px(24.))
                .pl_3()
                .pr_1()
                .gap_1()
                .rounded_full()
                .text_size(fonts::ui(cx, 12.))
                .cursor_pointer()
                .text_color(if active { fg } else { fg.alpha(0.6) })
                .hover(|el| el.bg(fg.alpha(0.08)))
                .child(div().whitespace_nowrap().child(label))
                .child(
                    strip_icon(("terminal-tab-close", ix), IconName::Close, fg)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_terminal(ix, window, cx);
                        }))
                        .test_support(),
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.select_terminal(ix, window, cx)),
                );
            if active {
                chip = chip.bg(selected).border_1().border_color(aurora::borda(cx));
            }
            // Registers the id so tests can find and click it (a Button does it itself).
            chip.test_support()
        });
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .h(px(28.))
                    .flex_none()
                    .gap_1()
                    .items_center()
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_1()
                            .overflow_x_hidden()
                            .children(tabs)
                            .child(
                                strip_icon("new-terminal", IconName::Plus, fg)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_terminal(window, cx);
                                    }))
                                    .test_support(),
                            ),
                    )
                    .child(div().flex_1())
                    .children(self.chat_button(fg, cx))
                    .child(
                        div()
                            .flex_none()
                            .text_size(fonts::ui(cx, 12.))
                            .text_color(fg.alpha(0.6))
                            .child(format!(
                                "{} of {MAX_TERMINALS} terminals",
                                self.terminals.len()
                            )),
                    )
                    .child(
                        strip_icon("hide-terminal", IconName::ChevronDown, fg)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_terminal(&ToggleTerminal, window, cx);
                            }))
                            .test_support(),
                    ),
            )
            .child(div().flex_1().min_h_0().children(self.terminal().cloned()))
    }

    /// Shows the terminal panel, with a first tab created in the project folder on the first
    /// toggle (a shell that exited starts again), and focuses it. Hiding it hands the focus back
    /// to the focused pane.
    pub(crate) fn toggle_terminal(
        &mut self,
        _: &ToggleTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.terminal_visible {
            self.terminal_visible = false;
            self.save_state(cx);
            return self.focus_pane(self.focused_pane, window, cx);
        }
        if self.terminals.is_empty() {
            self.open_terminal(window, cx);
            return;
        }
        self.terminal_visible = true;
        // It lives in the main area.
        self.main_closed = false;
        self.leave_wide(cx);
        self.save_state(cx);
        if let Some(terminal) = self.terminal() {
            terminal.update(cx, |t, cx| t.activate(window, cx));
        }
        cx.notify();
    }

    pub(crate) fn new_terminal(
        &mut self,
        _: &NewTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_terminal(window, cx);
    }

    pub(crate) fn close_terminal_action(
        &mut self,
        _: &CloseTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_terminal(self.active_terminal, window, cx);
    }

    pub(crate) fn next_terminal_action(
        &mut self,
        _: &NextTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let len = self.terminals.len();
        if len > 0 {
            self.select_terminal((self.active_terminal + 1) % len, window, cx);
        }
    }

    pub(crate) fn prev_terminal_action(
        &mut self,
        _: &PrevTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let len = self.terminals.len();
        if len > 0 {
            self.select_terminal((self.active_terminal + len - 1) % len, window, cx);
        }
    }

    /// Shows the panel and adds a terminal tab in the project folder, active and focused.
    pub(crate) fn open_terminal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalView>> {
        if self.terminals.len() >= MAX_TERMINALS {
            let notice = format!("At most {MAX_TERMINALS} terminals");
            let notice = campo::toast::warn(notice, cx).message("Close one to open another.");
            window.push_notification(notice, cx);
            return None;
        }
        let (shell, cwd) = (self.shell.clone(), self.project.clone());
        let view = cx.new(|cx| TerminalView::new(shell, cwd, cx));
        let changed = cx.subscribe(&view, |_, _, _: &TerminalChanged, cx| cx.notify());
        self.terminals.push(TerminalTab {
            view: view.clone(),
            number: self.next_terminal,
            claude: None,
            _changed: changed,
        });
        self.next_terminal += 1;
        self.active_terminal = self.terminals.len() - 1;
        self.terminal_visible = true;
        self.main_closed = false;
        self.leave_wide(cx);
        self.save_state(cx);
        view.update(cx, |t, cx| t.activate(window, cx));
        cx.notify();
        Some(view)
    }

    pub(crate) fn select_terminal(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ix >= self.terminals.len() {
            return;
        }
        self.active_terminal = ix;
        self.terminals[ix]
            .view
            .update(cx, |t, cx| t.activate(window, cx));
        cx.notify();
    }

    /// Closes tab `ix`, after asking when a command is still running in it.
    pub(crate) fn close_terminal(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.terminals.get(ix) else {
            return;
        };
        if !tab.view.read(cx).busy() {
            return self.remove_terminal(ix, window, cx);
        }
        let number = tab.number;
        self.confirm(
            "A command is still running".into(),
            "Closing this terminal ends it. Close it anyway?",
            "Close terminal",
            move |this, window, cx| {
                // The tabs may have shifted while the dialog was open.
                if let Some(ix) = this.terminals.iter().position(|t| t.number == number) {
                    this.remove_terminal(ix, window, cx);
                }
            },
            window,
            cx,
        );
    }

    /// Removes tab `ix`, which stops its shell. The last one takes the panel with it.
    fn remove_terminal(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.terminals.remove(ix);
        if self.terminals.is_empty() {
            self.terminal_visible = false;
            self.active_terminal = 0;
            self.save_state(cx);
            self.focus_pane(self.focused_pane, window, cx);
        } else {
            if ix < self.active_terminal || self.active_terminal == self.terminals.len() {
                self.active_terminal -= 1;
            }
            self.save_state(cx);
            self.select_terminal(self.active_terminal, window, cx);
        }
        cx.notify();
    }

    /// "Continue in chat", while the active tab holds a conversation wai resumed there.
    fn chat_button(&self, fg: Hsla, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let ix = self.active_terminal;
        self.terminals.get(ix)?.claude.as_ref()?;
        let button = h_flex()
            .id("terminal-to-chat")
            .role(Role::Button)
            .aria_label("Continue in chat")
            .flex_none()
            .h(px(24.))
            .px_2()
            .gap_1()
            .rounded_full()
            .cursor_pointer()
            .text_size(fonts::ui(cx, 12.))
            .text_color(fg.alpha(0.8))
            .hover(|el| el.text_color(fg).bg(fg.alpha(0.1)))
            .child(Icon::new(Lucide::MessagesSquare).with_size(px(12.)))
            .child("Continue in chat")
            .on_click(
                cx.listener(move |this, _, window, cx| this.continue_in_chat(ix, window, cx)),
            );
        Some(button.test_support())
    }

    /// Opens a tab that runs `claude --resume` on `summary`'s conversation (Enter included); its
    /// strip offers "Continue in chat".
    pub(crate) fn resume_in_terminal(
        &mut self,
        summary: SessionSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(terminal) = self.open_terminal(window, cx) else {
            return;
        };
        let command = crate::workspace::resume_command(&summary.cwd, &summary.id);
        terminal.update(cx, |t, cx| t.type_text(&format!("{command}\r"), cx));
        if let Some(tab) = self.terminals.last_mut() {
            tab.claude = Some(summary);
        }
    }

    /// Closes tab `ix`, which ends its Claude Code (the shell's hangup reaches it), and opens
    /// its conversation in a chat once no `claude` process names it: two writers fork it.
    // ponytail: no question when Claude is mid-turn in the terminal (the pty can't tell idle
    // from working); read its title spinner if a lost turn ever bites.
    pub(crate) fn continue_in_chat(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(summary) = self.terminals.get(ix).and_then(|t| t.claude.clone()) else {
            return;
        };
        self.remove_terminal(ix, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let id = summary.id.clone();
            // Up to 3 s; a Claude that outlives it is left to the chat's own load.
            for _ in 0..30 {
                let id = id.clone();
                let alive = cx
                    .background_spawn(async move {
                        crate::elsewhere::named_by(&crate::elsewhere::processes(), &id)
                    })
                    .await;
                if !alive {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
            }
            this.update_in(cx, |w, window, cx| {
                w.resume_now(&summary, false, window, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Shows a fresh terminal and types `text` at its prompt without Enter: the user reads it and
    /// presses Enter (an extension's suggested Claude Code plugin).
    pub(crate) fn type_in_terminal(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(terminal) = self.open_terminal(window, cx) {
            terminal.update(cx, |t, cx| t.type_text(text, cx));
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use wai_settings::Settings;

    use super::MAX_TERMINALS;
    use crate::app::NewTerminal;
    use crate::terminal_view::TerminalView;
    use crate::workspace::Workspace;
    use crate::workspace::tests::{click, open, wait_until};

    fn numbers(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<u32> {
        workspace.read_with(cx, |w, _| w.terminals.iter().map(|t| t.number).collect())
    }

    fn shows(terminal: &Entity<TerminalView>, text: &str, cx: &mut VisualTestContext) -> bool {
        terminal.read_with(cx, |t, _| {
            t.snapshot.rows.iter().any(|row| {
                let line: String = row.iter().map(|run| run.text.as_str()).collect();
                line.contains(text)
            })
        })
    }

    #[gpui_kit::test]
    fn new_terminal_adds_a_tab_and_shows_the_panel(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        cx.simulate_keystrokes("secondary-t");
        workspace.read_with(cx, |w, _| {
            assert_eq!(w.terminals.len(), 2);
            assert_eq!(w.active_terminal, 1);
            assert!(w.terminal_visible);
        });
        assert_eq!(numbers(&workspace, cx), [1, 2]);
    }

    #[gpui_kit::test]
    fn type_in_terminal_opens_a_fresh_tab(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| {
                w.type_in_terminal("printf wai-%s typed", window, cx)
            })
        });
        let (first, second) = workspace.read_with(cx, |w, _| {
            assert_eq!(w.terminals.len(), 2);
            (w.terminals[0].view.clone(), w.terminals[1].view.clone())
        });
        wait_until(cx, "the typed text", |cx| {
            shows(&second, "printf wai-%s typed", cx)
        });
        assert!(!shows(&first, "printf wai-%s typed", cx));
    }

    #[gpui_kit::test]
    fn closing_the_last_terminal_hides_the_panel(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.close_terminal(0, window, cx)));
        workspace.read_with(cx, |w, _| {
            assert!(w.terminals.is_empty());
            assert!(!w.terminal_visible);
        });
        cx.simulate_keystrokes("ctrl-`");
        assert_eq!(numbers(&workspace, cx), [2]);
    }

    #[gpui_kit::test]
    fn closing_the_active_tab_selects_its_neighbour(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        cx.simulate_keystrokes("secondary-t");
        cx.simulate_keystrokes("secondary-t");
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.select_terminal(1, window, cx)));
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.close_terminal(1, window, cx)));
        assert_eq!(workspace.read_with(cx, |w, _| w.active_terminal), 1);
        assert_eq!(numbers(&workspace, cx), [1, 3]);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.close_terminal(1, window, cx)));
        assert_eq!(workspace.read_with(cx, |w, _| w.active_terminal), 0);
    }

    #[gpui_kit::test]
    fn terminal_shortcuts_cycle_and_close(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        cx.dispatch_action(NewTerminal);
        cx.dispatch_action(NewTerminal);
        let active = |cx: &mut VisualTestContext| workspace.read_with(cx, |w, _| w.active_terminal);
        assert_eq!(active(cx), 2);
        cx.simulate_keystrokes("secondary-}");
        assert_eq!(active(cx), 0);
        cx.simulate_keystrokes("secondary-{");
        assert_eq!(active(cx), 2);
        let panes = workspace.read_with(cx, |w, _| w.panes.len());
        cx.simulate_keystrokes("secondary-w");
        assert_eq!(numbers(&workspace, cx), [1, 2]);
        assert_eq!(workspace.read_with(cx, |w, _| w.panes.len()), panes);
    }

    #[gpui_kit::test]
    fn closing_an_inactive_tab_keeps_the_active_one(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        cx.dispatch_action(NewTerminal);
        cx.dispatch_action(NewTerminal);
        let current = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, _| w.terminals[w.active_terminal].number)
        };
        assert_eq!(current(cx), 3);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.close_terminal(0, window, cx)));
        assert_eq!(current(cx), 3);
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.select_terminal(0, window, cx)));
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.close_terminal(1, window, cx)));
        assert_eq!(current(cx), 2);
    }

    #[gpui_kit::test]
    fn ninth_terminal_is_refused(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        for _ in 1..MAX_TERMINALS {
            cx.dispatch_action(NewTerminal);
        }
        assert_eq!(
            workspace.read_with(cx, |w, _| w.terminals.len()),
            MAX_TERMINALS
        );
        cx.dispatch_action(NewTerminal);
        assert_eq!(
            workspace.read_with(cx, |w, _| w.terminals.len()),
            MAX_TERMINALS
        );
        assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
    }

    #[gpui_kit::test]
    fn terminal_tab_numbers_are_never_reused(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        cx.simulate_keystrokes("secondary-t");
        cx.update(|window, cx| workspace.update(cx, |w, cx| w.close_terminal(0, window, cx)));
        cx.simulate_keystrokes("secondary-t");
        assert_eq!(numbers(&workspace, cx), [2, 3]);
    }

    #[test]
    fn tab_label_cleans_the_title() {
        assert_eq!(super::tab_label(1, None), "Terminal 1");
        assert_eq!(super::tab_label(2, Some("  \u{7}build ")), "build");
        let long = "x".repeat(40);
        assert_eq!(
            super::tab_label(1, Some(&long)),
            format!("{}…", "x".repeat(23))
        );
        assert_eq!(super::tab_label(3, Some("   ")), "Terminal 3");
    }

    #[gpui_kit::test]
    fn strip_selects_adds_and_closes(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        click("new-terminal", cx);
        cx.update(|window, _| {
            window.find(("terminal-tab", 0usize));
            window.find(("terminal-tab", 1usize));
        });
        assert_eq!(workspace.read_with(cx, |w, _| w.active_terminal), 1);
        click(("terminal-tab", 0usize), cx);
        assert_eq!(workspace.read_with(cx, |w, _| w.active_terminal), 0);
        click(("terminal-tab-close", 0usize), cx);
        assert_eq!(numbers(&workspace, cx), [2]);
    }

    fn asked(cx: &mut VisualTestContext) -> Option<String> {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window
                .try_find("confirm-heading")
                .and_then(|t| t.label().map(str::to_owned))
        })
    }

    #[gpui_kit::test]
    fn closing_a_tab_with_a_running_job_asks(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        let terminal = workspace.read_with(cx, |w, _| w.terminal().cloned().expect("first toggle"));
        cx.simulate_input("sleep 30");
        cx.simulate_keystrokes("enter");
        wait_until(cx, "the job", |cx| terminal.read_with(cx, |t, _| t.busy()));
        click(("terminal-tab-close", 0usize), cx);
        assert_eq!(asked(cx).as_deref(), Some("A command is still running"));
        assert_eq!(numbers(&workspace, cx), [1]);
        click("cancel", cx);
        assert_eq!(numbers(&workspace, cx), [1]);
        click(("terminal-tab-close", 0usize), cx);
        click("confirm", cx);
        assert!(numbers(&workspace, cx).is_empty());
    }

    #[gpui_kit::test]
    fn exited_tab_closes_without_asking(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        let terminal = workspace.read_with(cx, |w, _| w.terminal().cloned().expect("first toggle"));
        cx.simulate_input("exit");
        cx.simulate_keystrokes("enter");
        wait_until(cx, "the exit", |cx| {
            terminal.read_with(cx, |t, _| !t.has_shell())
        });
        click(("terminal-tab-close", 0usize), cx);
        assert_eq!(asked(cx), None);
        assert!(numbers(&workspace, cx).is_empty());
    }

    #[gpui_kit::test]
    fn tab_label_follows_the_title(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx) = open(cx, Settings::default());
        cx.simulate_keystrokes("ctrl-`");
        let terminal = workspace.read_with(cx, |w, _| w.terminal().cloned().expect("first toggle"));
        cx.simulate_input(r"printf '\033]0;hello\007'");
        cx.simulate_keystrokes("enter");
        wait_until(cx, "the title", |cx| {
            terminal.read_with(cx, |t, _| t.title() == Some("hello"))
        });
        let label = cx.update(|window, cx| {
            window.render_frame(cx);
            window
                .find(("terminal-tab", 0usize))
                .label()
                .map(str::to_owned)
        });
        assert_eq!(label.as_deref(), Some("hello"));
    }
}
