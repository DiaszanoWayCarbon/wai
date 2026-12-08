//! The sidebar: the activity bar's panels (the open sessions with their status, the agent's
//! history, the project's files, search, the agents, then each running extension's panels).

use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use chrono::{DateTime, Utc};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, TitleBar, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wai_agent::SessionSummary;
use wai_ext::PanelLocation;
pub use wai_settings::canonical;
use wai_settings::{SessionGroup, WorkArea};

use crate::agents::AgentStatus;
use crate::app::{FilterSessions, NewSession, ToggleAgents, ToggleSidebar};
use crate::appearance::fonts;
use crate::aurora;
use crate::bars::{HideEntry, hide_menu};
use crate::chat::{ChatItem, ChatModel, ChatSession, DraftView, TurnState};
use crate::ext_host::PanelIcon;
use crate::settings_view::Section;
use crate::workspace::{Dragged, DraggedSession, MAX_PANES, Pane, Preview, Renamed, Workspace};

pub(crate) const ROW_HEIGHT: f32 = 28.;

/// The filter's shortcut, as its hint shows it.
const FILTER_KEY: &str = if cfg!(target_os = "macos") {
    "⌘K"
} else {
    "Ctrl+K"
};

/// The groups' swatches, in the order new groups take them.
pub(crate) const GROUP_COLORS: [fn(&App) -> Hsla; 6] = [
    aurora::tile_indigo,
    aurora::boreal,
    aurora::ceu,
    aurora::tile_pink,
    aurora::ambar,
    aurora::ok,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarTab {
    #[default]
    Sessions,
    History,
    Files,
    Search,
    Agents,
    /// An extension's panel, by its view. When the panel goes, the sessions show again.
    Panel(EntityId),
}

/// Each tab with its key (see `bars`), element id and label.
pub(crate) const TABS: [(SidebarTab, &str, &str, &str, Lucide); 5] = [
    (
        SidebarTab::Sessions,
        "wai.sessions",
        "tab-sessions",
        "Sessions",
        Lucide::MessagesSquare,
    ),
    (
        SidebarTab::History,
        "wai.history",
        "seg-history",
        "History",
        Lucide::RotateCcwClock,
    ),
    (
        SidebarTab::Files,
        "wai.files",
        "tab-files",
        "Files",
        Lucide::FolderTree,
    ),
    (
        SidebarTab::Search,
        "wai.search",
        "tab-search",
        "Search",
        Lucide::Search,
    ),
    (
        SidebarTab::Agents,
        "wai.agents",
        "tab-agents",
        "Agents",
        Lucide::Bot,
    ),
];

/// An extension panel's mark on the rail: the first letters of its first two words, else of its
/// one word.
pub(crate) fn initials(title: &str) -> String {
    let mut words = title.split_whitespace();
    let letters: String = match (words.next(), words.next()) {
        (Some(a), Some(b)) => a.chars().take(1).chain(b.chars().take(1)).collect(),
        (Some(a), None) => a.chars().take(2).collect(),
        _ => return "?".into(),
    };
    letters.to_uppercase()
}

/// What a session row says on its second line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Detail {
    Doing(String),
    Permission(String),
    Question(String),
    Done,
    Idle,
    Exited,
    Draft,
}

pub(crate) fn detail(m: &ChatModel) -> Detail {
    match &m.state {
        TurnState::Working => Detail::Doing(m.activity().unwrap_or_else(|| "Thinking…".into())),
        TurnState::NeedsYou => match m.waiting.first() {
            Some(ChatItem::Permission { request, .. }) => Detail::Permission(request.title.clone()),
            Some(ChatItem::Question { request, .. }) => Detail::Question(request.message.clone()),
            _ => Detail::Doing(m.activity().unwrap_or_default()),
        },
        TurnState::Idle if m.done => Detail::Done,
        TurnState::Idle => Detail::Idle,
        TurnState::Error(_) => Detail::Exited,
    }
}

pub(crate) fn live_subagents(m: &ChatModel) -> usize {
    use wai_agent::SubagentState::{NeedsYou, Running};
    m.subagents
        .iter()
        .filter(|a| matches!(a.state, Running | NeedsYou))
        .count()
}

/// A history row's date, from the agent's RFC 3339 `updated_at`: its age as `short_age` gives
/// it, but a day old reads `yesterday`.
pub(crate) fn relative_date(updated_at: &str, now: DateTime<Utc>) -> Option<String> {
    let at = DateTime::parse_from_rfc3339(updated_at).ok()?;
    let age = (now - at.to_utc()).to_std().unwrap_or_default();
    Some(match age.as_secs() / 86_400 {
        1 => "yesterday".into(),
        _ => short_age(age),
    })
}

/// Whole units, rounded down: `45s`, `3m`, `2h`, `5d`.
pub(crate) fn short_age(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        3600..86_400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
}

/// One cell of the History list.
enum HistoryEntry {
    Day {
        key: &'static str,
        label: &'static str,
        count: usize,
    },
    Row(usize),
}

/// A running turn's time as the mockup shows it: `0:42`, `12:08`; an hour or more as `short_age`.
fn clock_age(d: Duration) -> String {
    match d.as_secs() {
        s @ 0..3600 => format!("{}:{:02}", s / 60, s % 60),
        _ => short_age(d),
    }
}

impl Workspace {
    /// The history the sidebar lists: the project's sessions, or all of them.
    pub fn history_rows(&self) -> Vec<&SessionSummary> {
        self.history
            .iter()
            .filter(|(cwd, _)| self.all_projects || cwd.starts_with(&self.project))
            .map(|(_, summary)| summary)
            .collect()
    }

