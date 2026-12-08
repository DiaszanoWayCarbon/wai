//! The top bar: the focused session's title, a capsule with the project, branch and status, and
//! the global actions. On macOS it is the title bar of the main panel; the rail holds the traffic
//! lights.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, TitleBar, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wai_ext::Bar;

use crate::agents_view::status_label;
use crate::app::{OpenPalette, ToggleAgents, ToggleBrowser, ToggleSidebar, ToggleTerminal};
use crate::appearance::fonts;
use crate::aurora;
use crate::bars::{TOP_ITEMS, drawn, ext_item, hide_entries, hide_menu};
use crate::campo;
use crate::chat::TurnState;
use crate::chat::elapsed;
use crate::sidebar::{SidebarTab, draft_title, session_title};
use crate::workspace::{Pane, Workspace, folder_name};

/// The title of the focused pane: its session's (a browser's session's), a draft's, else the
/// project's.
fn pane_title(pane: Option<&Pane>, project: &std::path::Path, cx: &App) -> String {
    let owner = |pane: &Pane| match pane {
        Pane::Browser(browser) => browser.read(cx).session.upgrade(),
        _ => None,
    };
    match pane {
        Some(Pane::Session(session)) => session_title(session.read(cx)).to_string(),
        Some(p) if let Some(session) = owner(p) => session_title(session.read(cx)).to_string(),
        Some(Pane::Draft(draft)) => draft_title(draft, cx),
        Some(Pane::Editor(editor))
            if let Some(tab) = editor.read(cx).tabs.get(editor.read(cx).active) =>
        {
            tab.read(cx).name()
        }
        _ => folder_name(project),
    }
}

/// The toolbar's height: the main panel's 4 px inset above it and the cards' 4 px below make it
/// the mockup's 56 px `--toolbar-h`.
pub(crate) const TOOLBAR_H: f32 = 48.;

/// A glass capsule for toolbar buttons (the mockup's `.capsule`): 38 px, fully rounded.
fn capsule(cx: &App) -> Div {
    h_flex()
        .flex_none()
        .h(px(38.))
        .px(px(2.))
        .rounded_full()
        .bg(campo::glass(cx))
        .border_1()
        .border_color(aurora::borda(cx))
        .shadow_sm()
}

