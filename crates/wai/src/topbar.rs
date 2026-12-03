//! The top bar: the focused session's title, a capsule with the project, branch and status, and
//! the global actions. On macOS it is the title bar of the main panel; the rail holds the traffic
//! lights.

use std::sync::{Arc, LazyLock};

use gpui_kit::base::Selectable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, Sizable as _, TitleBar, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wai_ext::Bar;
use wai_ext::panel::clamp;

use crate::agents_view::status_label;
use crate::app::{OpenPalette, ToggleAgents, ToggleSidebar, ToggleTerminal};
use crate::appearance::fonts;
use crate::aurora;
use crate::bars::{TOP_ITEMS, drawn, ext_item, hide_entries, hide_menu};
use crate::chat::TurnState;
use crate::chat::elapsed;
use crate::sidebar::{TOP_ROW, draft_title, session_title};
use crate::workspace::{Pane, Workspace, folder_name};

pub(crate) static BRAND: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let png = include_bytes!("../assets/icon/icon.png");
    Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec()))
});

/// The title of the focused pane: its session's, a draft's, else the project's.
fn pane_title(pane: Option<&Pane>, project: &std::path::Path, cx: &App) -> String {
    match pane {
        Some(Pane::Session(session)) => session_title(session.read(cx)).to_string(),
        Some(Pane::Draft(draft)) => draft_title(draft, cx),
        _ => folder_name(project),
    }
}

impl Workspace {
    pub(crate) fn render_top_bar(&self, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
        let needs_you = (self.visible_sessions())
            .filter(|session| *session.read(cx).status() == TurnState::NeedsYou)
            .count();
        let pane = self.panes.get(self.focused_pane);
        let title = pane_title(pane, &self.project, cx);
        let session = pane.and_then(Pane::session).map(|s| s.read(cx));
        let branch = session
            .and_then(|s| s.head.as_ref())
            .and_then(|head| head.branch.clone());
        let state = session.and_then(|s| {
            let said = status_label(s.status(), s.model.done)?;
            let timer = s.turn_started().filter(|_| s.busy());
            Some(match timer {
                Some(at) => format!("{said} {}", elapsed(at.elapsed().as_secs())),
                None => said.to_string(),
            })
        });
        let working = matches!(session.map(|s| s.status()), Some(TurnState::Working));
        let (on, off) = (aurora::boreal(cx), aurora::nevoa_2(cx));
        let status = self
            .shown("wai.status")
            .then_some(state)
            .flatten()
            .map(|text| {
                let dot = div()
                    .flex_none()
                    .size(px(7.))
                    .rounded_full()
                    .bg(if working { on } else { off });
                h_flex()
                    .flex_none()
                    .gap(px(6.))
                    .child(dot)
                    .child(div().flex_none().child(text))
            });
        let items = self.bar_items(Bar::Top, cx);
        let drawn = (items.iter())
            .filter(|i| drawn(i, &self.hidden_items))
            .take(TOP_ITEMS);
        let ext_items: Vec<_> = drawn
            .enumerate()
            .map(|(ix, item)| ext_item(item, true, ("topbar-item", ix), cx))
            .collect();

        let project = h_flex()
            .debug_selector(|| "topbar-project".into())
            .min_w_0()
            .max_w(px(220.))
            .gap(px(6.))
            .child(Icon::new(IconName::Folder).with_size(px(12.)))
            .child(div().min_w_0().truncate().child(folder_name(&self.project)));
        let capsule = aurora::pill(cx)
            .debug_selector(|| "topbar-status".into())
            .min_w_0()
            .overflow_hidden()
            .child(project)
            .children(branch.map(|b| {
                h_flex()
                    .flex_none()
                    .gap(px(6.))
                    .text_color(aurora::nevoa(cx))
                    .child(Icon::new(IconName::ChevronRight).with_size(px(10.)))
                    .child(div().max_w(px(160.)).truncate().child(b))
            }))
            .children(status);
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
                    .min_w_0()
                    .truncate()
                    .text_size(fonts::ui(cx, 15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(aurora::tinta(cx))
                    .child(title),
            );

        let palette = Button::new("topbar-palette")
            .ghost()
            .small()
            .icon(IconName::Search)
            .tooltip("Search and run commands…")
            .accessibility_label("Search and run commands…")
            .on_click(
                cx.listener(|this, _, window, cx| this.open_palette(&OpenPalette, window, cx)),
            );
        let terminal =
            Button::new("topbar-terminal")
                .ghost()
                .small()
                .icon(IconName::SquareTerminal)
                .tooltip("Toggle terminal")
                .accessibility_label("Toggle terminal")
                .selected(self.terminal_visible)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_terminal(&ToggleTerminal, window, cx)
                }));
        // Only while Agents is on the right: shows or hides its panel, with how many need the user.
        let agents =
            self.agents_right.then(|| {
                let label = match needs_you {
                    0 => "Toggle agents".to_string(),
                    1 => "Toggle agents · 1 needs you".to_string(),
                    n => format!("Toggle agents · {n} need you"),
                };
                Button::new("topbar-agents")
                    .ghost()
                    .small()
                    .icon(IconName::PanelRight)
                    .when(needs_you > 0, |el| el.label(needs_you.to_string()))
                    .tooltip(label.clone())
                    .accessibility_label(label)
                    .selected(!self.agents_collapsed)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_agents(&ToggleAgents, window, cx)
                    }))
            });
        let right = h_flex()
            .debug_selector(|| "topbar-actions".into())
            // The title bar moves the window on a press anywhere in it, then a 1 px move, and
            // zooms on a double click; neither may start on a button.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex_1()
            .w_0()
            .min_w(px(160.))
            .justify_end()
            .gap_1()
            .children(ext_items)
            .children(self.templates_menu(cx))
            .children(self.shown("wai.palette").then_some(palette))
            .children(self.shown("wai.terminal").then_some(terminal))
            .children(agents.filter(|_| self.shown("wai.agents-toggle")));
        let mut own = vec![
            ("wai.status", "Agent status"),
            ("wai.palette", "Command palette"),
            ("wai.terminal", "Terminal"),
        ];
        // Listed only while its button can show.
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
            .pr_2()
            .items_center()
            .child(left)
            .child(div().min_w_0().child(capsule))
            .child(right)
            .test_support()
            .context_menu(move |menu, _, _| hide_menu(menu, &entries, &hidden, workspace.clone()));
        if cfg!(target_os = "macos") {
            // The rail owns the traffic lights; this row starts at the main panel's edge.
            TitleBar::new()
                .bg(transparent_black())
                .pl_0()
                .h(px(TOP_ROW))
                .child(bar)
                .into_any_element()
        } else {
            h_flex().h(px(TOP_ROW)).pl_3().child(bar).into_any_element()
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

    /// "New from template", while there are templates (an extension's too).
    fn templates_menu(&self, cx: &Context<Workspace>) -> Option<impl IntoElement + use<>> {
        let templates = self.all_templates(cx);
        if templates.is_empty() {
            return None;
        }
        // One line each.
        let names: Vec<_> = (templates.iter())
            .map(|t| clamp(&t.name, crate::palette::TITLE_CHARS))
            .collect();
        let workspace = cx.entity().downgrade();
        let menu = Button::new("sidebar-templates")
            .ghost()
            .small()
            .icon(IconName::FileText)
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
}