    /// Lists the default agent's sessions again: on `Ready`, after each turn and each new
    /// session, never on a timer. A newer refresh drops the one in flight.
    pub(crate) fn refresh_history(&mut self, cx: &mut Context<Self>) {
        let Some(agent) = self.default_agent() else {
            return;
        };
        let ready = matches!(
            self.registry.read(cx).status(&agent),
            Some(AgentStatus::Ready(caps)) if caps.list_sessions
        );
        if !ready {
            return;
        }
        let Some(handle) = self.registry.update(cx, |r, cx| r.handle(&agent, cx)) else {
            return;
        };
        let claude = (agent == "claude").then(|| {
            let open: std::collections::HashSet<String> = (self.sessions.iter())
                .map(|s| s.read(cx))
                .filter(|s| s.agent == "claude")
                .map(|s| s.id.clone())
                .collect();
            (self.claude_home.clone(), self.quiet(), open)
        });
        self.history_task = Some(cx.spawn(async move |this, cx| {
            let sessions = match handle.list_sessions().await {
                Ok(sessions) => sessions,
                Err(e) => return eprintln!("wai: could not list {agent} sessions: {e}"),
            };
            // ponytail: stats ids × project dirs and runs ps once per refresh; read each projects dir once if it shows.
            let (rows, elsewhere) = cx
                .background_spawn(async move {
                    let ids: Vec<String> = match &claude {
                        Some((_, _, open)) => (sessions.iter())
                            .filter(|s| !open.contains(&s.id))
                            .map(|s| s.id.clone())
                            .collect(),
                        None => Vec::new(),
                    };
                    let found = match &claude {
                        Some((home, quiet, _)) => {
                            crate::elsewhere::open_elsewhere(home, &ids, quiet)
                        }
                        None => Default::default(),
                    };
                    let rows = sessions.into_iter().map(|s| (canonical(&s.cwd), s));
                    (rows.collect(), found)
                })
                .await;
            this.update(cx, |this, cx| {
                this.history = rows;
                this.elsewhere = elsewhere;
                this.sync_drafts(cx);
                // R14: the saved state keeps no titles, so an untitled open session takes its
                // history title; a title the agent sends later still replaces it.
                for session in &this.sessions {
                    session.update(cx, |s, cx| {
                        if s.agent != agent || s.model.title.is_some() {
                            return;
                        }
                        let row = this.history.iter().find(|(_, row)| row.id == s.id);
                        if let Some((_, row)) = row {
                            s.model.title = row.title.clone();
                            cx.notify();
                        }
                    });
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// ⌘B, or a click on the selected rail icon: hides the sidebar, or shows it again. The main
    /// area and the sidebar never both go: hiding the sidebar brings a closed main area back.
    pub(crate) fn toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar_hidden = !self.sidebar_hidden;
        if self.sidebar_hidden {
            self.main_closed = false;
            // The caret may have been in the sidebar.
            self.focus_pane(self.focused_pane, window, cx);
        }
        self.save_state(cx);
        cx.notify();
    }

    /// Selects `tab` and shows the sidebar.
    pub(crate) fn show_tab(&mut self, tab: SidebarTab, cx: &mut Context<Self>) {
        self.extensions_open = false;
        if tab != self.sidebar_tab {
            self.filter_open = false;
        }
        self.sidebar_tab = tab;
        if self.sidebar_hidden {
            self.sidebar_hidden = false;
            self.save_state(cx);
        }
        cx.notify();
    }

    /// The selected panel; the activity bar (`render_rail`) switches them.
    pub(crate) fn render_sidebar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let panels = self.ext_host.read(cx).panels();
        let shown = panels
            .iter()
            .find(|p| self.sidebar_tab == SidebarTab::Panel(p.view.entity_id()));
        let content = match self.sidebar_tab {
            SidebarTab::Panel(_) => div()
                .size_full()
                .children(shown.map(|p| p.view.clone()))
                .into_any_element(),
            SidebarTab::Sessions => self.render_sessions(cx).into_any_element(),
            SidebarTab::History => self.render_history(cx).into_any_element(),
            SidebarTab::Files => self.files.clone().into_any_element(),
            SidebarTab::Search => self.search.clone().into_any_element(),
            SidebarTab::Agents => self.render_agents(cx).into_any_element(),
        };
        let foot = self.ext_host.read(cx).panel_at(PanelLocation::SidebarFoot);
        // The views that list or find things share the foot and the Hide Sidebar button.
        let shared = matches!(
            self.sidebar_tab,
            SidebarTab::Sessions | SidebarTab::History | SidebarTab::Files | SidebarTab::Search
        );
        v_flex()
            .size_full()
            .relative()
            .when(!shared, |el| el.pb_2())
            .text_color(cx.theme().sidebar_foreground)
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .debug_selector(|| "sidebar-body".into())
                    .child(content),
            )
            .children(shared.then(|| self.render_foot(cx)))
            .children(shared.then(|| {
                // On the title row's right end (`side_title` leaves it room).
                h_flex()
                    .absolute()
                    .top_0()
                    .right(px(8.))
                    .h(px(TOP_ROW))
                    .items_center()
                    .child(
                        Button::new("sidebar-hide")
                            .ghost()
                            .w(px(30.))
                            .h(px(30.))
                            .icon(Icon::new(Lucide::PanelLeft).size(px(16.)))
                            .tooltip("Hide Sidebar")
                            .accessibility_label("Hide Sidebar")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_sidebar(&ToggleSidebar, window, cx)
                            })),
                    )
            }))
            .children(foot.map(|p| {
                div()
                    .id("sidebar-foot")
                    .debug_selector(|| "sidebar-foot".into())
                    .flex_none()
                    .max_h(relative(0.5))
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(p.view.clone())
            }))
    }

    /// The activity bar: one icon per panel, the sessions' badge counting those that need the
    /// user, then Extensions and Settings at the foot.
    pub(crate) fn render_rail(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let panels = self.ext_host.read(cx).rail_panels();
        let needs_you = (self.visible_sessions())
            .filter(|s| matches!(s.read(cx).status(), TurnState::NeedsYou))
            .count();
        let ring = theme.ring;
        let boreal = aurora::boreal(cx);
        let (idle, selected, accent) = (aurora::tinta_2(cx), aurora::tinta(cx), aurora::ceu(cx));
        let (fill, hover) = (theme.list_active, theme.list_hover);
        let item = |id: ElementId, label: SharedString, on: bool, mark: AnyElement| {
            // The selection's fill fades in under the glyph; with "Reduce motion" it just is.
            let selection = on.then(|| {
                // Over the focus ring's transparent border too: the fill is the item's whole box.
                let fill = (div().absolute())
                    .top(px(-1.))
                    .right(px(-1.))
                    .bottom(px(-1.))
                    .left(px(-1.))
                    .rounded(px(8.))
                    .bg(fill);
                match crate::motion::reduced() {
                    true => fill.into_any_element(),
                    false => fill
                        .with_animation(
                            (id.clone(), "selected"),
                            Animation::new(crate::motion::FADE).with_easing(ease_out_quint()),
                            |el, t| el.opacity(0.05 + 0.95 * t),
                        )
                        .into_any_element(),
                }
            });
            div()
                .id(id)
                .relative()
                .flex_none()
                .w_full()
                .h(px(50.))
                .rounded(px(8.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .cursor_pointer()
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .text_size(fonts::ui(cx, 11.))
                .aria_label(label.clone())
                .focus_visible(move |el| el.border_color(ring))
                // Focusable, and Enter or Space clicks it.
                .tab_index(0)
                .tooltip({
                    let label = label.clone();
                    move |window, cx| Tooltip::new(label.clone()).build(window, cx)
                })
                .map(|el| match on {
                    true => el.text_color(selected).font_weight(FontWeight::SEMIBOLD),
                    false => el.text_color(idle).hover(move |el| el.bg(hover)),
                })
                .children(selection)
                .child(div().text_color(if on { accent } else { idle }).child(mark))
                .child(
                    div()
                        .whitespace_nowrap()
                        .text_size(fonts::ui(cx, 11.))
                        .child(label),
                )
        };
        let icon = |name: Lucide| Icon::new(name).size(px(20.));
        let tab_item = |tab: SidebarTab, id: ElementId, label: SharedString, body: AnyElement| {
            // History is the Sessions panel's other side.
            let on = !self.sidebar_hidden
                && !self.extensions_open
                && (self.sidebar_tab == tab
                    || (tab == SidebarTab::Sessions && self.sidebar_tab == SidebarTab::History));
            item(id, label, on, body)
                .role(Role::Tab)
                .aria_selected(on)
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    // As in VS Code: the selected tab's icon hides the sidebar, or shows it.
                    // A double click's second click shows it again.
                    let selected = this.sidebar_tab == tab && !this.extensions_open;
                    // A wide panel's icon goes back to the sessions it hides.
                    if selected && event.click_count() == 1 && this.wide_shown(cx) {
                        this.show_tab(SidebarTab::Sessions, cx);
                    } else if selected && (event.click_count() == 1 || this.sidebar_hidden) {
                        this.toggle_sidebar(&ToggleSidebar, window, cx);
                    } else {
                        this.show_tab(tab, cx);
                    }
                    if tab == SidebarTab::Search && !this.sidebar_hidden {
                        let focus = this.search.read(cx).query_focus(cx);
                        window.focus(&focus, cx);
                    }
                    // A double click on Sessions starts a new session.
                    if tab == SidebarTab::Sessions && event.click_count() > 1 {
                        this.new_session(&NewSession, window, cx);
                    }
                }))
                // Registers the id so tests can find and click it (a Button does it itself).
                .test_support()
        };
        let built_in = TABS
            .into_iter()
            // History is the Sessions panel's Open | History switch, not a rail item.
            .filter(|(tab, ..)| *tab != SidebarTab::History)
            .map(|(tab, key, id, label, name)| {
                // On the right, Agents is the inspector: its item shows or collapses it.
                if tab == SidebarTab::Agents && self.agents_right {
                    // Not selected: the sidebar's own view stays the selection.
                    let el = item(
                        id.into(),
                        label.into(),
                        false,
                        icon(name).into_any_element(),
                    )
                    .role(Role::Button)
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.toggle_agents(&ToggleAgents, window, cx)
                    }))
                    .test_support();
                    return (key.to_string(), el.into_any_element());
                }
                let mut el = tab_item(tab, id.into(), label.into(), icon(name).into_any_element());
                if tab == SidebarTab::Sessions && needs_you > 0 {
                    let count = needs_you.to_string();
                    el = el.child(
                        div()
                            .id("sessions-badge")
                            .aria_label(count.clone())
                            .absolute()
                            .top(px(2.))
                            .right(px(9.))
                            .min_w(px(15.))
                            .h(px(15.))
                            .px(px(4.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(aurora::brasa(cx))
                            .text_color(aurora::on_boreal(cx))
                            .text_size(fonts::ui(cx, 10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(count)
                            .test_support(),
                    );
                }
                (key.to_string(), el.into_any_element())
            });
        // A sidebar panel is a tab; a main panel's button opens its pane, or focuses it, and is
        // shown selected while the pane is on screen. Its icon, else the title's initials.
        let extension = panels.iter().enumerate().map(|(ix, p)| {
            let title = p.title.clone();
            let on = match p.main() {
                true => (self.panes.iter())
                    .any(|pane| matches!(pane, Pane::Extension(v) if *v == p.view)),
                false => {
                    !self.sidebar_hidden
                        && self.sidebar_tab == SidebarTab::Panel(p.view.entity_id())
                }
            };
            let mark = match &p.icon {
                Some(PanelIcon::Lucide(name)) => icon(*name).into_any_element(),
                Some(PanelIcon::Svg(path)) => svg()
                    .external_path(path.clone())
                    .size(px(20.))
                    .text_color(if on { accent } else { idle })
                    .into_any_element(),
                None => div()
                    .id(("panel-initials", ix))
                    .test_support()
                    .size(px(20.))
                    .rounded(px(6.))
                    .border(px(1.5))
                    .border_color(if on { accent } else { idle })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(fonts::ui(cx, 11.))
                    .child(initials(&title))
                    .into_any_element(),
            };
            if !p.main() {
                let tab = SidebarTab::Panel(p.view.entity_id());
                let el = tab_item(tab, ("tab-panel", ix).into(), title.into(), mark);
                return (p.key(), el.into_any_element());
            }
            let view = p.view.clone();
            let el = item(("tab-panel", ix).into(), title.into(), on, mark)
                .role(Role::Button)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.open_panel(view.clone(), true, window, cx)
                }))
                .test_support();
            (p.key(), el.into_any_element())
        });
        let mut icons: HashMap<String, AnyElement> = built_in.chain(extension).collect();
        let entries: Vec<HideEntry> = (TABS.iter().skip(1))
            .filter(|(tab, ..)| *tab != SidebarTab::History)
            .map(|(_, key, _, label, _)| HideEntry {
                key: key.to_string(),
                label: (*label).into(),
                group: None,
            })
            .chain(panels.iter().map(|p| HideEntry {
                key: p.key(),
                label: p.title.clone().into(),
                group: Some(p.ext_name.clone()),
            }))
            .collect();
        let order = self.rail_keys(cx);
        let icons: Vec<(bool, AnyElement)> = (order.clone().into_iter())
            .filter(|key| key == "wai.sessions" || self.shown(key))
            .filter_map(|key| {
                let label = (entries.iter().find(|e| e.key == key))
                    .map_or_else(|| "Sessions".into(), |e| e.label.clone());
                let (drag, target) = (
                    RailDrag {
                        key: key.clone(),
                        label,
                    },
                    key.clone(),
                );
                let (over, order) = (key.clone(), order.clone());
                let el = icons.remove(&key)?;
                let extension = !key.starts_with("wai.");
                // The icon's border is the drop line, in the colour a drop zone's is: the bottom
                // one when dragged down, as the icon takes the target's place.
                Some((
                    extension,
                    div()
                        .id(SharedString::from(format!("rail-{key}")))
                        .flex_none()
                        .border_t_2()
                        .border_b_2()
                        // The borders take no room: the icons sit where they did.
                        .my(px(-2.))
                        .border_color(gpui_kit::transparent_black())
                        .on_drag(drag, |drag, offset, _, cx| {
                            cx.new(|_| Preview(drag.label.clone(), offset))
                        })
                        .drag_over(move |style, drag: &RailDrag, _, _| {
                            let at = |k: &str| order.iter().position(|o| o == k);
                            let line = boreal.alpha(0.45);
                            match (at(&drag.key), at(&over)) {
                                (Some(from), Some(to)) if from < to => {
                                    style.border_color(line).border_t_0().pt(px(2.))
                                }
                                (Some(from), Some(to)) if from > to => {
                                    style.border_color(line).border_b_0().pb(px(2.))
                                }
                                _ => style,
                            }
                        })
                        .on_drop(cx.listener(move |this, drag: &RailDrag, _, cx| {
                            this.move_rail(&drag.key, &target, cx)
                        }))
                        .child(el)
                        .into_any_element(),
                ))
            })
            .collect();
        // A hairline between the built-in items and the pinned extensions.
        let rule = aurora::borda_forte(cx);
        let mut icons_with_rule: Vec<AnyElement> = Vec::new();
        let (mut built_in_seen, mut ruled) = (false, false);
        for (extension, el) in icons {
            if extension && built_in_seen && !ruled {
                ruled = true;
                icons_with_rule.push(
                    div()
                        .id("rail-sep")
                        .flex_none()
                        .h(px(1.))
                        .mx(px(12.))
                        .my(px(4.))
                        .bg(rule)
                        .into_any_element(),
                );
            }
            built_in_seen |= !extension;
            icons_with_rule.push(el);
        }
        let icons = icons_with_rule;
        let (hidden, workspace) = (self.hidden_items.clone(), cx.entity().downgrade());
        let extensions_open = self.extensions_open;
        let foot = |id: &'static str, label: &'static str, name: Lucide, open: Option<Section>| {
            item(
                id.into(),
                label.into(),
                open.is_none() && extensions_open,
                icon(name).into_any_element(),
            )
            .role(Role::Button)
            .on_click(
                cx.listener(move |this, _: &ClickEvent, window, cx| match open {
                    Some(section) => this.open_settings(section, None, window, cx),
                    None => {
                        this.show_extensions(window, cx);
                    }
                }),
            )
            .test_support()
        };
        // More: the same pin/hide menu as the rail's context menu, from a click; it looks like
        // the other items.
        let more = {
            let (entries, hidden, workspace) = (entries.clone(), hidden.clone(), workspace.clone());
            Button::new("rail-more")
                .ghost()
                .w_full()
                .h(px(50.))
                .p_0()
                .rounded(px(8.))
                .accessibility_label("More")
                .tooltip("More")
                .child(
                    v_flex()
                        .items_center()
                        .gap(px(2.))
                        .text_color(aurora::tinta_2(cx))
                        .text_size(fonts::ui(cx, 11.))
                        .child(icon(Lucide::Ellipsis))
                        .child(div().whitespace_nowrap().child("More")),
                )
                .dropdown_menu(move |menu, _, _| {
                    hide_menu(menu, &entries, &hidden, workspace.clone())
                })
        };
        // Whether the sidebar's content sits beside it: then a hairline divides the two.
        let divided = !self.sidebar_hidden || !self.main_shown(cx);
        v_flex()
            .id("rail")
            .debug_selector(|| "rail".into())
            .flex_none()
            .w(px(RAIL_WIDTH))
            .h_full()
            .px(px(8.))
            .pb(px(8.))
            .gap(px(2.))
            .when(divided, |el| {
                el.border_r_1().border_color(aurora::borda(cx))
            })
            // The gap below it is the top row's own.
            .child(div().mb(px(-2.)).child(rail_top(window)))
            .children(icons)
            .child(more)
            .child(div().flex_1())
            .child(foot(
                "sidebar-extensions",
                "Extensions",
                Lucide::Blocks,
                None,
            ))
            .child(foot(
                "topbar-settings",
                "Settings",
                Lucide::Settings,
                Some(Section::Ai),
            ))
            .test_support()
            .context_menu(move |menu, _, _| hide_menu(menu, &entries, &hidden, workspace.clone()))
    }

    /// The key of `tab`'s rail icon (`Sessions` included).
    pub(crate) fn tab_key(&self, tab: SidebarTab, cx: &App) -> Option<String> {
        match tab {
            SidebarTab::Panel(id) => (self.ext_host.read(cx).panels().iter())
                .find(|p| p.view.entity_id() == id)
                .map(|p| p.key()),
            _ => (TABS.iter())
                .find(|(t, ..)| *t == tab)
                .map(|(_, key, ..)| key.to_string()),
        }
    }

    /// The Sessions panel (the mockup's `.side-head` and `.side-scroll`): its title row and the
    /// Open | History switch, the filter while ⌘K opened it or it holds text, then the sections
    /// Needs You, Working, Done and Drafts (sessions outside any work area or group), then Work
    /// Areas and Groups with the rows they hold. A row keeps its index in `sessions`, whichever
    /// section draws it. With text in the filter only matching titles show, and a folded section
    /// or group holding one shows expanded without changing its own folded state.
    fn render_sessions(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let filter = self.filter(cx);
        let filtering = !filter.is_empty();
        let shown = |session: &Entity<ChatSession>| shows(&filter, session_title(session.read(cx)));
        let members = |group: Option<usize>| {
            (self.sessions.iter().enumerate()).filter(move |(_, session)| {
                let id = &session.read(cx).id;
                !self.is_hidden(session)
                    && self.group_of(id) == group
                    && (group.is_some() || self.area_of(id).is_none())
            })
        };
        let drafts: Vec<_> = (self.drafts.iter().enumerate())
            .filter(|(_, draft)| shows(&filter, &draft_title(draft, cx)))
            .map(|(ix, draft)| self.draft_row(ix, draft, cx).into_any_element())
            .collect();
        // Sessions outside any group, by state: Needs you, Working, Done (each keeps its own
        // order), then Drafts.
        let mut by_state: [Vec<AnyElement>; 3] = Default::default();
        for (ix, session) in members(None).filter(|(_, session)| shown(session)) {
            let slot = match session.read(cx).status() {
                TurnState::NeedsYou => 0,
                TurnState::Working => 1,
                _ => 2,
            };
            by_state[slot].push(self.open_row(ix, session, false, cx).into_any_element());
        }
        let mut matched = !drafts.is_empty() || by_state.iter().any(|rows| !rows.is_empty());
        let mut ungrouped: Vec<AnyElement> = Vec::new();
        let sections = by_state
            .into_iter()
            .zip([
                ("needs", "sec-needs", "Needs You"),
                ("working", "sec-working", "Working"),
                ("done", "sec-done", "Done"),
            ])
            .chain([(drafts, ("drafts", "sec-drafts", "Drafts"))]);
        for (rows, (key, id, label)) in sections {
            if !rows.is_empty() {
                let first = ungrouped.is_empty();
                ungrouped.push(self.section(key, id, label, Some(rows.len()), rows, first, cx));
            }
        }
        let mut areas = Vec::new();
        for (ax, area) in self.work_areas.iter().enumerate() {
            let ids = self.area_now(ax, cx).panes;
            let all: Vec<_> = (ids.iter())
                .filter_map(|id| {
                    self.sessions
                        .iter()
                        .enumerate()
                        .find(|(_, s)| s.read(cx).id == *id)
                })
                .collect();
            let hits: Vec<_> = all.iter().filter(|(_, session)| shown(session)).collect();
            if filtering && hits.is_empty() {
                continue;
            }
            matched = true;
            let on = self.shown_area == Some(ax);
            let needs = (all.iter())
                .filter(|(_, s)| matches!(s.read(cx).status(), TurnState::NeedsYou))
                .count();
            let collapsed = area.collapsed && !filtering;
            let header = self.work_area_row(ax, area, all.len(), on, needs, collapsed, cx);
            areas.push(header.into_any_element());
            if !collapsed {
                let rows = hits.iter().map(|(ix, s)| self.open_row(*ix, s, true, cx));
                areas.extend(rows.map(IntoElement::into_any_element));
            }
        }
        for (gx, group) in self.groups.iter().enumerate() {
            let all: Vec<_> = members(Some(gx)).collect();
            let hits: Vec<_> = all.iter().filter(|(_, session)| shown(session)).collect();
            if filtering && hits.is_empty() {
                continue;
            }
            matched = true;
            let needs = (all.iter())
                .filter(|(_, s)| matches!(s.read(cx).status(), TurnState::NeedsYou))
                .count();
            let collapsed = group.collapsed && !filtering;
            let header = self.group_header(gx, group, all.len(), needs, collapsed, cx);
            areas.push(header.into_any_element());
            if !collapsed {
                let rows = hits.iter().map(|(ix, s)| self.open_row(*ix, s, true, cx));
                areas.extend(rows.map(IntoElement::into_any_element));
            }
        }
        let no_match = filtering && !matched;
        let areas = (!areas.is_empty()).then(|| {
            self.section(
                "areas",
                "sec-areas",
                "Work Areas and Groups",
                None,
                areas,
                ungrouped.is_empty(),
                cx,
            )
        });
        v_flex()
            .size_full()
            .child(side_title("Sessions", cx))
            .child(self.segmented(false, cx))
            .children((self.filter_open || filtering).then(|| self.filter_field(cx)))
            .children(no_match.then(|| no_match_hint(cx)))
            .child(
                // Sized to its rows; then it scrolls.
                v_flex()
                    .id("open-list")
                    .min_h_0()
                    .overflow_y_scroll()
                    // The 1 px border below is the drop line's room.
                    .px(px(7.))
                    .pb(px(8.))
                    .child(
                        // A row dropped here leaves its group.
                        v_flex()
                            .id("open-ungrouped")
                            .border_1()
                            .border_color(gpui_kit::transparent_black())
                            .drag_over(light)
                            .on_drop(cx.listener(|this, dragged: &DraggedSession, _, cx| {
                                this.group_session(dragged, None, cx)
                            }))
                            .children(ungrouped)
                            .test_support(),
                    )
                    .children(areas),
            )
            .child(
                div()
                    .id("sessions-blank")
                    .flex_1()
                    .min_h_0()
                    .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                        if event.click_count() == 2 {
                            this.new_session(&NewSession, window, cx);
                        }
                    }))
                    .test_support(),
            )
    }

    /// A foldable section of the Sessions panel (the mockup's `.sec`): its header, then `rows`
    /// unless folded. `key` is what `state.json` keeps; a filter with text unfolds it.
    #[allow(clippy::too_many_arguments)]
    fn section(
        &self,
        key: &'static str,
        id: &'static str,
        label: &'static str,
        count: Option<usize>,
        rows: Vec<AnyElement>,
        first: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let folded = self.folded.contains(key) && !self.filtering(cx);
        v_flex()
            .when(!first, |el| el.mt(px(12.)))
            .child(
                section_header(id, label, count, folded, cx)
                    .on_click(cx.listener(move |this, _, _, cx| this.fold(key, cx)))
                    .test_support(),
            )
            .when(!folded, |el| el.children(rows))
            .into_any_element()
    }

    /// Folds section `key`, or unfolds it; not while the filter has text.
    fn fold(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.filtering(cx) {
            return;
        }
        if !self.folded.remove(key) {
            self.folded.insert(key.to_string());
        }
        self.save_state(cx);
        cx.notify();
    }

    /// The panel foot every sidebar view shares (the mockup's `.side-foot`): New Session, its
    /// templates, and the menu of what the Sessions panel's title used to hold.
    fn render_foot(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let workspace = cx.entity().downgrade();
        let more = Button::new("sidebar-more")
            .ghost()
            .small()
            .icon(Lucide::Ellipsis)
            .tooltip("New Group, Collapse All")
            .accessibility_label("More: New Group, Collapse All")
            .dropdown_menu(move |menu, _, _| {
                let (group, area, collapse) =
                    (workspace.clone(), workspace.clone(), workspace.clone());
                menu.item(
                    PopupMenuItem::new("New Group").on_click(move |_, window, cx| {
                        group
                            .update(cx, |w, cx| {
                                w.show_tab(SidebarTab::Sessions, cx);
                                w.new_group(None, window, cx)
                            })
                            .ok();
                    }),
                )
                .item(
                    PopupMenuItem::new("New Work Area").on_click(move |_, window, cx| {
                        area.update(cx, |w, cx| {
                            w.show_tab(SidebarTab::Sessions, cx);
                            w.new_work_area(window, cx)
                        })
                        .ok();
                    }),
                )
                .item(
                    PopupMenuItem::new("Collapse All").on_click(move |_, _, cx| {
                        collapse
                            .update(cx, |w, cx| {
                                for group in &mut w.groups {
                                    group.collapsed = true;
                                }
                                for area in &mut w.work_areas {
                                    area.collapsed = true;
                                }
                                w.save_state(cx);
                                cx.notify();
                            })
                            .ok();
                    }),
                )
            });
        h_flex()
            .flex_none()
            .items_center()
            .p(px(8.))
            .gap(px(2.))
            .border_t_1()
            .border_color(aurora::borda(cx))
            .child(
                Button::new("sessions-new")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Plus).text_color(aurora::ceu(cx)))
                    .label("New Session")
                    .text_size(fonts::ui(cx, 13.))
                    .text_color(aurora::tinta(cx))
                    .tooltip("New Session")
                    .on_click(
                        cx.listener(|this, _, window, cx| {
                            this.new_session(&NewSession, window, cx)
                        }),
                    ),
            )
            .children(self.templates_menu(cx))
            .child(div().flex_1())
            .child(more)
    }

    /// "New from template", while there are templates (an extension's too): the sessions foot's
    /// menu button.
    fn templates_menu(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let templates = self.all_templates(cx);
        if templates.is_empty() {
            return None;
        }
        // One line each.
        let names: Vec<_> = (templates.iter())
            .map(|t| wai_ext::panel::clamp(&t.name, crate::palette::TITLE_CHARS))
            .collect();
        let workspace = cx.entity().downgrade();
        let menu = Button::new("sidebar-templates")
            .ghost()
            .small()
            .icon(Lucide::LayoutTemplate)
            .tooltip("New from template")
            .accessibility_label("New from template")
            .dropdown_menu(move |menu, _, _| {
                names.iter().enumerate().fold(menu, |menu, (ix, name)| {
                    let workspace = workspace.clone();
                    menu.item(
                        PopupMenuItem::new(name.clone()).on_click(move |_, window, cx| {
                            workspace
                                .update(cx, |w, cx| w.start_template(ix, window, cx))
                                .ok();
                        }),
                    )
                })
            });
        Some(
            div()
                .debug_selector(|| "sidebar-templates".into())
                .child(menu),
        )
    }

    /// The Open | History switch under a panel's title: a capsule track, the shown side raised.
    fn segmented(&self, history: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        // The selected side is the raised sheet (`paper-3`) on the capsule track.
        let (track, raised) = (aurora::vidro(cx), aurora::noite_2(cx));
        let (on, off, ring) = (aurora::tinta(cx), aurora::nevoa(cx), cx.theme().ring);
        let side = |id: &'static str, label: &'static str, tab: SidebarTab, shown: bool| {
            div()
                .id(id)
                .flex_1()
                .h(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .cursor_pointer()
                .text_size(fonts::ui(cx, 12.))
                .role(Role::Tab)
                .aria_label(label)
                .aria_selected(shown)
                .focus_visible(move |el| el.border_color(ring))
                // Focusable, and Enter or Space clicks it.
                .tab_index(0)
                .map(|el| match shown {
                    true => el
                        .bg(raised)
                        .text_color(on)
                        .font_weight(FontWeight::SEMIBOLD),
                    false => el.text_color(off),
                })
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.show_tab(tab, cx)))
                .test_support()
        };
        h_flex()
            .flex_none()
            .ml(px(16.))
            .mr(px(8.))
            .mb(px(8.))
            .p(px(2.))
            .gap(px(2.))
            .rounded_full()
            .bg(track)
            .child(side("seg-open", "Open", SidebarTab::Sessions, !history))
            .child(side("seg-history", "History", SidebarTab::History, history))
    }

    /// The filter field the Sessions and History panels share (the mockup's `.field`).
    fn filter_field(&self, cx: &App) -> impl IntoElement + use<> {
        let faint = faint(cx);
        let kbd = div()
            .px(px(4.))
            .rounded(px(5.))
            .border_1()
            .border_color(cx.theme().border)
            .text_size(fonts::ui(cx, 11.))
            .text_color(faint)
            .child(FILTER_KEY);
        h_flex()
            .id("sessions-filter")
            .mx(px(8.))
            .mb(px(8.))
            .h(px(28.))
            .px(px(8.))
            .gap(px(8.))
            .rounded(px(8.))
            .bg(aurora::vidro(cx))
            .border_1()
            .border_color(aurora::borda_forte(cx))
            .child(
                Icon::new(Lucide::ListFilter)
                    .size(px(14.))
                    .text_color(aurora::nevoa(cx)),
            )
            .child(
                Input::new(&self.sessions_filter)
                    .appearance(false)
                    .small()
                    .flex_1(),
            )
            .child(kbd)
            .test_support()
    }

    /// The Sessions filter's text, lowercased: rows show when their title holds it.
    fn filter(&self, cx: &App) -> String {
        self.sessions_filter.read(cx).value().to_lowercase()
    }

    /// The filter has text: the sections and groups show unfolded, and their toggles wait.
    fn filtering(&self, cx: &App) -> bool {
        !self.sessions_filter.read(cx).value().is_empty()
    }

    /// The History rows the filter leaves.
    fn listed_history(&self, cx: &App) -> Vec<&SessionSummary> {
        let filter = self.filter(cx);
        let mut rows = self.history_rows();
        rows.retain(|row| shows(&filter, history_title(row)));
        rows
    }

    /// ⌘K: shows the Sessions panel with the caret in its filter.
    pub(crate) fn filter_sessions(
        &mut self,
        _: &FilterSessions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_settings(window, cx);
        self.show_tab(SidebarTab::Sessions, cx);
        self.filter_open = true;
        self.sessions_filter
            .update(cx, |input, cx| input.focus(window, cx));
    }

    /// The group holding session `id`.
    fn group_of(&self, id: &str) -> Option<usize> {
        let holds = |group: &SessionGroup| group.sessions.iter().any(|s| s == id);
        self.groups.iter().position(holds)
    }

    /// Takes session `id` out of its group and its work area.
    pub(crate) fn ungroup(&mut self, id: &str) {
        for group in &mut self.groups {
            group.sessions.retain(|s| s != id);
        }
        for area in &mut self.work_areas {
            area.panes.retain(|s| s != id);
        }
    }

    /// An open session dropped on group `to`'s header joins it; dropped on the ungrouped rows
    /// (`None`), it leaves its group.
    fn group_session(
        &mut self,
        dragged: &DraggedSession,
        to: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if let Dragged::Open(session) = &dragged.source {
            let id = session.read(cx).id.clone();
            self.move_to_group(&id, to, cx);
        }
    }

    /// An open session dropped on `target`'s row takes its place and joins its group: from above
    /// it lands after it, from below before it. The Agents cards and the saved state follow.
    fn reorder(
        &mut self,
        dragged: &DraggedSession,
        target: &Entity<ChatSession>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Dragged::Open(session) = &dragged.source else {
            return;
        };
        if let Some(area) = self.area_of(&target.read(cx).id) {
            self.add_to_area(area, session, window, cx);
            return;
        }
        let at = |s: &Entity<ChatSession>| self.sessions.iter().position(|x| x == s);
        let (Some(from), Some(to)) = (at(session), at(target)) else {
            return;
        };
        if from == to {
            return;
        }
        let moved = self.sessions.remove(from);
        self.sessions.insert(to, moved);
        self.sync_agents(cx);
        let (id, group) = (
            session.read(cx).id.clone(),
            self.group_of(&target.read(cx).id),
        );
        self.move_to_group(&id, group, cx);
    }

    /// Session `id` joins group `to`, leaving the one it was in; `None` only takes it out.
    fn move_to_group(&mut self, id: &str, to: Option<usize>, cx: &mut Context<Self>) {
        self.ungroup(id);
        if let Some(group) = to.and_then(|ix| self.groups.get_mut(ix)) {
            group.sessions.push(id.to_string());
        }
        self.save_state(cx);
        cx.notify();
    }

    /// A group named "New group" at the end of the list, holding session `with` if given, its
    /// name being typed.
    fn new_group(&mut self, with: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = with {
            self.ungroup(id);
        }
        self.groups.push(SessionGroup {
            name: "New group".into(),
            collapsed: false,
            sessions: with.map(str::to_string).into_iter().collect(),
            color: (self.groups.len() % GROUP_COLORS.len()) as u8,
        });
        self.save_state(cx);
        self.rename(Renamed::Group(self.groups.len() - 1), window, cx);
    }

    /// Deletes group `ix`; its sessions stay open, in no group.
    fn delete_group(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.renaming = None;
        self.groups.remove(ix);
        self.save_state(cx);
        cx.notify();
    }

    /// A work area named "New work area" at the end of the list, its name being typed. It stays
    /// hidden until clicked.
    fn new_work_area(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.work_areas.push(WorkArea {
            name: "New work area".into(),
            ..Default::default()
        });
        self.save_state(cx);
        self.rename(Renamed::Area(self.work_areas.len() - 1), window, cx);
    }

    /// Deletes work area `ix`; its sessions stay open, back in the Open list. Panes stay as they are.
    fn delete_work_area(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.renaming = None;
        self.shown_area = match self.shown_area {
            Some(shown) if shown == ix => None,
            Some(shown) if shown > ix => Some(shown - 1),
            other => other,
        };
        self.work_areas.remove(ix);
        self.save_state(cx);
        cx.notify();
    }

    /// Turns a session's title or a group's name into an input holding it: Enter, or the focus
    /// leaving, renames; Esc does not.
    fn rename(&mut self, what: Renamed, window: &mut Window, cx: &mut Context<Self>) {
        let value = match &what {
            Renamed::Session(session) => {
                let title = session.read(cx).model.named_title();
                title.unwrap_or_default().to_string()
            }
            Renamed::Group(ix) => self.groups[*ix].name.clone(),
            Renamed::Area(ix) => self.work_areas[*ix].name.clone(),
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.end_rename(true, window, cx),
            InputEvent::Blur => this.commit_rename(cx),
            _ => {}
        });
        self.renaming = Some((what, input, events));
        cx.notify();
    }

    /// Enter (`commit`) or Esc in the input: the focus goes back to the focused pane.
    fn end_rename(&mut self, commit: bool, window: &mut Window, cx: &mut Context<Self>) {
        match commit {
            true => self.commit_rename(cx),
            false => self.renaming = None,
        }
        self.focus_pane(self.focused_pane, window, cx);
    }

    /// A session takes the typed name; an empty one, or the agent's title unchanged, gives it
    /// the agent's title back. A group keeps its name when the typed one is empty.
    fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some((what, input, _)) = self.renaming.take() else {
            return;
        };
        let name = input.read(cx).value().trim().to_string();
        match what {
            Renamed::Session(session) => session.update(cx, |s, cx| {
                let new = !name.is_empty() && s.model.title.as_ref() != Some(&name);
                s.rename(new.then_some(name), cx)
            }),
            Renamed::Group(ix) => {
                if let Some(group) = self.groups.get_mut(ix).filter(|_| !name.is_empty()) {
                    group.name = name;
                }
            }
            Renamed::Area(ix) => {
                if let Some(area) = self.work_areas.get_mut(ix).filter(|_| !name.is_empty()) {
                    area.name = name;
                }
            }
        }
        self.save_state(cx);
        cx.notify();
    }

    /// The input of `what` while it is renamed.
    fn renaming(&self, what: &Renamed) -> Option<Input> {
        let (renamed, input, _) = self.renaming.as_ref()?;
        (renamed == what).then(|| Input::new(input).xsmall().flex_1())
    }

    /// A group's header (the mockup's `.grp`): its chevron, swatch, name and session count, and
    /// while collapsed an amber `● N` for those that need you; its menu renames or deletes it. An
    /// open session dropped on it joins the group.
    fn group_header(
        &self,
        ix: usize,
        group: &SessionGroup,
        count: usize,
        needs: usize,
        collapsed: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let chevron = match collapsed {
            true => IconName::ChevronRight,
            false => IconName::ChevronDown,
        };
        let input = self.renaming(&Renamed::Group(ix));
        let name = group.name.clone();
        let swatch = GROUP_COLORS[group.color as usize % GROUP_COLORS.len()](cx);
        let (faint, warn) = (faint(cx), theme.warning);
        let workspace = cx.entity().downgrade();
        h_flex()
            .id(("group-row", ix))
            .w_full()
            .h(px(28.))
            .pl(px(2.))
            .pr(px(8.))
            .gap(px(2.))
            .text_size(fonts::ui(cx, 13.))
            .text_color(aurora::tinta(cx))
            .child(
                Button::new(("group-toggle", ix))
                    .ghost()
                    .xsmall()
                    .icon(chevron)
                    .accessibility_label(match collapsed {
                        true => "Expand group",
                        false => "Collapse group",
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.filtering(cx) {
                            return;
                        }
                        this.groups[ix].collapsed = !this.groups[ix].collapsed;
                        this.save_state(cx);
                        cx.notify();
                    })),
            )
            .child(
                h_flex()
                    .id(("group", ix))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px(px(4.))
                    .gap(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .aria_label(format!("{name}, {count}"))
                    .drag_over(light)
                    .on_drop(cx.listener(move |this, dragged: &DraggedSession, _, cx| {
                        this.group_session(dragged, Some(ix), cx)
                    }))
                    .on_action(cx.listener(|this, _: &Escape, window, cx| {
                        this.end_rename(false, window, cx)
                    }))
                    .child(Icon::new(Lucide::Folder).size(px(14.)).text_color(swatch))
                    .map(|el| match input {
                        Some(input) => el.child(input),
                        None => el
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(fonts::ui(cx, 11.))
                                    .text_color(faint)
                                    .child(count.to_string()),
                            )
                            .children((collapsed && needs > 0).then(|| {
                                let text = format!("● {needs}");
                                div()
                                    .id(("group-needs", ix))
                                    .flex_none()
                                    .text_size(fonts::ui(cx, 11.))
                                    .text_color(warn)
                                    .aria_label(text.clone())
                                    .child(text)
                                    .test_support()
                            }))
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                if event.click_count() > 1 {
                                    this.rename(Renamed::Group(ix), window, cx)
                                }
                            })),
                    })
                    // Registers the id so tests can find it and drop on it.
                    .test_support(),
            )
            .context_menu(move |menu, _, _| {
                let (rename, delete) = (workspace.clone(), workspace.clone());
                menu.item(
                    PopupMenuItem::new("Rename group").on_click(move |_, window, cx| {
                        rename
                            .update(cx, |w, cx| w.rename(Renamed::Group(ix), window, cx))
                            .ok();
                    }),
                )
                .item(
                    PopupMenuItem::new("Delete group").on_click(move |_, _, cx| {
                        delete.update(cx, |w, cx| w.delete_group(ix, cx)).ok();
                    }),
                )
            })
    }

    /// A work area's row, built like `group_header`: its chevron, then `▥`, its name and session
    /// count, and while hidden an amber `● N` for those that need you. A click shows the area, a
    /// double click renames it; an open session dropped on it joins it.
    #[allow(clippy::too_many_arguments)]
    fn work_area_row(
        &self,
        ix: usize,
        area: &WorkArea,
        count: usize,
        shown: bool,
        needs: usize,
        collapsed: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let chevron = match collapsed {
            true => IconName::ChevronRight,
            false => IconName::ChevronDown,
        };
        let input = self.renaming(&Renamed::Area(ix));
        let name = area.name.clone();
        let (faint, warn) = (faint(cx), cx.theme().warning);
        let workspace = cx.entity().downgrade();
        h_flex()
            .id(("work-area-row", ix))
            .w_full()
            .h(px(28.))
            .pl(px(2.))
            .pr(px(8.))
            .gap(px(2.))
            .text_size(fonts::ui(cx, 13.))
            .text_color(aurora::tinta(cx))
            .child(
                Button::new(("work-area-toggle", ix))
                    .ghost()
                    .xsmall()
                    .icon(chevron)
                    .accessibility_label(match collapsed {
                        true => "Expand work area",
                        false => "Collapse work area",
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.filtering(cx) {
                            return;
                        }
                        this.work_areas[ix].collapsed = !this.work_areas[ix].collapsed;
                        this.save_state(cx);
                        cx.notify();
                    })),
            )
            .child(
                aurora::tab(shown, cx)
                    .id(("work-area", ix))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px(px(4.))
                    .gap(px(8.))
                    .rounded(px(8.))
                    .aria_label(format!("{name}, {count}"))
                    .aria_selected(shown)
                    .drag_over(light)
                    .on_drop(
                        cx.listener(move |this, dragged: &DraggedSession, window, cx| {
                            if let Dragged::Open(session) = &dragged.source {
                                this.add_to_area(ix, session, window, cx);
                            }
                        }),
                    )
                    .on_action(cx.listener(|this, _: &Escape, window, cx| {
                        this.end_rename(false, window, cx)
                    }))
                    .child(
                        Icon::new(Lucide::LayoutPanelLeft)
                            .size(px(14.))
                            .text_color(aurora::ceu(cx)),
                    )
                    .map(|el| match input {
                        Some(input) => el.child(input),
                        None => el
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(fonts::ui(cx, 11.))
                                    .text_color(faint)
                                    .child(count.to_string()),
                            )
                            .children((!shown && needs > 0).then(|| {
                                let text = format!("● {needs}");
                                div()
                                    .id(("work-area-needs", ix))
                                    .flex_none()
                                    .text_size(fonts::ui(cx, 11.))
                                    .text_color(warn)
                                    .aria_label(text.clone())
                                    .child(text)
                                    .test_support()
                            }))
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                match event.click_count() {
                                    1 => this.show_area(ix, None, window, cx),
                                    _ => this.rename(Renamed::Area(ix), window, cx),
                                }
                            })),
                    })
                    .test_support(),
            )
            .context_menu(move |menu, _, _| {
                let (rename, delete) = (workspace.clone(), workspace.clone());
                menu.item(
                    PopupMenuItem::new("Rename work area").on_click(move |_, window, cx| {
                        rename
                            .update(cx, |w, cx| w.rename(Renamed::Area(ix), window, cx))
                            .ok();
                    }),
                )
                .item(
                    PopupMenuItem::new("Delete work area").on_click(move |_, _, cx| {
                        delete.update(cx, |w, cx| w.delete_work_area(ix, cx)).ok();
                    }),
                )
            })
    }

    /// The History panel: its title and switch, the shared filter, the All projects row, then
    /// the agent's sessions the filter leaves by day (each day foldable), lazily, or the hint to
    /// choose an AI.
    fn render_history(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let rows = self.listed_history(cx).len();
        let all = h_flex().px(px(16.)).pb(px(8.)).child(
            Switch::new("all-projects")
                .xsmall()
                .label("All projects")
                .checked(self.all_projects)
                .on_click(cx.listener(|this, all: &bool, _, cx| {
                    this.all_projects = *all;
                    cx.notify();
                })),
        );
        v_flex()
            .size_full()
            .child(side_title("Sessions", cx))
            .child(self.segmented(true, cx))
            .child(self.filter_field(cx))
            .child(all)
            .children((self.filtering(cx) && rows == 0).then(|| no_match_hint(cx)))
            .map(|el| match self.default_agent() {
                None => el.child(
                    div()
                        .id("history-hint")
                        .p_2()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Choose an AI in Settings to see its history.")
                        .test_support(),
                ),
                // Only the visible rows render: an agent can hold thousands of sessions.
                Some(_) => el.child(
                    uniform_list(
                        "history",
                        self.history_entries(cx).len(),
                        cx.processor(|this, range: Range<usize>, _, cx| {
                            let rows = this.listed_history(cx);
                            let entries = this.history_entries(cx);
                            range
                                .map(|ix| match &entries[ix] {
                                    HistoryEntry::Day { key, label, count } => {
                                        this.day_header(key, label, *count, cx).into_any_element()
                                    }
                                    HistoryEntry::Row(ix) => {
                                        this.history_row(*ix, rows[*ix], cx).into_any_element()
                                    }
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .flex_1()
                    .min_h_0()
                    .px(px(8.)),
                ),
            })
    }

    /// The history list's cells: each day's header (`Today`, `Yesterday`, `Last Week`, `Earlier`)
    /// with its count, then its rows unless folded. A row's number is its place in
    /// `listed_history`.
    fn history_entries(&self, cx: &App) -> Vec<HistoryEntry> {
        let (rows, now) = (self.listed_history(cx), Utc::now());
        let unfolded = self.filtering(cx);
        let day = |row: &SessionSummary| {
            let days = (row.updated_at.as_deref())
                .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                .map(|at| (now - at.to_utc()).num_days());
            match days {
                Some(..1) => ("h-today", "Today"),
                Some(1) => ("h-yesterday", "Yesterday"),
                Some(2..=7) => ("h-week", "Last Week"),
                _ => ("h-earlier", "Earlier"),
            }
        };
        let mut entries: Vec<HistoryEntry> = Vec::new();
        let mut last = None;
        for (ix, row) in rows.iter().enumerate() {
            let (key, label) = day(row);
            if last != Some(key) {
                last = Some(key);
                entries.push(HistoryEntry::Day {
                    key,
                    label,
                    count: 0,
                });
            }
            if let Some(HistoryEntry::Day { count, .. }) = entries
                .iter_mut()
                .rev()
                .find(|e| matches!(e, HistoryEntry::Day { key: k, .. } if *k == key))
            {
                *count += 1;
            }
            if unfolded || !self.folded.contains(key) {
                entries.push(HistoryEntry::Row(ix));
            }
        }
        entries
    }

    /// A day's header cell: as tall as a row, the header at its foot, so the list stays uniform.
    fn day_header(
        &self,
        key: &'static str,
        label: &'static str,
        count: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let folded = self.folded.contains(key) && !self.filtering(cx);
        v_flex().h(px(44.)).justify_end().pb(px(2.)).child(
            section_header(key, label, Some(count), folded, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.fold(key, cx)))
                .test_support(),
        )
    }

    /// An open session's row (the mockup's `.r2`): the status dot, its title and how long it has
    /// been in its state (a turn: since it started), then what it does; Open to the side and ×
    /// show on hover. A group's rows sit further in.
    fn open_row(
        &self,
        ix: usize,
        session: &Entity<ChatSession>,
        grouped: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let s = session.read(cx);
        let glyph = status_glyph(s.status(), s.model.done, cx);
        let needs = matches!(s.status(), TurnState::NeedsYou);
        let agent = s.agent.clone();
        let title = session_title(s).to_string();
        // ponytail: repainted by the sessions' own ticks, so an idle row's time moves only when
        // something else repaints; a 1 s timer while any row shows a time if that matters.
        let age = s.since.map(|since| match s.status() {
            TurnState::Working | TurnState::NeedsYou => {
                clock_age(s.turn_started().unwrap_or(since).elapsed())
            }
            _ => short_age(since.elapsed()),
        });
        let detail = line_two(
            ("open-detail", ix),
            detail(&s.model),
            live_subagents(&s.model),
            cx,
        );
        let active = self.panes[self.focused_pane].session() == Some(session);
        let (open, side, end) = (session.clone(), session.clone(), session.clone());
        let menu_session = session.clone();
        let workspace = cx.entity().downgrade();
        let input = self.renaming(&Renamed::Session(session.clone()));
        let dragged = DraggedSession {
            title: title.clone().into(),
            source: Dragged::Open(session.clone()),
        };
        let (over, target) = (session.clone(), session.clone());
        let fg = theme.foreground;
        let renamed = input.is_some();
        let browser = self.browsers.contains_key(&session.entity_id()).then(|| {
            div()
                .id(("open-browser", ix))
                .flex_none()
                .aria_label("Has a browser")
                .child(
                    Icon::new(Lucide::Globe)
                        .size(px(12.))
                        .text_color(theme.muted_foreground),
                )
        });
        let line_one = h_flex()
            .gap(px(4.))
            .map(|el| match input {
                Some(input) => el.child(input),
                None => el.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(fonts::ui(cx, 13.))
                        .line_height(px(18.))
                        .text_color(fg)
                        .when(needs, |el| el.font_weight(FontWeight::SEMIBOLD))
                        .child(title.clone()),
                ),
            })
            .children(browser);
        let age = age.map(|age| {
            div()
                .id(("open-age", ix))
                .aria_label(age.clone())
                .child(age)
                .test_support()
        });
        let meta = meta(age, agent, cx);
        two_line_row(active, grouped, cx)
            .id(("open-row", ix))
            // Another open row dropped here takes this one's place.
            .drag_over(
                move |style, dragged: &DraggedSession, _, cx| match &dragged.source {
                    Dragged::Open(s) if *s != over => aurora::drop_target(style, cx),
                    _ => style,
                },
            )
            .on_drop(
                cx.listener(move |this, dragged: &DraggedSession, window, cx| {
                    this.reorder(dragged, &target, window, cx)
                }),
            )
            .child(
                h_flex()
                    .id(("open", ix))
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(glyph)
                    .child(v_flex().flex_1().min_w_0().child(line_one).child(detail))
                    .child(meta)
                    .aria_label(title)
                    .on_action(cx.listener(|this, _: &Escape, window, cx| {
                        this.end_rename(false, window, cx)
                    }))
                    // A second click renames.
                    .when(!renamed, |el| {
                        el.on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            match event.click_count() {
                                1 => this.show(open.clone(), false, window, cx),
                                _ => this.rename(Renamed::Session(open.clone()), window, cx),
                            }
                        }))
                        .on_drag(dragged, DraggedSession::preview)
                    })
                    // Registers the id so tests can find and drag it.
                    .test_support(),
            )
            .child(
                hover_chip()
                    .when(self.panes.len() < MAX_PANES, |el| {
                        el.child(side_button(("open-side", ix)).on_click(cx.listener(
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.show(side.clone(), true, window, cx)
                            },
                        )))
                    })
                    .child(
                        chip_button(("open-close", ix), IconName::Close, "End session").on_click(
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_session(&end, window, cx)
                            }),
                        ),
                    ),
            )
            .context_menu(move |menu, _, cx| {
                let Some(w) = workspace.upgrade() else {
                    return menu;
                };
                w.read(cx).session_menu(menu, &w, &menu_session, cx)
            })
    }

    /// A draft's row: a pencil in a ring, "New session" and `Not started` (once it sends, its session's
    /// dot and line); × discards it.
    fn draft_row(
        &self,
        ix: usize,
        draft: &Entity<DraftView>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let active = self.panes[self.focused_pane].draft() == Some(draft);
        let (open, end) = (draft.clone(), draft.clone());
        let starting = draft.read(cx).starting.as_ref().map(|chat| chat.read(cx));
        let title = draft_title(draft, cx);
        let glyph = match starting {
            Some(s) => status_glyph(s.status(), s.model.done, cx),
            None => draft_glyph(cx),
        };
        let line = match starting {
            Some(s) => line_two(
                ("draft-detail", ix),
                detail(&s.model),
                live_subagents(&s.model),
                cx,
            ),
            None => line_two(("draft-detail", ix), Detail::Draft, 0, cx),
        };
        let title_color = match starting {
            Some(_) => theme.foreground,
            None => theme.muted_foreground,
        };
        let dragged = DraggedSession {
            title: title.clone().into(),
            source: Dragged::Draft(draft.clone()),
        };
        let agent = draft.read(cx).agent.clone();
        two_line_row(active, false, cx)
            .id(("draft-row", ix))
            .child(
                h_flex()
                    .id(("draft", ix))
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(glyph)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(fonts::ui(cx, 13.))
                                    .line_height(px(18.))
                                    .text_color(title_color)
                                    .child(title.clone()),
                            )
                            .child(line),
                    )
                    .child(meta(None::<Div>, agent, cx))
                    .aria_label(title)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_draft(open.clone(), window, cx)
                    }))
                    .on_drag(dragged, DraggedSession::preview)
                    // Registers the id so tests can find and drag it.
                    .test_support(),
            )
            .child(hover_chip().child(
                chip_button(("draft-close", ix), IconName::Close, "Discard draft").on_click(
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_draft(&end, window, cx)
                    }),
                ),
            ))
    }

    /// An open session's menu: rename, fork, and moving it between groups.
    fn session_menu(
        &self,
        menu: PopupMenu,
        workspace: &Entity<Self>,
        session: &Entity<ChatSession>,
        cx: &App,
    ) -> PopupMenu {
        let s = session.read(cx);
        let (agent, id, cwd) = (s.agent.clone(), s.id.clone(), s.cwd.clone());
        let agent_id = agent.clone();
        let title = s.model.shown_title().map(str::to_string);
        let current = self.group_of(&id);
        let renamed = session.clone();
        let menu = menu
            .item(item(workspace, "Rename", move |w, window, cx| {
                w.rename(Renamed::Session(renamed.clone()), window, cx)
            }))
            .when(self.can_fork(&agent, cx), |menu| {
                let (id, cwd) = (id.clone(), cwd.clone());
                menu.item(item(workspace, "Fork", move |w, window, cx| {
                    let (agent, id, title) = (agent.clone(), id.clone(), title.clone());
                    w.fork(agent, id, title, cwd.clone(), window, cx)
                }))
            })
            .when(agent_id == "claude", |menu| {
                let session = session.clone();
                menu.item(item(
                    workspace,
                    "Continue in terminal",
                    move |w, window, cx| w.continue_in_terminal(&session, window, cx),
                ))
            })
            .separator();
        let groups = self.groups.iter().enumerate();
        let menu = groups
            .filter(|(ix, _)| Some(*ix) != current)
            .fold(menu, |menu, (ix, group)| {
                let id = id.clone();
                let label = format!("Move to {}", group.name);
                menu.item(item(workspace, label, move |w, _, cx| {
                    w.move_to_group(&id, Some(ix), cx)
                }))
            });
        let new = id.clone();
        menu.item(item(
            workspace,
            "New group with this session",
            move |w, window, cx| w.new_group(Some(&new), window, cx),
        ))
        .when(current.is_some(), |menu| {
            menu.item(item(workspace, "Remove from group", move |w, _, cx| {
                w.move_to_group(&id, None, cx)
            }))
        })
    }

    /// A History row (the mockup's `.r1`): ↺, the title and how long ago it was updated; Open to
    /// the side shows on hover.
    fn history_row(
        &self,
        ix: usize,
        summary: &SessionSummary,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let title = history_title(summary).to_string();
        let date = (summary.updated_at.as_deref()).and_then(|at| relative_date(at, Utc::now()));
        let (open, side, source) = (summary.clone(), summary.clone(), summary.clone());
        let workspace = cx.entity().downgrade();
        let dragged = DraggedSession {
            title: title.clone().into(),
            source: Dragged::History(summary.clone()),
        };
        let forkable = self
            .default_agent()
            .is_some_and(|agent| self.can_fork(&agent, cx));
        let elsewhere = self.elsewhere.contains(&summary.id)
            && self.session("claude", &summary.id, cx).is_none();
        let agent = self.default_agent().unwrap_or_default();
        let glyph = match elsewhere {
            true => ring_glyph(cx).child(
                Icon::new(Lucide::AppWindow)
                    .size(px(11.))
                    .text_color(aurora::nevoa(cx)),
            ),
            false => ring_glyph(cx).child(
                Icon::new(Lucide::Clock)
                    .size(px(11.))
                    .text_color(aurora::nevoa(cx)),
            ),
        };
        let line = match elsewhere {
            true => div()
                .id(("history-elsewhere", ix))
                .aria_label("Open elsewhere")
                .child("Open elsewhere")
                .test_support()
                .into_any_element(),
            false => div()
                .child(
                    (summary.cwd.file_name())
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                )
                .into_any_element(),
        };
        two_line_row(false, false, cx)
            .id(("history-row", ix))
            // A list's row is laid out on its own: without a width it takes its title's.
            .w_full()
            .h(px(44.))
            .child(
                h_flex()
                    .id(("history", ix))
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .aria_label(title.clone())
                    .child(glyph)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(fonts::ui(cx, 13.))
                                    .line_height(px(18.))
                                    .text_color(cx.theme().foreground)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(fonts::ui(cx, 11.))
                                    .line_height(px(15.))
                                    .text_color(aurora::nevoa(cx))
                                    .child(line),
                            ),
                    )
                    .child(meta(date, agent, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.resume(&open, false, window, cx)
                    }))
                    .on_drag(dragged, DraggedSession::preview)
                    // Registers the id so tests can find and drag it.
                    .test_support(),
            )
            .when(self.panes.len() < MAX_PANES, |el| {
                el.child(
                    hover_chip().child(side_button(("history-side", ix)).on_click(cx.listener(
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.resume(&side, true, window, cx)
                        },
                    ))),
                )
            })
            .context_menu(move |menu, _, _| {
                let (workspace, source) = (workspace.clone(), source.clone());
                menu.when(forkable, |menu| {
                    menu.item(PopupMenuItem::new("Fork").on_click(move |_, window, cx| {
                        let (id, title, cwd) =
                            (source.id.clone(), source.title.clone(), source.cwd.clone());
                        workspace
                            .update(cx, |w, cx| {
                                let Some(agent) = w.default_agent() else {
                                    return;
                                };
                                w.fork(agent, id, title, cwd, window, cx)
                            })
                            .ok();
                    }))
                })
            })
    }
}