/// An icon button of a capsule (`.tb-btn`): 34 px, round, 16 px glyph; `pressed` is the accent.
fn tb_button(
    id: &'static str,
    icon: Lucide,
    label: impl Into<SharedString>,
    pressed: bool,
    cx: &App,
) -> impl StatefulInteractiveElement + IntoElement {
    let label: SharedString = label.into();
    let (ring, hover) = (cx.theme().ring, cx.theme().list_hover);
    let color = match pressed {
        true => aurora::ceu(cx),
        false => aurora::tinta_2(cx),
    };
    div()
        .id(id)
        .flex_none()
        .size(px(34.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .text_color(color)
        .hover(move |el| el.bg(hover))
        .role(Role::Button)
        .aria_label(label.clone())
        .tab_index(0)
        .focus_visible(move |el| el.border_color(ring))
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
        .child(Icon::new(icon).with_size(px(16.)))
        .test_support()
}

impl Workspace {
    pub(crate) fn render_top_bar(&self, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
        let needs_you = (self.visible_sessions())
            .filter(|session| *session.read(cx).status() == TurnState::NeedsYou)
            .count();
        let pane = self.panes.get(self.focused_pane);
        let title = match self.extensions_open {
            true => "Extensions".to_string(),
            // The Search view's screen is titled by it, over an editor or an empty pane.
            false
                if self.sidebar_tab == SidebarTab::Search
                    && matches!(pane, Some(Pane::Editor(_) | Pane::Empty(_)) | None) =>
            {
                "Search".to_string()
            }
            false => pane_title(pane, &self.project, cx),
        };
        let session = pane.and_then(Pane::session).map(|s| s.read(cx));
        let branch = session
            .and_then(|s| s.head.as_ref())
            .and_then(|head| head.branch.clone())
            .or_else(|| self.project_branch.clone());
        // The words, and the elapsed time muted after them (the mockup's `.msg` and `.figure`).
        let state = session.and_then(|s| {
            let said = status_label(s.status(), s.model.done)?;
            let timer = s.turn_started().filter(|_| s.busy());
            Some((said, timer.map(|at| elapsed(at.elapsed().as_secs()))))
        });
        // What the pane header used to float over the transcript: the context and the cost.
        let usage = session.and_then(|s| s.model.usage.as_ref()).map(|u| {
            (
                crate::chat::usage_label(u),
                u.cost_usd.map(crate::chat::cost_label),
            )
        });
        let working = matches!(session.map(|s| s.status()), Some(TurnState::Working));
        let accent = aurora::ceu(cx);
        let status = self
            .shown("wai.status")
            .then_some(state)
            .flatten()
            .map(|(said, figure)| {
                // Its own width: the project name gives way, the timer never slides under the usage.
                h_flex()
                    .flex_grow(1.)
                    .flex_shrink_0()
                    .h(px(34.))
                    .px(px(8.))
                    .gap(px(4.))
                    .when(working, |el| {
                        el.child(Spinner::new().xsmall().color(accent))
                    })
                    .child(div().min_w_0().truncate().child(said))
                    .children(figure.map(|f| {
                        div()
                            .flex_none()
                            .text_color(aurora::nevoa(cx))
                            .debug_selector(|| "topbar-timer".into())
                            .child(f)
                    }))
            });
        let items = self.bar_items(Bar::Top, cx);
        let drawn = (items.iter())
            .filter(|i| drawn(i, &self.hidden_items))
            .take(TOP_ITEMS);
        let ext_items: Vec<_> = drawn
            .enumerate()
            .map(|(ix, item)| ext_item(item, true, ("topbar-item", ix), cx))
            .collect();

        // The activity viewer (the mockup's `.activity`): project and branch, a rule, the status.
        let project = h_flex()
            .debug_selector(|| "topbar-project".into())
            .flex_shrink_1()
            .min_w_0()
            .max_w(px(260.))
            .h(px(34.))
            .px(px(8.))
            .gap(px(4.))
            .text_color(aurora::tinta(cx))
            .child(
                Icon::new(IconName::Folder)
                    .with_size(px(14.))
                    .text_color(aurora::nevoa(cx)),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(folder_name(&self.project)),
            )
            .children(branch.map(|b| {
                h_flex()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .with_size(px(11.))
                            .text_color(aurora::nevoa(cx)),
                    )
                    .child(div().max_w(px(160.)).truncate().child(b))
            }));
        let rule = status.is_some().then(|| {
            div()
                .flex_none()
                .w(px(1.))
                .h(px(18.))
                .bg(aurora::borda_forte(cx))
        });
        let status_capsule = capsule(cx)
            .w_full()
            .px(px(4.))
            .text_size(fonts::ui(cx, 13.))
            .text_color(aurora::tinta(cx))
            .debug_selector(|| "topbar-status".into())
            .min_w_0()
            .overflow_hidden()
            .child(project)
            .children(rule)
            .children(status)
            .children(usage.map(|(context, cost)| {
                h_flex()
                    .debug_selector(|| "topbar-usage".into())
                    .flex_none()
                    .gap(px(6.))
                    .pr(px(8.))
                    .text_color(aurora::nevoa(cx))
                    .child(div().id("session-usage").child(context).test_support())
                    .children(cost.map(|cost| {
                        div()
                            .id("session-cost")
                            .aria_label(cost.clone())
                            .child(cost)
                            .test_support()
                    }))
            }));
        // Clipped: in a very narrow window the title gives way, not the actions.
        let left = h_flex()
            .flex_1()
            .w_0()
            .min_w_0()
            .overflow_hidden()
            .gap_2()
            .when(self.sidebar_hidden, |el| el.child(self.sidebar_button(cx)))
            .child(
                div()
                    .id("topbar-title")
                    .aria_label(title.clone())
                    .test_support()
                    .min_w_0()
                    .truncate()
                    .text_size(fonts::ui(cx, 15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(aurora::tinta(cx))
                    .child(title),
            );

        let palette = tb_button(
            "topbar-palette",
            Lucide::Search,
            "Search and run commands…",
            false,
            cx,
        )
        .on_click(cx.listener(|this, _, window, cx| this.open_palette(&OpenPalette, window, cx)));
        let terminal = tb_button(
            "topbar-terminal",
            Lucide::Terminal,
            "Toggle terminal",
            self.terminal_visible,
            cx,
        )
        .on_click(
            cx.listener(|this, _, window, cx| this.toggle_terminal(&ToggleTerminal, window, cx)),
        );
        let browser = crate::browser::BUILT.then(|| {
            tb_button(
                "topbar-browser",
                Lucide::Globe,
                "Show/Hide Browser (⌘⇧B)",
                self.browser_shown(),
                cx,
            )
            .on_click(
                cx.listener(|this, _, window, cx| this.toggle_browser(&ToggleBrowser, window, cx)),
            )
        });
        // Only while Agents is on the right: shows or hides its panel; the tooltip says how many
        // need the user.
        let agents = self.agents_right.then(|| {
            let label = match needs_you {
                0 => "Toggle agents".to_string(),
                1 => "Toggle agents · 1 needs you".to_string(),
                n => format!("Toggle agents · {n} need you"),
            };
            tb_button(
                "topbar-agents",
                Lucide::PanelRight,
                label,
                !self.agents_collapsed,
                cx,
            )
            .on_click(
                cx.listener(|this, _, window, cx| this.toggle_agents(&ToggleAgents, window, cx)),
            )
        });
        // The extensions' items first, in a capsule of their own; then one capsule for the
        // terminal, the palette and the inspector.
        let own_items = [
            self.shown("wai.terminal")
                .then(|| terminal.into_any_element()),
            browser
                .filter(|_| self.shown("wai.browser-toggle"))
                .map(|browser| browser.into_any_element()),
            self.shown("wai.palette")
                .then(|| palette.into_any_element()),
            agents
                .filter(|_| self.shown("wai.agents-toggle"))
                .map(|agents| agents.into_any_element()),
        ];
        let own_items: Vec<_> = own_items.into_iter().flatten().collect();
        let right = h_flex()
            .debug_selector(|| "topbar-actions".into())
            // The title bar moves the window on a press anywhere in it, then a 1 px move, and
            // zooms on a double click; neither may start on a button.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex_1()
            .w_0()
            .min_w(px(160.))
            .justify_end()
            .gap(px(8.))
            .children((!ext_items.is_empty()).then(|| {
                capsule(cx)
                    .debug_selector(|| "topbar-items".into())
                    .children(ext_items)
            }))
            .children((!own_items.is_empty()).then(|| {
                capsule(cx)
                    .debug_selector(|| "topbar-capsule".into())
                    .children(own_items)
            }));
        let mut own = vec![
            ("wai.status", "Agent status"),
            ("wai.palette", "Command palette"),
            ("wai.terminal", "Terminal"),
        ];
        // Listed only while its button can show.
        if crate::browser::BUILT {
            own.push(("wai.browser-toggle", "Browser"));
        }
        if self.agents_right {
            own.push(("wai.agents-toggle", "Agents panel"));
        }
        let entries = hide_entries(&own, &items);
        let (hidden, workspace) = (self.hidden_items.clone(), cx.entity().downgrade());

        let bar = h_flex()
            .id("topbar")
            .debug_selector(|| "topbar".into())
            // Width 0, then grown: the title bar's row sizes to its content otherwise, and a long
            // project name would push the actions out of the window.
            .w_0()
            .flex_1()
            .h_full()
            .gap_3()
            .pl(px(10.))
            .pr_1()
            .items_center()
            .child(left)
            .child(
                div()
                    .w(px(460.))
                    .flex_shrink_1()
                    .min_w_0()
                    .child(status_capsule),
            )
            .child(right)
            .test_support()
            .context_menu(move |menu, _, _| hide_menu(menu, &entries, &hidden, workspace.clone()));
        if cfg!(target_os = "macos") {
            // The rail owns the traffic lights; this row starts at the main panel's edge.
            TitleBar::new()
                .bg(transparent_black())
                .pl_0()
                .h(px(TOOLBAR_H))
                .child(bar)
                .into_any_element()
        } else {
            h_flex()
                .h(px(TOOLBAR_H))
                .pl_3()
                .child(bar)
                .into_any_element()
        }
    }

    /// Brings the sidebar back; shown only while it is hidden.
    fn sidebar_button(&self, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
        Button::new("topbar-sidebar")
            .ghost()
            .small()
            .icon(IconName::PanelLeft)
            .tooltip("Toggle sidebar")
            .accessibility_label("Toggle sidebar")
            .on_click(
                cx.listener(|this, _, window, cx| this.toggle_sidebar(&ToggleSidebar, window, cx)),
            )
    }
}