/// A panel's title row (the mockup's `.ptitle`); the caller appends its buttons. GPUI has no
/// letter spacing, so the mockup's 0.07 em tracking is left out.
pub(crate) fn panel_title(label: &str, cx: &App) -> Div {
    h_flex()
        .items_center()
        .gap_1()
        .h(px(TOP_ROW))
        .flex_none()
        .pl(px(16.))
        .pr(px(8.))
        .text_size(fonts::ui(cx, 15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(aurora::tinta(cx))
        .child(div().flex_1().child(label.to_string()))
}

/// A sidebar view's title row: `panel_title` with room at the right for the Hide Sidebar button.
pub(crate) fn side_title(label: &str, cx: &App) -> Div {
    panel_title(label, cx).pr(px(46.))
}

/// The rail's width, its divider included.
pub(crate) const RAIL_WIDTH: f32 = 72.;

/// The height of the window's top row: the rail's gap for the traffic lights, the sidebar's
/// header and the toolbar share it.
pub(crate) const TOP_ROW: f32 = 44.;

/// The rail's first row: the traffic lights sit over it, and it moves the window.
fn rail_top(window: &Window) -> impl IntoElement + use<> {
    let row = TitleBar::new()
        .pl_0()
        .h(px(TOP_ROW))
        .bg(gpui_kit::transparent_black());
    // In full screen the traffic lights leave and the row shrinks.
    match window.is_fullscreen() {
        true => div().h(px(8.)).into_any_element(),
        false => row.into_any_element(),
    }
}

/// The line a filter that matches nothing shows.
fn no_match_hint(cx: &App) -> impl IntoElement + use<> {
    div()
        .id("sessions-no-match")
        .px(px(8.))
        .py(px(4.))
        .text_size(fonts::ui(cx, 11.))
        .text_color(faint(cx))
        .aria_label("No sessions match")
        .child("No sessions match")
        .test_support()
}

/// Faint text: counts, times, the filter's key (the mockup's `--dim`).
fn faint(cx: &App) -> Hsla {
    aurora::nevoa_2(cx)
}

/// A Sessions section's header (the mockup's `.sec-head`): chevron and name at the left, `count`
/// at the right, 12 px 600 muted; the caller's click folds it.
fn section_header(
    id: &'static str,
    name: &str,
    count: Option<usize>,
    folded: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let (muted, ring) = (aurora::nevoa(cx), theme.ring);
    let chevron = match folded {
        true => IconName::ChevronRight,
        false => IconName::ChevronDown,
    };
    let label = match count {
        Some(count) => format!("{name} {count}"),
        None => name.to_string(),
    };
    h_flex()
        .id(id)
        .w_full()
        .min_w_0()
        .gap(px(4.))
        .px(px(8.))
        .py(px(4.))
        .rounded(px(8.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .cursor_pointer()
        .text_size(fonts::ui(cx, 12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(muted)
        .role(Role::Button)
        .aria_label(label)
        .aria_expanded(!folded)
        .focus_visible(move |el| el.border_color(ring))
        // Focusable, and Enter or Space clicks it.
        .tab_index(0)
        .child(Icon::new(chevron).size(px(11.)).text_color(muted))
        .child(div().min_w_0().truncate().child(name.to_string()))
        .child(div().flex_1())
        .children(count.map(|count| {
            div()
                .flex_none()
                .font_weight(FontWeight::NORMAL)
                .child(count.to_string())
        }))
}

/// A session's state as a glyph (the mockup's `.st`, 18 px): a spinner while it works, a hand on
/// an orange disc while it needs the user, a check on a green one when done, a cross on a red
/// one when it failed, a bare ring when it has not run.
pub(crate) fn status_glyph(state: &TurnState, done: bool, cx: &App) -> Div {
    let disc = |fill: Hsla, name: Lucide| {
        let mark = Icon::new(name)
            .size(px(11.))
            .text_color(aurora::on_boreal(cx));
        glyph_box().bg(fill).child(mark)
    };
    match state {
        TurnState::Working => glyph_box().child(Spinner::new().xsmall().color(aurora::ceu(cx))),
        TurnState::NeedsYou => disc(aurora::brasa(cx), Lucide::Hand),
        TurnState::Error(_) => disc(aurora::erro(cx), Lucide::X),
        TurnState::Idle if done => disc(aurora::ok(cx), Lucide::Check),
        TurnState::Idle => ring_glyph(cx),
    }
}

/// A draft's glyph: a pencil in a ring.
pub(crate) fn draft_glyph(cx: &App) -> Div {
    ring_glyph(cx).child(
        Icon::new(Lucide::Pencil)
            .size(px(11.))
            .text_color(aurora::nevoa(cx)),
    )
}

fn ring_glyph(cx: &App) -> Div {
    glyph_box().border_1().border_color(aurora::borda_forte(cx))
}

fn glyph_box() -> Div {
    div()
        .flex_none()
        .size(px(18.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
}

/// The group the rows' hover chips follow.
const ROW_GROUP: &str = "session-row";

/// A session or draft row (the mockup's `.srow`): 44 px, 8 px corners, 4 × 8 px padding; a
/// group's rows sit 16 px further in.
fn two_line_row(active: bool, grouped: bool, cx: &App) -> Div {
    aurora::tab(active, cx)
        .group(ROW_GROUP)
        .relative()
        .items_center()
        .min_h(px(44.))
        .py(px(4.))
        .px(px(8.))
        .ml(px(if grouped { 16. } else { 0. }))
        .rounded(px(8.))
        .text_size(fonts::ui(cx, 13.))
}

/// A row's buttons (`chip_button`) over its meta column, at its right end and shown while the row
/// is hovered (the mockup's `.hover-actions` in place of `.s-meta`). Transparent otherwise, they
/// stay in place for the screen reader. They lie over the row's own click: each stops it.
fn hover_chip() -> Div {
    h_flex()
        .absolute()
        .top_0()
        .bottom_0()
        .right(px(8.))
        .items_center()
        .gap(px(2.))
}

/// A row's time over its agent (the mockup's `.s-meta`), hidden while the row's buttons show.
fn meta(time: Option<impl IntoElement>, agent: String, cx: &App) -> Div {
    v_flex()
        .flex_none()
        .items_end()
        .max_w(px(64.))
        .text_size(fonts::ui(cx, 11.))
        .line_height(px(15.))
        .text_color(aurora::nevoa(cx))
        .group_hover(ROW_GROUP, |style| style.opacity(0.))
        .children(time)
        .child(div().max_w_full().truncate().child(agent))
}

/// A hover chip's button: invisible until its row is hovered, or the keyboard focuses it.
fn chip_button(id: impl Into<ElementId>, icon: IconName, tip: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .icon(icon)
        .tooltip(tip)
        .accessibility_label(tip)
        .opacity(0.)
        .group_hover(ROW_GROUP, |style| style.opacity(1.))
        .focus_visible(|style| style.opacity(1.))
}

/// A row's second line (11 px, muted; orange while it waits on the user): what the session does,
/// then its live subagents. Its accessible name is the whole line.
fn line_two(id: impl Into<ElementId>, detail: Detail, live: usize, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let exited = matches!(detail, Detail::Exited);
    let hold = matches!(detail, Detail::Permission(_) | Detail::Question(_));
    let (lead, rest) = match detail {
        Detail::Doing(text) => ("", text),
        Detail::Permission(title) => ("Permission:", format!(" {title}")),
        Detail::Question(text) => ("Question:", format!(" {text}")),
        Detail::Done => ("✓ Done", String::new()),
        Detail::Idle => ("", "Idle".into()),
        Detail::Exited => ("Agent exited", String::new()),
        Detail::Draft => ("", "Not started".into()),
    };
    let text = format!("{lead}{}", rest.replace('\n', " "));
    // Extra facts are their own elements, not joined by a middle dot.
    let mut extras = Vec::new();
    if exited {
        extras.push("Restart".to_string());
    }
    match live {
        0 => {}
        1 => extras.push("1 subagent".into()),
        n => extras.push(format!("{n} subagents")),
    }
    let name = [text.clone()]
        .into_iter()
        .chain(extras.clone())
        .collect::<Vec<_>>()
        .join(", ");
    h_flex()
        .id(id)
        .gap(px(6.))
        .text_size(fonts::ui(cx, 11.))
        .line_height(px(15.))
        .text_color(match hold {
            true => aurora::brasa_text(cx),
            false => theme.muted_foreground,
        })
        .aria_label(name)
        .child(div().min_w_0().truncate().child(text))
        .children(extras.into_iter().map(|e| div().flex_none().child(e)))
        .test_support()
}

pub(crate) fn session_title(s: &ChatSession) -> &str {
    s.model.shown_title().unwrap_or("New session")
}

pub(crate) fn draft_title(draft: &Entity<DraftView>, cx: &App) -> String {
    let starting = draft.read(cx).starting.as_ref().map(|chat| chat.read(cx));
    let title = starting.and_then(|s| s.model.shown_title());
    title.unwrap_or("New session").to_string()
}

fn history_title(summary: &SessionSummary) -> &str {
    summary.title.as_deref().unwrap_or(&summary.id)
}

/// Whether a row titled `title` shows for the lowercased `filter`; an empty one shows all.
fn shows(filter: &str, title: &str) -> bool {
    filter.is_empty() || title.to_lowercase().contains(filter)
}

pub(crate) fn row(active: bool, cx: &App) -> Div {
    aurora::tab(active, cx)
        .w_full()
        .h(px(ROW_HEIGHT))
        .pl_3()
        .pr_1()
        .gap_1()
        .rounded(px(10.))
        .text_sm()
}

/// A rail icon in the middle of a drag.
struct RailDrag {
    key: String,
    label: SharedString,
}

/// A group's header, or the rows outside any group, while an open session is dragged over it:
/// lit as a pane is.
fn light(
    style: StyleRefinement,
    dragged: &DraggedSession,
    _: &mut Window,
    cx: &mut App,
) -> StyleRefinement {
    match dragged.source {
        Dragged::Open(_) => aurora::drop_target(style, cx),
        _ => style,
    }
}

/// A menu item that runs `f` on the workspace.
fn item(
    workspace: &Entity<Workspace>,
    label: impl Into<SharedString>,
    f: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> PopupMenuItem {
    let workspace = workspace.downgrade();
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        workspace.update(cx, |w, cx| f(w, window, cx)).ok();
    })
}

fn side_button(id: impl Into<ElementId>) -> Button {
    chip_button(id, IconName::PanelRightOpen, "Open to the side")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::SidebarTab;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        ElementId, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext,
        VisualTestContext, point, px, size,
    };
    use wai_agent::{SessionEvent, SessionSummary};
    use wai_settings::{AppState, SessionGroup, Settings, WorkArea};

    use std::time::Duration;

    use super::{Detail, TurnState, detail, initials, relative_date, short_age};
    use crate::agents::RegistryEvent;
    use crate::chat::{ChatModel, ChatSession};
    use crate::workspace::Workspace;
    use crate::workspace::tests::{
        click, drag_to_pane, fake_settings, history_settings, launch, load_history, menu_item,
        open, open_at, question, reveal, start_now, wait_until,
    };
    use wai_agent::{ChoiceKind, PermissionChoice, PermissionRequest};

    #[test]
    fn short_ages_round_down() {
        let s = Duration::from_secs;
        assert_eq!(
            [
                s(0),
                s(59),
                s(60),
                s(3599),
                s(3600),
                s(86_399),
                s(86_400),
                s(200_000)
            ]
            .map(short_age),
            ["0s", "59s", "1m", "59m", "1h", "23h", "1d", "2d"]
        );
    }

    #[test]
    fn history_dates_are_relative() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-12T12:00:00Z").unwrap();
        let date = |at: &str| relative_date(at, now.to_utc());
        assert_eq!(date("2026-11-12T13:00:00+02:00").as_deref(), Some("1h"));
        assert_eq!(
            date("2026-11-11T09:30:00.123Z").as_deref(),
            Some("yesterday")
        );
        assert_eq!(date("2026-11-10T12:00:00Z").as_deref(), Some("2d"));
        assert_eq!(date("yesterday"), None);
    }

    #[test]
    fn detail_says_what_the_session_does() {
        let mut m = ChatModel::default();
        assert_eq!(detail(&m), Detail::Idle);
        m.done = true;
        assert_eq!(detail(&m), Detail::Done);
        m.state = TurnState::Working;
        assert_eq!(detail(&m), Detail::Doing("Thinking…".into()));
        m.on_permission(PermissionRequest {
            id: 1,
            session: "s".into(),
            tool_call_id: "t".into(),
            title: "Write notes.md".into(),
            diff: None,
            options: vec![PermissionChoice {
                id: "y".into(),
                name: "Yes".into(),
                kind: ChoiceKind::AllowOnce,
            }],
            subagent: None,
        });
        assert_eq!(detail(&m), Detail::Permission("Write notes.md".into()));
        m.waiting.clear();
        assert_eq!(detail(&m), Detail::Doing("Waiting for you…".into()));
        m.state = TurnState::Error("exit 1".into());
        assert_eq!(detail(&m), Detail::Exited);
    }

    /// History has its own tab: its rows and the "All projects" switch show only there.
    #[gpui_kit::test]
    fn history_has_its_own_tab(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, history_settings(3));
        load_history(&workspace, 3, cx);
        let shown = |id: ElementId, cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.try_find(id).is_some()
            })
        };
        assert!(!shown(("history-side", 0usize).into(), cx));
        assert_eq!(label("seg-history", cx).as_deref(), Some("History"));
        press("seg-history", cx);
        assert!(shown("all-projects".into(), cx));
        assert!(shown(("history-side", 0usize).into(), cx));
        press("tab-files", cx);
        assert!(!shown("all-projects".into(), cx));
    }

    #[gpui_kit::test]
    fn initials_by_characters(_cx: &mut TestAppContext) {
        let words = ["My cards", "Routines", "Rotinas", "日本語", "", "a b c"];
        let got = words.map(initials);
        assert_eq!(got, ["MC", "RO", "RO", "日本", "?", "AB"]);
    }

    /// The Sessions icon's badge counts the sessions that wait for the user.
    #[gpui_kit::test]
    fn rail_badge_counts_needs_you(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, fake_settings("--ask-permission"));
        assert_eq!(label("sessions-badge", cx), None);
        start_now(&workspace, cx);
        let session = workspace.read_with(cx, |w, _| w.sessions[0].clone());
        assert_eq!(label("sessions-badge", cx), None);
        cx.simulate_input("edit");
        cx.simulate_keystrokes("enter");
        wait_until(cx, "needs you", |cx| {
            session.read_with(cx, |s, _| s.model.state == TurnState::NeedsYou)
        });
        cx.run_until_parked();
        assert_eq!(label("sessions-badge", cx).as_deref(), Some("1"));
    }

    /// The rail's foot opens Settings, and the Extensions stage view.
    #[gpui_kit::test]
    fn rail_foot_opens_settings(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx, Settings::default());
        let shown = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, _| w.settings_view().is_some())
        };
        press("topbar-settings", cx);
        assert!(shown(cx));
        cx.simulate_keystrokes("escape");
        assert!(!shown(cx));
        // Extensions is a stage view with its rail item selected, not a settings page.
        press("sidebar-extensions", cx);
        assert!(!shown(cx));
        assert!(workspace.read_with(cx, |w, _| w.extensions_open));
    }

    #[gpui_kit::test]
    fn history_hint_without_default(cx: &mut TestAppContext) {
        let settings = Settings {
            default_agent: None,
            ..Default::default()
        };
        let (_workspace, cx) = open(cx, settings);
        press("seg-history", cx);
        let hint = cx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("history-hint")
        });
        assert!(hint.is_some());
    }

    /// A click on the Sessions tab only shows it; a double click opens a draft.
    #[gpui_kit::test]
    fn double_click_on_sessions_tab_opens_a_draft(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, fake_settings(""));
        press("tab-sessions", cx);
        assert_eq!(workspace.read_with(cx, |w, _| w.drafts.len()), 0);

        cx.update(|window, cx| {
            window.render_frame(cx);
            window.double_click("tab-sessions", cx);
        });
        workspace.read_with(cx, |w, _| {
            assert_eq!(w.drafts.len(), 1);
            assert!(w.sessions.is_empty());
        });
    }

    /// A double click under the open rows opens a draft; one on a History row only opens that row.
    #[gpui_kit::test]
    fn double_click_on_the_empty_panel_opens_a_draft(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, history_settings(1));
        load_history(&workspace, 1, cx);
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.double_click("sessions-blank", cx);
        });
        workspace.read_with(cx, |w, _| {
            assert_eq!(w.drafts.len(), 1);
            assert!(w.sessions.is_empty());
        });

        press("seg-history", cx);
        cx.update(|window, cx| window.double_click(("history", 0usize), cx));
        cx.run_until_parked();
        workspace.read_with(cx, |w, _| {
            assert_eq!(w.sessions.len(), 1, "the row resumed");
            assert_eq!(w.drafts.len(), 1, "and opened no draft");
        });
    }

    #[gpui_kit::test]
    fn draft_row_shows_and_discards(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, fake_settings(""));
        let dialog =
            |cx: &mut VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));
        cx.simulate_keystrokes("secondary-n");
        assert_eq!(label(("draft", 0usize), cx).as_deref(), Some("New session"));

        start_now(&workspace, cx);
        workspace.read_with(cx, |w, _| assert!(w.panes[0].draft().is_none()));
        press(("draft", 0usize), cx);
        workspace.read_with(cx, |w, _| assert!(w.panes[0].draft().is_some()));

        reveal(("draft-close", 0usize), cx);
        press(("draft-close", 0usize), cx);
        workspace.read_with(cx, |w, _| assert!(w.drafts.is_empty()));
        assert!(!dialog(cx));

        cx.simulate_keystrokes("secondary-n");
        cx.simulate_input("x");
        reveal(("draft-close", 0usize), cx);
        press(("draft-close", 0usize), cx);
        cx.update(|window, _| window.find_by_label("Discard this draft?"));
        press("cancel", cx);
        workspace.read_with(cx, |w, _| assert_eq!(w.drafts.len(), 1));

        reveal(("draft-close", 0usize), cx);
        press(("draft-close", 0usize), cx);
        press("confirm", cx);
        workspace.read_with(cx, |w, _| {
            assert!(w.drafts.is_empty());
            assert!(w.panes[0].draft().is_none());
        });
    }

    #[gpui_kit::test]
    fn draft_drags_to_the_right_edge(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx, fake_settings(""));
        cx.simulate_keystrokes("secondary-n secondary-n");
        let from = center_of(("draft", 0usize), cx);
        drag_to_pane(from, 0, 0.9, cx);
        workspace.read_with(cx, |w, _| {
            assert_eq!(w.panes.len(), 2);
            assert_eq!(w.panes[1].draft(), Some(&w.drafts[0]));
            assert_eq!(w.focused_pane, 1);
        });
    }

    #[gpui_kit::test]
    fn session_rows_keep_their_indexes_next_to_drafts(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, fake_settings(""));
        let session = start_now(&workspace, cx);
        cx.simulate_keystrokes("secondary-n");
        let title = session.read_with(cx, |s, _| s.model.shown_title().map(str::to_string));
        assert_eq!(
            label(("open", 0usize), cx),
            Some(title.unwrap_or("New session".into()))
        );
        assert!(label(("draft", 0usize), cx).is_some());
    }

    /// A workspace with `n` sessions open, resumed from the history: "Session 0", "Session 1"…
    pub(crate) fn with_sessions(
        n: usize,
        cx: &mut TestAppContext,
    ) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, history_settings(n));
        for row in load_history(&workspace, n, cx) {
            cx.update(|window, cx| workspace.update(cx, |w, cx| w.resume(&row, false, window, cx)));
        }
        cx.run_until_parked();
        (workspace, cx)
    }

    fn press(id: impl Into<ElementId>, cx: &mut VisualTestContext) {
        let id = id.into();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        });
        cx.run_until_parked();
    }

    /// Picks `item` in the footer's menu.
    fn footer_item(item: &str, cx: &mut VisualTestContext) {
        press("sidebar-more", cx);
        let at = cx.update(|window, cx| {
            window.render_frame(cx);
            let menu: Vec<_> = window.find_all_by_role(gpui_kit::Role::MenuItem);
            let found = window.find_all_by_label(item);
            let inside = |label: &&gpui_kit::test::ElementSnapshot| {
                menu.iter().any(|m| label.path().starts_with(m.path()))
            };
            found
                .iter()
                .find(inside)
                .expect("a menu item")
                .bounds()
                .center()
        });
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    }

    /// Types `text` over what the focused input holds (a rename selects it all), then `key`.
    fn type_name(text: &str, key: &str, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("backspace");
        cx.simulate_input(text);
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }

    pub(crate) fn label(id: impl Into<ElementId>, cx: &mut VisualTestContext) -> Option<String> {
        let id = id.into();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let found = window.try_find(id)?;
            Some(found.label().unwrap_or_default().to_string())
        })
    }

    fn center_of(id: impl Into<ElementId>, cx: &mut VisualTestContext) -> Point<Pixels> {
        let id = id.into();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find(id).bounds().center()
        })
    }

    /// Drags the element `from` onto the element `to`, each event in its own update.
    fn drag(from: impl Into<ElementId>, to: impl Into<ElementId>, cx: &mut VisualTestContext) {
        let (from, to) = (center_of(from, cx), center_of(to, cx));
        let none = Modifiers::none();
        cx.simulate_mouse_move(from, None, none);
        cx.simulate_mouse_down(from, MouseButton::Left, none);
        for at in [from + point(px(8.), px(0.)), to] {
            cx.simulate_mouse_move(at, MouseButton::Left, none);
            cx.update(|window, cx| window.render_frame(cx));
        }
        cx.simulate_mouse_up(to, MouseButton::Left, none);
        cx.run_until_parked();
    }

    fn open_row(ix: usize) -> ElementId {
        ("open", ix).into()
    }

    fn group(ix: usize) -> ElementId {
        ("group", ix).into()
    }

    fn work_area(ix: usize) -> ElementId {
        ("work-area", ix).into()
    }

    fn area(name: &str, panes: &[&Entity<ChatSession>], cx: &mut VisualTestContext) -> WorkArea {
        WorkArea {
            name: name.into(),
            panes: panes
                .iter()
                .map(|s| s.read_with(cx, |s, _| s.id.clone()))
                .collect(),
            ..Default::default()
        }
    }

    fn set_areas(w: &Entity<Workspace>, areas: Vec<WorkArea>, cx: &mut VisualTestContext) {
        w.update(cx, |w, cx| {
            w.work_areas = areas;
            cx.notify()
        });
    }

    fn areas(w: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<WorkArea> {
        w.read_with(cx, |w, _| w.work_areas.clone())
    }

    fn on_screen(w: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<Option<String>> {
        w.read_with(cx, |w, cx| {
            let id = |p: &crate::workspace::Pane| p.session().map(|s| s.read(cx).id.clone());
            w.panes.iter().map(id).collect()
        })
    }

    fn y_of(id: impl Into<ElementId>, cx: &mut VisualTestContext) -> Pixels {
        center_of(id, cx).y
    }

    #[gpui_kit::test]
    fn work_areas_are_created_and_renamed(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(1, cx);
        let before = on_screen(&workspace, cx);
        footer_item("New Work Area", cx);
        let new = WorkArea {
            name: "New work area".into(),
            ..Default::default()
        };
        assert_eq!(areas(&workspace, cx), std::slice::from_ref(&new));
        assert!(workspace.read_with(cx, |w, _| w.renaming.is_some()));
        assert_eq!(workspace.read_with(cx, |w, _| w.shown_area), None);
        assert_eq!(on_screen(&workspace, cx), before);
        type_name("Evolution BB", "enter", cx);
        assert_eq!(label(work_area(0), cx).as_deref(), Some("Evolution BB, 0"));

        menu_item(work_area(0), "Rename work area", cx);
        type_name("", "enter", cx);
        assert_eq!(areas(&workspace, cx)[0].name, "Evolution BB");
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.double_click(work_area(0), cx);
        });
        cx.run_until_parked();
        type_name("Later", "escape", cx);
        assert_eq!(areas(&workspace, cx)[0].name, "Evolution BB");
    }

    #[gpui_kit::test]
    fn rows_drag_onto_a_work_area_and_back(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(3, cx);
        let s = workspace.read_with(cx, |w, _| w.sessions.clone());
        set_areas(&workspace, vec![area("A", &[], cx)], cx);
        let ids = |cx: &mut VisualTestContext, ix: &[usize]| -> Vec<String> {
            ix.iter()
                .map(|&i| s[i].read_with(cx, |s, _| s.id.clone()))
                .collect()
        };
        drag(open_row(0), work_area(0), cx);
        assert_eq!(areas(&workspace, cx)[0].panes, ids(cx, &[0]));
        assert_eq!(label(work_area(0), cx).as_deref(), Some("A, 1"));
        let row = y_of(open_row(0), cx);
        assert!(row > y_of(work_area(0), cx));
        drag(open_row(1), open_row(0), cx);
        assert_eq!(areas(&workspace, cx)[0].panes, ids(cx, &[0, 1]));
        drag(open_row(0), "open-ungrouped", cx);
        assert_eq!(areas(&workspace, cx)[0].panes, ids(cx, &[1]));
        assert_eq!(label("sec-done", cx).as_deref(), Some("Done 2"));
    }

    #[gpui_kit::test]
    fn clicking_a_work_area_shows_it(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(3, cx);
        let s = workspace.read_with(cx, |w, _| w.sessions.clone());
        let id = |cx: &mut VisualTestContext, i: usize| s[i].read_with(cx, |s, _| s.id.clone());
        let (a, b) = (area("A", &[&s[0], &s[1]], cx), area("B", &[&s[2]], cx));
        set_areas(&workspace, vec![a, b], cx);
        press(work_area(0), cx);
        assert_eq!(
            on_screen(&workspace, cx),
            [Some(id(cx, 0)), Some(id(cx, 1))]
        );
        let selected = |i: usize, cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.find(work_area(i)).selected()
            })
        };
        assert_eq!(selected(0, cx), Some(true));
        assert_eq!(selected(1, cx), Some(false));
        // A session's row shows it alone, even in an area; the area's row shows the area.
        press(open_row(2), cx);
        assert_eq!(on_screen(&workspace, cx), [Some(id(cx, 2))]);
        assert_eq!(workspace.read_with(cx, |w, _| w.shown_area), None);
        assert_eq!(selected(0, cx), Some(false));
        press(open_row(0), cx);
        assert_eq!(on_screen(&workspace, cx), [Some(id(cx, 0))]);
        press(work_area(0), cx);
        assert_eq!(
            on_screen(&workspace, cx),
            [Some(id(cx, 0)), Some(id(cx, 1))]
        );
        assert_eq!(selected(0, cx), Some(true));
    }

    #[gpui_kit::test]
    fn a_hidden_work_area_says_who_needs_you(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, fake_settings("--ask-permission"));
        let s0 = start_now(&workspace, cx);
        let s1 = start_now(&workspace, cx);
        let (a, b) = (area("A", &[&s0], cx), area("B", &[&s1], cx));
        set_areas(&workspace, vec![a, b], cx);
        press(work_area(0), cx);
        cx.simulate_input("edit");
        cx.simulate_keystrokes("enter");
        press(work_area(1), cx);
        wait_until(cx, "needs you", |cx| {
            s0.read_with(cx, |s, _| s.model.state == TurnState::NeedsYou)
        });
        assert_eq!(
            label(("work-area-needs", 0usize), cx).as_deref(),
            Some("● 1")
        );
        assert_eq!(label(("work-area-needs", 1usize), cx), None);
        press(work_area(0), cx);
        assert_eq!(label(("work-area-needs", 0usize), cx), None);
    }

    #[gpui_kit::test]
    fn a_work_area_folds_and_deletes(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(3, cx);
        let s = workspace.read_with(cx, |w, _| w.sessions.clone());
        let (a, b) = (area("A", &[&s[0]], cx), area("B", &[&s[1]], cx));
        set_areas(&workspace, vec![a, b.clone()], cx);
        press(("work-area-toggle", 0usize), cx);
        assert!(areas(&workspace, cx)[0].collapsed);
        assert_eq!(label(open_row(0), cx), None);
        press(("work-area-toggle", 0usize), cx);
        assert!(label(open_row(0), cx).is_some());
        press(work_area(1), cx);
        menu_item(work_area(0), "Delete work area", cx);
        assert_eq!(areas(&workspace, cx), [b]);
        assert_eq!(workspace.read_with(cx, |w, _| w.shown_area), Some(0));
        assert_eq!(workspace.read_with(cx, |w, _| w.sessions.len()), 3);
        assert!(label(open_row(0), cx).is_some());
        assert_eq!(
            on_screen(&workspace, cx),
            [Some(s[1].read_with(cx, |s, _| s.id.clone()))]
        );
    }

    #[gpui_kit::test]
    fn filter_finds_sessions_in_work_areas(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(3, cx);
        let s = workspace.read_with(cx, |w, _| w.sessions.clone());
        let a = WorkArea {
            collapsed: true,
            ..area("A", &[&s[0]], cx)
        };
        set_areas(&workspace, vec![a], cx);
        cx.simulate_keystrokes("secondary-k");
        cx.simulate_input("SESSION 0");
        cx.run_until_parked();
        assert!(label(open_row(0), cx).is_some());
        assert!(label(work_area(0), cx).is_some());
        cx.simulate_keystrokes("escape");
        cx.simulate_input("zzz");
        cx.run_until_parked();
        assert_eq!(label(work_area(0), cx), None);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(areas(&workspace, cx)[0].collapsed);
        assert_eq!(label(open_row(0), cx), None);
    }

    /// Each group's name, collapsed state and sessions (its colour left at 0).
    fn groups(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<SessionGroup> {
        let groups = workspace.read_with(cx, |w, _| w.groups.clone());
        groups
            .into_iter()
            .map(|g| SessionGroup { color: 0, ..g })
            .collect()
    }

    fn colors(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<u8> {
        workspace.read_with(cx, |w, _| w.groups.iter().map(|g| g.color).collect())
    }

    fn named(name: &str, sessions: &[&str]) -> SessionGroup {
        SessionGroup {
            name: name.into(),
            collapsed: false,
            sessions: sessions.iter().map(|s| s.to_string()).collect(),
            color: 0,
        }
    }

    /// The user's name for a session shows on its Open row, its pane's header and its Agents
    /// card; Esc keeps the old one, an empty one gives the agent's title back, and a title the
    /// agent sends does not replace it.
    #[gpui_kit::test]
    fn rename_session(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(1, cx);
        let session = workspace.read_with(cx, |w, _| w.sessions[0].clone());
        let name = |cx: &mut VisualTestContext| session.read_with(cx, |s, _| s.model.name.clone());
        assert_eq!(label(open_row(0), cx).as_deref(), Some("Session 0"));

        menu_item(open_row(0), "Rename", cx);
        type_name("Mine", "enter", cx);
        assert_eq!(name(cx).as_deref(), Some("Mine"));
        assert_eq!(label(open_row(0), cx).as_deref(), Some("Mine"));
        let header = cx.update(|window, cx| {
            window.render_frame(cx);
            window.find("topbar-title").label().map(str::to_string)
        });
        assert_eq!(header.as_deref(), Some("Mine"));
        press("tab-agents", cx);
        let card = label(("agent-card", 0usize), cx).unwrap();
        assert!(card.starts_with("Mine"), "{card:?}");
        press("tab-sessions", cx);

        // The agent's title is kept, under the user's name.
        let registry = workspace.read_with(cx, |w, _| w.registry.clone());
        let (agent, id) = session.read_with(cx, |s, _| (s.agent.clone(), s.id.clone()));
        registry.update(cx, |_, cx| {
            cx.emit(RegistryEvent::Session {
                agent,
                session: id,
                event: SessionEvent::Title("From the agent".into()),
            })
        });
        cx.run_until_parked();
        let title = session.read_with(cx, |s, _| s.model.title.clone());
        assert_eq!(title.as_deref(), Some("From the agent"));
        assert_eq!(label(open_row(0), cx).as_deref(), Some("Mine"));

        // A double click renames too; Esc leaves the name as it was.
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.double_click(open_row(0), cx);
        });
        cx.run_until_parked();
        assert!(workspace.read_with(cx, |w, _| w.renaming.is_some()));
        type_name("Other", "escape", cx);
        assert!(workspace.read_with(cx, |w, _| w.renaming.is_none()));
        assert_eq!(name(cx).as_deref(), Some("Mine"));

        menu_item(open_row(0), "Rename", cx);
        type_name("", "enter", cx);
        assert_eq!(name(cx), None);
        assert_eq!(label(open_row(0), cx).as_deref(), Some("From the agent"));
    }

    /// New group, rename, collapse and delete; deleting a group keeps its sessions open.
    #[gpui_kit::test]
    fn groups_are_created_renamed_collapsed_and_deleted(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(2, cx);
        let ids: Vec<String> = workspace.read_with(cx, |w, cx| {
            w.sessions.iter().map(|s| s.read(cx).id.clone()).collect()
        });

        footer_item("New Group", cx);
        assert_eq!(groups(&workspace, cx), [named("New group", &[])]);
        assert!(workspace.read_with(cx, |w, _| w.renaming.is_some()));
        type_name("Review", "enter", cx);
        assert_eq!(groups(&workspace, cx), [named("Review", &[])]);
        assert_eq!(label(group(0), cx).as_deref(), Some("Review, 0"));

        // Renamed from its menu and by a double click; an empty name keeps the old one.
        menu_item(group(0), "Rename group", cx);
        type_name("Later", "enter", cx);
        assert_eq!(groups(&workspace, cx), [named("Later", &[])]);
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.double_click(group(0), cx);
        });
        cx.run_until_parked();
        type_name("", "enter", cx);
        menu_item(group(0), "Rename group", cx);
        type_name("Gone", "escape", cx);
        assert_eq!(groups(&workspace, cx), [named("Later", &[])]);

        // A row keeps its index in a group; collapsed, the group hides it.
        drag(open_row(1), group(0), cx);
        assert_eq!(groups(&workspace, cx), [named("Later", &[&ids[1]])]);
        assert_eq!(label(group(0), cx).as_deref(), Some("Later, 1"));
        assert!(label(open_row(1), cx).is_some());
        press(("group-toggle", 0usize), cx);
        assert!(groups(&workspace, cx)[0].collapsed);
        assert!(label(open_row(1), cx).is_none());
        assert!(label(open_row(0), cx).is_some(), "ungrouped rows stay");
        press(("group-toggle", 0usize), cx);
        assert!(label(open_row(1), cx).is_some());

        menu_item(group(0), "Delete group", cx);
        assert_eq!(groups(&workspace, cx), []);
        assert_eq!(workspace.read_with(cx, |w, _| w.sessions.len()), 2);
        assert!(label(open_row(1), cx).is_some());
    }

    /// A row's menu moves its session into a group, into a new group, and out; rows and group
    /// headers carry no inline rename, fork or delete buttons.
    #[gpui_kit::test]
    fn row_menu_groups_sessions(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(2, cx);
        let ids: Vec<String> = workspace.read_with(cx, |w, cx| {
            w.sessions.iter().map(|s| s.read(cx).id.clone()).collect()
        });
        footer_item("New Group", cx);
        type_name("A", "enter", cx);

        menu_item(open_row(0), "Move to A", cx);
        assert_eq!(groups(&workspace, cx), [named("A", &[&ids[0]])]);
        menu_item(open_row(1), "New group with this session", cx);
        assert!(workspace.read_with(cx, |w, _| w.renaming.is_some()));
        type_name("B", "enter", cx);
        assert_eq!(
            groups(&workspace, cx),
            [named("A", &[&ids[0]]), named("B", &[&ids[1]])]
        );
        menu_item(open_row(0), "Move to B", cx);
        assert_eq!(
            groups(&workspace, cx),
            [named("A", &[]), named("B", &[&ids[1], &ids[0]])]
        );
        menu_item(open_row(0), "Remove from group", cx);
        assert_eq!(
            groups(&workspace, cx),
            [named("A", &[]), named("B", &[&ids[1]])]
        );

        press("seg-history", cx);
        assert!(label(("history", 0usize), cx).is_some());
        assert!(
            label(("history-fork", 0usize), cx).is_none(),
            "Fork is inline"
        );
        press("tab-sessions", cx);
        for id in [
            ElementId::from(("open-rename", 0usize)),
            ("open-fork", 0usize).into(),
            ("group-rename", 0usize).into(),
            ("group-delete", 0usize).into(),
        ] {
            assert!(label(id.clone(), cx).is_none(), "{id:?} is inline");
        }
    }

    /// A row dropped on a group's header joins that group only; dropped on the ungrouped rows,
    /// it leaves. Ending a session takes it out of its group, which stays.
    #[gpui_kit::test]
    fn rows_drag_into_and_out_of_groups(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(2, cx);
        let ids: Vec<String> = workspace.read_with(cx, |w, cx| {
            w.sessions.iter().map(|s| s.read(cx).id.clone()).collect()
        });
        for name in ["A", "B"] {
            footer_item("New Group", cx);
            type_name(name, "enter", cx);
        }

        drag(open_row(0), group(0), cx);
        assert_eq!(
            groups(&workspace, cx),
            [named("A", &[&ids[0]]), named("B", &[])]
        );
        drag(open_row(0), group(1), cx);
        assert_eq!(
            groups(&workspace, cx),
            [named("A", &[]), named("B", &[&ids[0]])]
        );
        drag(open_row(1), group(1), cx);
        drag(open_row(0), "open-ungrouped", cx);
        assert_eq!(
            groups(&workspace, cx),
            [named("A", &[]), named("B", &[&ids[1]])]
        );

        reveal(("open-close", 1usize), cx);
        press(("open-close", 1usize), cx);
        assert_eq!(workspace.read_with(cx, |w, _| w.sessions.len()), 1);
        assert_eq!(groups(&workspace, cx), [named("A", &[]), named("B", &[])]);
    }

    /// An open row dropped on another takes its place (after it from above, before it from
    /// below) and joins its group; the Agents cards follow the order.
    #[gpui_kit::test]
    fn rows_reorder_by_dragging(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(3, cx);
        let ids: Vec<String> = workspace.read_with(cx, |w, cx| {
            w.sessions.iter().map(|s| s.read(cx).id.clone()).collect()
        });
        let order = |cx: &mut VisualTestContext| -> Vec<String> {
            (0..3).map(|ix| label(open_row(ix), cx).unwrap()).collect()
        };

        drag(open_row(0), open_row(2), cx);
        assert_eq!(order(cx), ["Session 1", "Session 2", "Session 0"]);
        press("tab-agents", cx);
        let card = label(("agent-card", 0usize), cx).unwrap();
        assert!(card.starts_with("Session 1"), "{card:?}");
        press("tab-sessions", cx);

        drag(open_row(2), open_row(0), cx);
        assert_eq!(order(cx), ["Session 0", "Session 1", "Session 2"]);

        footer_item("New Group", cx);
        type_name("A", "enter", cx);
        menu_item(open_row(2), "Move to A", cx);
        drag(open_row(0), open_row(2), cx);
        assert_eq!(order(cx), ["Session 1", "Session 2", "Session 0"]);
        assert_eq!(groups(&workspace, cx), [named("A", &[&ids[2], &ids[0]])]);
    }

    /// A session's name and the groups are kept in `state.json` and come back on a relaunch.
    #[gpui_kit::test]
    fn names_and_groups_survive_a_relaunch(cx: &mut TestAppContext, relaunch: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let (workspace, cx) = open_at(cx, fake_settings(""), Some(path.clone()));
        launch(&workspace, cx);
        while question(&workspace, cx).is_some() {
            click("approval-allow", cx);
        }
        start_now(&workspace, cx);

        menu_item(open_row(0), "Rename", cx);
        type_name("Mine", "enter", cx);
        footer_item("New Group", cx);
        type_name("Review", "enter", cx);
        drag(open_row(0), group(0), cx);
        press(("group-toggle", 0usize), cx);

        let review = SessionGroup {
            collapsed: true,
            ..named("Review", &["fake-1"])
        };
        let state = AppState::load(&path);
        assert_eq!(state.open_sessions[0].name.as_deref(), Some("Mine"));
        assert_eq!(state.groups, std::slice::from_ref(&review));

        relaunch.executor().allow_parking();
        let (workspace, cx) = open_at(relaunch, fake_settings(""), Some(path.clone()));
        launch(&workspace, cx);
        assert_eq!(groups(&workspace, cx), std::slice::from_ref(&review));
        let name = workspace.read_with(cx, |w, cx| w.sessions[0].read(cx).model.name.clone());
        assert_eq!(name.as_deref(), Some("Mine"));
        assert_eq!(label(group(0), cx).as_deref(), Some("Review, 1"));
        let state = AppState::load(&path);
        assert_eq!(state.open_sessions[0].name.as_deref(), Some("Mine"));
        assert_eq!(state.groups, std::slice::from_ref(&review));
    }

    /// A row's second line follows the running tool, then says Done; its time shows once the
    /// state first changed.
    #[gpui_kit::test]
    fn rows_say_what_sessions_do(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, fake_settings("--steps 1 --chunk-delay-ms 300"));
        let session = start_now(&workspace, cx);
        assert_eq!(label(("open-age", 0usize), cx), None);
        assert_eq!(label(("open-detail", 0usize), cx).as_deref(), Some("Idle"));
        cx.simulate_input("go");
        cx.simulate_keystrokes("enter");
        let doing = |cx: &mut VisualTestContext| {
            session.read_with(cx, |s, _| s.model.activity().unwrap_or_default())
        };
        wait_until(cx, "the tool", |cx| doing(cx).starts_with("Read"));
        let (detail, doing) = cx.update(|window, cx| {
            window.render_frame(cx);
            let detail = window
                .find(("open-detail", 0usize))
                .label()
                .map(str::to_string);
            (detail.unwrap(), session.read(cx).model.activity().unwrap())
        });
        assert!(detail.starts_with(&doing), "{detail:?} for {doing:?}");
        assert!(label(("open-age", 0usize), cx).is_some());
        wait_until(cx, "the turn's end", |cx| {
            session.read_with(cx, |s, _| s.model.state == TurnState::Idle && s.model.done)
        });
        assert_eq!(
            label(("open-detail", 0usize), cx).as_deref(),
            Some("✓ Done")
        );
    }

    /// A collapsed group counts its sessions that wait for the user; expanded, its rows say it.
    #[gpui_kit::test]
    fn collapsed_group_says_who_needs_you(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, fake_settings("--ask-permission"));
        let session = start_now(&workspace, cx);
        cx.simulate_input("edit");
        cx.simulate_keystrokes("enter");
        wait_until(cx, "needs you", |cx| {
            session.read_with(cx, |s, _| s.model.state == TurnState::NeedsYou)
        });
        let detail = label(("open-detail", 0usize), cx).unwrap();
        assert!(detail.starts_with("Permission: "), "{detail:?}");
        menu_item(open_row(0), "New group with this session", cx);
        type_name("Mine", "enter", cx);
        assert_eq!(label(("group-needs", 0usize), cx), None);
        press(("group-toggle", 0usize), cx);
        assert_eq!(label(("group-needs", 0usize), cx).as_deref(), Some("● 1"));
        press(("group-toggle", 0usize), cx);
        assert_eq!(label(("group-needs", 0usize), cx), None);
    }

    /// The filter narrows Open and History to matching titles and shows matching groups
    /// expanded; Esc clears it and every group is folded as it was. History shares it.
    #[gpui_kit::test]
    fn filter_narrows_open_and_history(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(3, cx);
        for name in ["A", "B"] {
            footer_item("New Group", cx);
            type_name(name, "enter", cx);
        }
        menu_item(open_row(0), "Move to A", cx);
        menu_item(open_row(2), "Move to B", cx);
        press(("group-toggle", 0usize), cx);
        let before = groups(&workspace, cx);
        let open = |cx: &mut VisualTestContext| -> Vec<String> {
            (0..3).filter_map(|ix| label(open_row(ix), cx)).collect()
        };
        let tab = |tab: SidebarTab, cx: &mut VisualTestContext| {
            workspace.update(cx, |w, cx| {
                w.sidebar_tab = tab;
                cx.notify();
            })
        };
        // Switched without a click, so the filter keeps the focus.
        let history = |cx: &mut VisualTestContext| -> Vec<String> {
            tab(SidebarTab::History, cx);
            let rows = (0..3usize)
                .filter_map(|ix| label(("history", ix), cx))
                .collect();
            tab(SidebarTab::Sessions, cx);
            rows
        };
        assert_eq!(open(cx), ["Session 1", "Session 2"]);

        cx.simulate_keystrokes("secondary-k");
        cx.simulate_input("SESSION 0");
        assert_eq!(open(cx), ["Session 0"], "its group shows expanded");
        assert_eq!(history(cx), ["Session 0"]);
        assert_eq!(label(group(1), cx), None, "a group with no match hides");
        assert_eq!(label("sessions-no-match", cx), None);

        cx.simulate_keystrokes("escape");
        assert_eq!(open(cx), ["Session 1", "Session 2"]);
        cx.simulate_input("zzz");
        assert_eq!(open(cx), Vec::<String>::new());
        assert_eq!(history(cx), Vec::<String>::new());
        let none = label("sessions-no-match", cx);
        assert_eq!(none.as_deref(), Some("No sessions match"));

        cx.simulate_keystrokes("escape");
        assert_eq!(groups(&workspace, cx), before);
        assert_eq!(open(cx), ["Session 1", "Session 2"]);
        assert_eq!(history(cx).len(), 3);
        assert_eq!(label("sessions-no-match", cx), None);
    }

    /// While the filter has text, folded Open shows its matches and a group's chevron does
    /// nothing; cleared, each is as folded as before.
    #[gpui_kit::test]
    fn filter_unfolds_sections_without_changing_them(cx: &mut TestAppContext) {
        let (workspace, cx) = with_sessions(2, cx);
        footer_item("New Group", cx);
        type_name("A", "enter", cx);
        menu_item(open_row(1), "Move to A", cx);
        press("sec-areas", cx);
        let state = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, _| {
                (w.folded.contains("areas"), w.groups[0].collapsed)
            })
        };
        assert_eq!(state(cx), (true, false));

        cx.simulate_keystrokes("secondary-k");
        cx.simulate_input("session 1");
        assert_eq!(label(open_row(1), cx).as_deref(), Some("Session 1"));
        press(("group-toggle", 0usize), cx);
        assert_eq!(label(open_row(1), cx).as_deref(), Some("Session 1"));
        assert_eq!(state(cx), (true, false), "nothing written while filtering");

        cx.simulate_keystrokes("escape");
        assert_eq!(label(open_row(1), cx), None);
    }

    /// Dragging an icon onto another puts it there, and a relaunch keeps the order.
    #[gpui_kit::test]
    fn rail_reorders_by_drag_and_survives_a_relaunch(
        cx: &mut TestAppContext,
        relaunch: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let order = ["wai.search", "wai.sessions", "wai.files", "wai.agents"];
        cx.executor().allow_parking();
        let (workspace, cx) = open_at(cx, fake_settings(""), Some(path.clone()));
        drag("tab-search", "tab-sessions", cx);
        assert_eq!(workspace.read_with(cx, |w, _| w.rail_order.clone()), order);
        assert!(center_of("tab-search", cx).y < center_of("tab-sessions", cx).y);

        relaunch.executor().allow_parking();
        let (workspace, cx) = open_at(relaunch, fake_settings(""), Some(path.clone()));
        launch(&workspace, cx);
        while question(&workspace, cx).is_some() {
            click("approval-allow", cx);
        }
        assert_eq!(workspace.read_with(cx, |w, cx| w.rail_keys(cx)), order);
        assert!(center_of("tab-search", cx).y < center_of("tab-sessions", cx).y);
    }

    /// Dragging down puts the icon in the target's place.
    #[gpui_kit::test]
    fn rail_reorders_downward(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx, fake_settings(""));
        drag("tab-sessions", "tab-files", cx);
        assert_eq!(
            workspace.read_with(cx, |w, _| w.rail_order.clone()),
            ["wai.files", "wai.sessions", "wai.search", "wai.agents"]
        );
    }

    /// Open folds, and stays folded on a relaunch, as the groups keep their colours.
    #[gpui_kit::test]
    fn sections_fold_and_survive_a_relaunch(
        cx: &mut TestAppContext,
        relaunch: &mut TestAppContext,
    ) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let (workspace, cx) = open_at(cx, fake_settings(""), Some(path.clone()));
        launch(&workspace, cx);
        while question(&workspace, cx).is_some() {
            click("approval-allow", cx);
        }
        start_now(&workspace, cx);
        for name in ["A", "B"] {
            footer_item("New Group", cx);
            type_name(name, "enter", cx);
        }
        let folded = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, _| w.folded.contains("done"))
        };
        assert!(!folded(&workspace, cx));
        assert!(label(open_row(0), cx).is_some());
        press("sec-done", cx);
        assert!(label(open_row(0), cx).is_none());
        assert!(
            label(group(0), cx).is_some(),
            "groups are their own section"
        );
        assert!(folded(&workspace, cx));
        assert!(AppState::load(&path).folded_sections.contains("done"));

        relaunch.executor().allow_parking();
        let (workspace, cx) = open_at(relaunch, fake_settings(""), Some(path.clone()));
        launch(&workspace, cx);
        assert!(folded(&workspace, cx));
        assert_eq!(colors(&workspace, cx), [0, 1]);
        assert_eq!(
            label(("open-age", 0usize), cx),
            None,
            "a restored session has no time"
        );
    }

    /// Hiding Files in the rail's menu removes its icon, and a relaunch keeps it hidden.
    #[gpui_kit::test]
    fn rail_icons_hide_and_survive_a_relaunch(
        cx: &mut TestAppContext,
        relaunch: &mut TestAppContext,
    ) {
        use crate::workspace::tests::menu_item;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        cx.executor().allow_parking();
        let (_workspace, cx) = open_at(cx, fake_settings(""), Some(path.clone()));
        assert_eq!(label("tab-files", cx).as_deref(), Some("Files"));
        menu_item("rail", "Files", cx);
        assert_eq!(label("tab-files", cx), None);
        assert!(AppState::load(&path).hidden.contains("wai.files"));

        relaunch.executor().allow_parking();
        let (workspace, cx) = open_at(relaunch, fake_settings(""), Some(path.clone()));
        launch(&workspace, cx);
        while question(&workspace, cx).is_some() {
            click("approval-allow", cx);
        }
        assert_eq!(label("tab-files", cx), None);
        menu_item("rail", "Files", cx);
        assert_eq!(label("tab-files", cx).as_deref(), Some("Files"));
    }

    #[gpui_kit::test]
    fn hiding_the_selected_tab_shows_sessions(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx, fake_settings(""));
        click("tab-files", cx);
        assert_eq!(
            workspace.read_with(cx, |w, _| w.sidebar_tab),
            SidebarTab::Files
        );
        workspace.update(cx, |w, cx| w.toggle_hidden("wai.files", cx));
        assert_eq!(
            workspace.read_with(cx, |w, _| w.sidebar_tab),
            SidebarTab::Sessions
        );
    }

    /// A History row spans the panel: a short title's row reaches its right edge, and a title
    /// wider than the panel truncates, leaving Open to the side inside it.
    #[gpui_kit::test]
    fn history_rows_span_the_panel(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx, fake_settings(""));
        workspace.update(cx, |w, cx| {
            let summary = |id: &str, title: String| SessionSummary {
                id: id.into(),
                cwd: w.project.clone(),
                title: Some(title),
                updated_at: Some("2026-11-11T09:30:00Z".into()),
            };
            w.history = vec![
                (
                    w.project.clone(),
                    summary("long", "a very long title ".repeat(20)),
                ),
                (w.project.clone(), summary("short", "Short".into())),
            ];
            cx.notify();
        });
        press("seg-history", cx);
        let sidebar = cx.debug_bounds("sidebar").unwrap();
        reveal(("history-side", 0usize), cx);
        let (side, short) = cx.update(|window, cx| {
            window.render_frame(cx);
            let side = window.find(("history-side", 0usize));
            assert!(side.visible(), "Open to the side is drawn");
            (side.bounds(), window.find(("history", 1usize)).bounds())
        });
        assert!(side.right() <= sidebar.right(), "{side:?} in {sidebar:?}");
        assert!(
            short.right() > sidebar.right() - px(24.),
            "{short:?} in {sidebar:?}"
        );
    }

    /// A long history draws only the rows that fit.
    #[gpui_kit::test]
    fn long_history_draws_only_rows_in_view(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx, fake_settings(""));
        cx.simulate_resize(size(px(1000.), px(600.)));
        workspace.update(cx, |w, cx| {
            let row = |ix: usize| SessionSummary {
                id: format!("h{ix}"),
                cwd: w.project.clone(),
                title: Some(format!("History {ix}")),
                updated_at: None,
            };
            w.history = (0..80).map(|ix| (w.project.clone(), row(ix))).collect();
            cx.notify();
        });
        press("seg-history", cx);
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("history-side", 0usize)).is_some());
            assert!(
                window.try_find(("history-side", 79usize)).is_none(),
                "the last history row is not drawn until scrolled to"
            );
        });
    }

    /// A row's hover buttons stay invisible until the row is hovered, and one reached with Tab
    /// shows: the keyboard never lands on a button it cannot see.
    #[gpui_kit::test]
    fn hover_buttons_show_on_hover_and_keyboard_focus(cx: &mut TestAppContext) {
        let (_workspace, cx) = with_sessions(1, cx);
        let close = ElementId::from(("open-close", 0usize));
        let button = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.find(close.clone())
            })
        };
        assert!(!button(cx).visible(), "hidden until hovered");
        cx.update(|window, cx| window.hover(open_row(0), cx));
        assert!(button(cx).visible(), "shown on hover");
        cx.simulate_mouse_move(point(px(0.), px(0.)), None, Modifiers::none());
        assert!(!button(cx).visible());

        cx.simulate_keystrokes("secondary-k");
        for _ in 0..100 {
            if button(cx).focused() == Some(true) {
                break;
            }
            cx.simulate_keystrokes("tab");
        }
        let focused = button(cx);
        assert_eq!(focused.focused(), Some(true), "Tab reaches End session");
        assert!(focused.visible(), "shown while focused: {focused:?}");
    }

    #[gpui_kit::test]
    fn new_groups_take_the_next_colour(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx, Settings::default());
        for name in ["A", "B", "C"] {
            footer_item("New Group", cx);
            type_name(name, "enter", cx);
        }
        assert_eq!(colors(&workspace, cx), [0, 1, 2]);
    }

    /// Groups saved before swatches all load as colour 0: the first launch spreads them over the
    /// cycle.
    #[gpui_kit::test]
    fn groups_saved_without_colours_take_the_cycle(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let state = AppState {
            groups: vec![named("A", &[]), named("B", &[]), named("C", &[])],
            ..AppState::default()
        };
        state.save(&path).unwrap();
        let (workspace, cx) = open_at(cx, Settings::default(), Some(path));
        launch(&workspace, cx);
        assert_eq!(colors(&workspace, cx), [0, 1, 2]);
    }
}
