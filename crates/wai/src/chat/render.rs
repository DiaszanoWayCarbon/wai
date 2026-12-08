//! How a session draws: the header, each row of the message list, the whole view.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::select::SelectState;
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wai_agent::{PermissionChoice, SubagentState, ToolStatus};
use wai_settings::Processing;

use super::agents::state_look;
use super::model::{ChatItem, NoticeKind, ToolItem, TurnState, UsageInfo, show_label};
use super::view::{ChatEvent, ChatSession, Mode};
use super::{permission, question};
use crate::appearance::fonts;
use crate::aurora;
use crate::workspace::{Dragged, DraggedSession};

/// The balloon of a message you sent (`.me`): `vidro`, no border.
/// Chat markdown: its links open through `links::open`, in this session's page.
pub(super) fn markdown(state: &Entity<TextViewState>, cx: &Context<ChatSession>) -> TextView {
    let session = cx.entity_id();
    TextView::new(state)
        .style(fonts::chat_markdown(cx))
        .on_link_click(move |url, _, _, cx| crate::links::open(url.to_string(), Some(session), cx))
}

fn user_bubble(cx: &App) -> Div {
    div()
        .max_w(relative(0.78))
        .px(px(12.))
        .py(px(8.))
        .rounded(px(18.))
        .bg(crate::terminal_view::ground(cx))
        .text_color(aurora::tinta(cx))
}

/// A message waiting in the pinned stack: a dimmed balloon under a muted `caption`, its text
/// clamped to 3 lines, with `remove` to its left.
pub(super) fn pinned_message(
    id: ElementId,
    caption: &'static str,
    text: &str,
    remove: Option<Button>,
    cx: &App,
) -> Stateful<Div> {
    let caption = div()
        .text_size(fonts::chat(cx, 12.))
        .text_color(cx.theme().muted_foreground)
        .child(caption);
    h_flex()
        .id(id)
        .w_full()
        .justify_end()
        .items_center()
        .gap_2()
        .children(remove)
        .child(
            user_bubble(cx)
                .opacity(0.75)
                .child(caption)
                .child(div().line_clamp(3).text_ellipsis().child(text.to_string())),
        )
}

/// `43k`, `1M`, `1.5M`.
pub(crate) fn tokens(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{}k", n / 1_000),
        _ if n.is_multiple_of(1_000_000) => format!("{}M", n / 1_000_000),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

/// `43k / 1M`.
pub(crate) fn usage_label(usage: &UsageInfo) -> String {
    format!("{} / {}", tokens(usage.used), tokens(usage.size))
}

/// `$0.42`: what the conversation has cost.
pub(crate) fn cost_label(usd: f64) -> String {
    format!("${usd:.2}")
}

/// Where a row sits in its turn's card: which segment edges it draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CardEdges {
    pub first: bool,
    pub last: bool,
    /// The "✦ agent" header: once per turn, on its first card row that draws anything.
    pub header: bool,
}

/// The card edges of row `ix`, or `None` when it is not drawn inside a card. A run of
/// consecutive `in_card` rows is one card; rows `shown` says draw nothing do not count.
pub(crate) fn card_edges(
    items: &[ChatItem],
    ix: usize,
    shown: impl Fn(usize) -> bool,
) -> Option<CardEdges> {
    if !items.get(ix)?.in_card() || !shown(ix) {
        return None;
    }
    let before = items[..ix].iter().rev().take_while(|i| i.in_card()).count();
    let after = items[ix..].iter().take_while(|i| i.in_card()).count();
    let run = ix - before..ix + after;
    let first = !run.clone().take(ix - run.start).any(&shown);
    let last = !(ix + 1..run.end).any(&shown);
    let turn = (items[..run.start].iter())
        .rposition(|i| matches!(i, ChatItem::User { .. } | ChatItem::Steered { .. }))
        .map_or(0, |u| u + 1);
    let header = first && !(turn..run.start).any(|j| items[j].in_card() && shown(j));
    Some(CardEdges {
        first,
        last,
        header,
    })
}

/// A turn's segment: flat on the transcript, the top padding on the first row and the bottom
/// on the last.
fn card_segment(edges: CardEdges) -> Div {
    v_flex()
        .w_full()
        .when(edges.first, |el| el.pt(px(4.)))
        .when(edges.last, |el| el.pb(px(4.)))
}

/// `el` as glass (`.msg.claude`): a `vidro` fill and a `borda` border.
pub(super) fn glass(el: Div, cx: &App) -> Div {
    el.border_1()
        .bg(aurora::vidro(cx))
        .border_color(aurora::borda(cx))
}

/// A step's status mark (`.step svg`): 14 px.
fn status_icon(status: ToolStatus, cx: &App) -> Icon {
    let (icon, color) = match status {
        ToolStatus::Pending => (IconName::Ellipsis, aurora::nevoa_2(cx)),
        ToolStatus::InProgress => (IconName::Loader, aurora::nevoa(cx)),
        ToolStatus::Completed => (IconName::Check, aurora::ok(cx)),
        ToolStatus::Failed => (IconName::CircleX, aurora::erro(cx)),
    };
    Icon::new(icon).size(px(14.)).flex_none().text_color(color)
}

/// `title` with its `` `code` `` spans unquoted: the text, then the byte ranges of the code in it.
/// An unclosed backtick stays text.
pub(crate) fn code_ranges(title: &str) -> (String, Vec<std::ops::Range<usize>>) {
    let (mut text, mut ranges) = (String::new(), Vec::new());
    let mut rest = title;
    while let Some(open) = rest.find('`') {
        let Some(len) = rest[open + 1..].find('`') else {
            break;
        };
        text.push_str(&rest[..open]);
        let start = text.len();
        text.push_str(&rest[open + 1..open + 1 + len]);
        ranges.push(start..text.len());
        rest = &rest[open + len + 2..];
    }
    text.push_str(rest);
    (text, ranges)
}

/// A step title as one line of text, its code spans highlighted (`.step code`).
fn step_title(title: &str, cx: &App) -> impl IntoElement + use<> {
    let (text, ranges) = code_ranges(title);
    let style = HighlightStyle {
        color: Some(aurora::tinta_2(cx)),
        background_color: Some(aurora::vidro(cx)),
        ..Default::default()
    };
    let mono = fonts::chat_code_family(cx);
    let overrides: Vec<_> = ranges.iter().map(|r| (r.clone(), mono.clone())).collect();
    div().flex_1().min_w_0().truncate().child(
        StyledText::new(text)
            .with_highlights(ranges.into_iter().map(|r| (r, style)))
            .with_font_family_overrides(overrides),
    )
}

/// A step's line (`.step`): no box, 13 px, muted and `tinta` on hover.
pub(super) fn step_line(cx: &App) -> Div {
    h_flex()
        .gap(px(8.))
        .py(px(3.))
        .text_size(fonts::chat(cx, 13.))
        .font_weight(FontWeight::NORMAL)
        .cursor_pointer()
        .text_color(aurora::tinta_2(cx))
        .hover(|el| el.text_color(aurora::tinta(cx)))
}

/// A closed card's compact line (`.t`): glass, 13 px regular text, muted.
pub(super) fn boxed_line(cx: &App) -> Div {
    h_flex()
        .gap(px(6.))
        .px(px(9.))
        .py(px(5.))
        .rounded(px(8.))
        .border_1()
        .text_size(fonts::chat(cx, 13.))
        .font_weight(FontWeight::NORMAL)
        .cursor_pointer()
        .bg(aurora::vidro(cx))
        .border_color(aurora::borda(cx))
        .text_color(aurora::nevoa(cx))
}

/// The box under a step line (`.out`) that holds its output: recessed, in the code face.
pub(super) fn output_box(cx: &App) -> Div {
    v_flex()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(10.))
        .font_family(fonts::chat_code_family(cx))
        .text_size(fonts::chat(cx, 12.))
        .bg(crate::terminal_view::ground(cx))
        .text_color(aurora::tinta_2(cx))
}

impl ChatSession {
    fn render_header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let title = self
            .model
            .shown_title()
            .unwrap_or("New session")
            .to_string();
        let dragged = DraggedSession {
            title: title.clone().into(),
            source: Dragged::Open(cx.entity()),
        };
        // Only in a split, in flow above the transcript (the mockup's `.pane-head`): the title
        // (the grip that drags the session to another pane), the usage and cost tags, close. A
        // lone pane has none: the toolbar holds the title and the usage, ⌘W closes it.
        let tag = |text: String| {
            div()
                .flex_none()
                .text_size(fonts::ui(cx, 12.))
                .text_color(aurora::nevoa(cx))
                .child(text)
        };
        h_flex()
            .flex_none()
            .h(px(40.))
            .pl(px(16.))
            .pr(px(8.))
            .gap_2()
            .items_center()
            .child(
                div()
                    .id("session-title")
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .cursor_grab()
                    .text_size(fonts::ui(cx, 13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .aria_label(title.clone())
                    .child(title)
                    // R89: the title drags the session to another pane.
                    .on_drag(dragged, DraggedSession::preview)
                    // Registers the id so tests can find and drag it.
                    .test_support(),
            )
            .children(
                self.model
                    .usage
                    .as_ref()
                    .map(|usage| tag(usage_label(usage))),
            )
            .children(
                (self.model.usage.as_ref())
                    .and_then(|usage| usage.cost_usd)
                    .map(cost_label)
                    .map(tag),
            )
            .child(
                Button::new("session-close")
                    .xsmall()
                    .rounded_full()
                    .icon(IconName::Close)
                    .tooltip("Close pane (the session stays open)")
                    .accessibility_label("Close pane")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Hide))),
            )
    }

    /// Whether row `ix` draws anything under the processing mode: Step by step, every row;
    /// Hidden, no step; Grouped, a step only when it heads its run or its group is open.
    pub(super) fn shown(&self, ix: usize) -> bool {
        match &self.model.items[ix] {
            item if item.is_subagent_call() => return false,
            item if !item.is_step() => return true,
            _ => {}
        }
        match self.processing {
            Processing::Steps => true,
            Processing::Hidden => false,
            Processing::Grouped => {
                let run = self.model.run(ix, ChatItem::is_step);
                Some(ix) == self.run_head(&run) || self.open_groups.contains(&run.start)
            }
        }
    }

    /// The row that heads `run` in the grouped mode: its first that is no subagent's call
    /// (those show only in the drawer). The run's `start` stays its key in `open_groups`.
    fn run_head(&self, run: &std::ops::Range<usize>) -> Option<usize> {
        run.clone()
            .find(|&j| !self.model.items[j].is_subagent_call())
    }

    /// Row `ix` as the processing mode shows it; none exactly when `!shown(ix)`. Grouped, a run
    /// of steps is headed by `run_head`.
    fn render_item(&mut self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.shown(ix) {
            return None;
        }
        if !self.model.items[ix].is_step() || self.processing == Processing::Steps {
            return Some(self.render_row(ix, cx));
        }
        let run = self.model.run(ix, ChatItem::is_step);
        let open = self.open_groups.contains(&run.start);
        let row = open.then(|| self.render_row(ix, cx));
        if Some(ix) != self.run_head(&run) {
            return row;
        }
        let head = self.render_group(run, open, cx);
        Some(v_flex().child(head).children(row).into_any_element())
    }

    /// The agent's name above a turn's rows (`.agent-label`): small, semibold.
    fn card_header(&self, ix: usize, cx: &App) -> impl IntoElement + use<> {
        div()
            .id(("reply-head", ix))
            .mb(px(6.))
            .text_size(fonts::chat(cx, 12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(aurora::tinta_2(cx))
            .child(wai_settings::agent_label(&self.agent))
            // Registers the id so tests can find it.
            .test_support()
    }

    /// The head of a run of steps: `3 steps: <each tool's title once>`, with the run's status. A
    /// click unfolds the run into its step lines.
    fn render_group(
        &self,
        run: std::ops::Range<usize>,
        open: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let head = run.start;
        let has = |status: ToolStatus| {
            let mut tools = self.model.items[run.clone()].iter();
            tools.any(|item| {
                matches!(item, ChatItem::Tool(t) if t.subagent.is_none() && t.status == status)
            })
        };
        let status = if has(ToolStatus::Failed) {
            ToolStatus::Failed
        } else if has(ToolStatus::Pending) || has(ToolStatus::InProgress) {
            ToolStatus::InProgress
        } else {
            ToolStatus::Completed
        };
        step_line(cx)
            .id(("group", head))
            .child(status_icon(status, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.model.run_label(run)),
            )
            .child(
                Icon::new(match open {
                    true => IconName::ChevronDown,
                    false => IconName::ChevronRight,
                })
                .size(px(12.))
                .flex_none()
                .text_color(aurora::nevoa_2(cx)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.open_groups.remove(&head) {
                    this.open_groups.insert(head);
                }
                this.remeasure(this.model.run(head, ChatItem::is_step), cx);
                cx.notify();
            }))
            // Registers the id so tests can find and click it.
            .test_support()
    }

    fn render_row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let muted = aurora::nevoa(cx);
        match &self.model.items[ix] {
            // `.me`
            ChatItem::User { text } | ChatItem::Steered { text } => h_flex()
                .w_full()
                .justify_end()
                .child(user_bubble(cx).child(text.clone()))
                .into_any_element(),
            // `.say`, inside its turn's card.
            ChatItem::Agent { .. } => {
                // Read at click time, so a frame copies no text.
                let session = cx.weak_entity();
                let copy = Clipboard::new(("copy-message", ix))
                    .tooltip("Copy message")
                    .accessibility_label("Copy message")
                    .xsmall()
                    .value_fn(move |_, cx| {
                        let text =
                            session.read_with(cx, |this, _| match this.model.items.get(ix) {
                                Some(ChatItem::Agent { text }) => text.clone(),
                                _ => String::new(),
                            });
                        text.unwrap_or_default().into()
                    });
                let text = self.texts.get(&ix).map(|md| {
                    markdown(&md.state, cx).code_block_actions(move |block, _, cx| {
                        h_flex()
                            .gap_1()
                            .children(block.lang().map(|lang| {
                                div()
                                    .text_size(fonts::chat(cx, 12.))
                                    .text_color(muted)
                                    .child(lang.clone())
                            }))
                            .child(
                                Clipboard::new("copy-code")
                                    .value(block.code())
                                    .tooltip("Copy code")
                                    .accessibility_label("Copy code"),
                            )
                    })
                });
                let say = div().flex_1().min_w_0().py(px(4.)).children(text);
                let say = say.text_color(aurora::tinta(cx));
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(say)
                    .child(copy)
                    .into_any_element()
            }
            ChatItem::Thought { .. } => {
                let open = self.open_thoughts.contains(&ix);
                v_flex()
                    .gap_1()
                    .child(
                        step_line(cx)
                            .id(("thought", ix))
                            .child(
                                Icon::new(IconName::Asterisk)
                                    .size(px(14.))
                                    .text_color(aurora::nevoa_2(cx)),
                            )
                            .child("Thought")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.open_thoughts.remove(&ix) {
                                    this.open_thoughts.insert(ix);
                                }
                                this.remeasure(ix..ix + 1, cx);
                                cx.notify();
                            }))
                            // Registers the id so tests can find it.
                            .test_support(),
                    )
                    .when(open, |el| {
                        el.children(self.texts.get(&ix).map(|md| {
                            output_box(cx)
                                .id(("thought-output", ix))
                                .child(markdown(&md.state, cx))
                                // Registers the id so tests can find it.
                                .test_support()
                        }))
                    })
                    .into_any_element()
            }
            ChatItem::Tool(tool) => match self.subagent_card(ix, tool, cx) {
                Some(card) => card,
                None => self.render_tool(ix, tool, cx).into_any_element(),
            },
            ChatItem::Permission { request, answered } => permission::closed(
                ("permission", ix).into(),
                &request.title,
                answered.as_deref().unwrap_or_default(),
                cx,
            )
            // Registers the id so tests can find it.
            .test_support()
            .into_any_element(),
            ChatItem::Question { request, answered } => permission::closed(
                ("question", ix).into(),
                first_line(&request.message),
                answered.as_deref().unwrap_or_default(),
                cx,
            )
            // Registers the id so tests can find it.
            .test_support()
            .into_any_element(),
            ChatItem::Notice { text, kind } => {
                let restart = *kind == NoticeKind::Error
                    && ix + 1 == self.model.items.len()
                    && matches!(self.model.state, TurnState::Error(_));
                // A long notice wraps inside its pill.
                let pill = aurora::pill(cx)
                    .h_auto()
                    .min_h(px(26.))
                    .py_1()
                    .max_w_full()
                    .text_size(fonts::chat(cx, 12.))
                    .child(div().min_w_0().child(text.clone()));
                let pill = match kind {
                    NoticeKind::Info => pill.text_color(aurora::nevoa_2(cx)),
                    NoticeKind::Error => pill
                        .text_color(aurora::erro(cx))
                        .bg(aurora::erro(cx).alpha(0.12))
                        .border_color(aurora::erro(cx).alpha(0.4)),
                };
                h_flex()
                    .w_full()
                    .justify_center()
                    .gap_2()
                    .child(pill)
                    .when(restart, |el| {
                        el.child(Button::new("restart").small().label("Restart").on_click(
                            cx.listener(|this, _, window, cx| this.load(false, window, cx)),
                        ))
                    })
                    .into_any_element()
            }
            ChatItem::Edits { turn, files } => {
                self.render_edits(ix, *turn, files, cx).into_any_element()
            }
        }
    }

    /// One folded line: the call's title and status; a click unfolds its output and diffs. An
    /// edit that reached the disk reads `Edited <file>`, in every processing mode.
    pub(super) fn render_tool(
        &self,
        ix: usize,
        tool: &ToolItem,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let open = self.open_steps.contains(&ix);
        let edit = self.model.items[ix].is_edit();
        let (id, title) = match edit {
            true => {
                let mut files: Vec<String> = Vec::new();
                for diff in &tool.diffs {
                    let path = diff.path.strip_prefix(&self.cwd).unwrap_or(&diff.path);
                    let name = wai_settings::shown(path);
                    if !files.contains(&name) {
                        files.push(name);
                    }
                }
                ("edited", format!("Edited {}", files.join(", ")))
            }
            false => ("step", tool.title.clone()),
        };
        let (output, hidden) = tool.visible_text();
        let on_open = Self::on_open(cx);
        let line = step_line(cx)
            .id((id, ix))
            .child(status_icon(tool.status, cx))
            .children(
                (tool.kind == "subagent" || tool.subagent.is_some()).then(|| {
                    Icon::new(IconName::Bot)
                        .size(px(12.))
                        .flex_none()
                        .text_color(aurora::nevoa_2(cx))
                }),
            )
            .child(step_title(&title, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.open_steps.remove(&ix) {
                    this.open_steps.insert(ix);
                }
                this.remeasure(ix..ix + 1, cx);
                cx.notify();
            }))
            // Registers the id so tests can find and click it.
            .test_support();
        let card = v_flex().id(("tool", ix)).gap_1().child(line).test_support();
        if !open {
            return card;
        }
        card.when(!output.is_empty(), |el| {
            el.child(
                output_box(cx)
                    .id(("step-output", ix))
                    .child(output.to_string())
                    .test_support(),
            )
        })
        .children(hidden.map(|n| {
            match tool.expanded {
                false => Button::new(("show-all", ix))
                    .ghost()
                    .small()
                    .label(show_label(n))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(ChatItem::Tool(tool)) = this.model.items.get_mut(ix) {
                            tool.expanded = true;
                        }
                        this.sync_rows(Some(ix), cx);
                        cx.notify();
                    })),
                // R21: past what "Show all" draws, the whole output opens in the editor.
                true => Button::new(("open-output", ix))
                    .ghost()
                    .small()
                    .label("Open full output in editor")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(ChatItem::Tool(tool)) = this.model.items.get(ix) {
                            let (tool, text) = (tool.id.clone(), tool.text.clone());
                            cx.emit(ChatEvent::OpenOutput { tool, text });
                        }
                    })),
            }
        }))
        .children(
            self.diffs
                .get(&ix)
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(k, d)| d.render(("diff", k).into(), &on_open, None, cx)),
        )
    }

    /// `.sub`: a subagent's card in the transcript, one line; a click opens its drawer. `None`
    /// for any other tool call.
    fn subagent_card(&self, ix: usize, tool: &ToolItem, cx: &Context<Self>) -> Option<AnyElement> {
        if tool.kind != "subagent" {
            return None;
        }
        let sub = self.model.subagents.iter().find(|s| s.id == tool.id)?;
        let (mark, tone, _) = state_look(sub, cx);
        let pill = match sub.state {
            SubagentState::Done | SubagentState::Ended => "Done",
            SubagentState::Running | SubagentState::NeedsYou => "Running",
            SubagentState::Unknown if sub.ended.is_none() => "Running",
            _ => "Failed",
        };
        let violet = aurora::ceu(cx);
        let (kind, task) = match &sub.kind {
            Some(kind) => (kind.as_str(), sub.title.as_str()),
            None => (sub.title.as_str(), ""),
        };
        let id = sub.id.clone();
        let card = h_flex()
            .id(("subagent-card", ix))
            .w_full()
            .items_center()
            .gap_2()
            .px(px(8.))
            .py(px(5.))
            .border_1()
            .rounded(px(9.))
            .text_size(fonts::chat(cx, 12.))
            .cursor_pointer()
            .child(div().text_color(tone).child(mark))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(violet)
                    .child(kind.to_string()),
            )
            .child(div().flex_1().min_w_0().truncate().child(task.to_string()))
            .child(
                div()
                    .flex_none()
                    .text_size(fonts::chat(cx, 11.))
                    .rounded(px(6.))
                    .px(px(6.))
                    .py(px(1.))
                    .border_1()
                    .border_color(tone.alpha(0.33))
                    .bg(tone.alpha(0.08))
                    .text_color(tone)
                    .child(pill),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_drawer(Some(id.clone()), cx);
            }));
        let card = card.bg(aurora::vidro(cx)).border_color(aurora::borda(cx));
        // Registers the id so tests can find and click it.
        Some(card.test_support().into_any_element())
    }

    /// The old mode picker, unless the agent offers `mode` as a config option.
    pub(super) fn legacy_mode_picker(&self) -> Option<&Entity<SelectState<Vec<Mode>>>> {
        self.modes.as_ref().filter(|_| !self.has_mode_option())
    }

    fn has_mode_option(&self) -> bool {
        (self.model.config.iter()).any(|o| o.category == wai_agent::ConfigCategory::Mode)
    }

    /// Follows a mode the agent switched to on its own.
    fn sync_mode_select(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(select), Some(mode)) = (&self.modes, &self.model.current_mode) else {
            return;
        };
        if select.read(cx).selected_value() != Some(mode) {
            select.update(cx, |select, cx| select.set_selected_value(mode, window, cx));
        }
    }
}

/// The first line with non-blank text, trimmed; `""` when there is none.
fn first_line(text: &str) -> &str {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
}

impl ChatSession {
    /// The O1 stack: every waiting card, oldest first, as a glass panel laid over the list's
    /// bottom. `None` when nothing waits.
    fn render_waiting(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.model.waiting.is_empty() && self.queued.is_empty() && self.model.steering.is_empty()
        {
            return None;
        }
        let on_open = Self::on_open(cx);
        let cards = self
            .model
            .waiting
            .iter()
            .enumerate()
            .map(|(k, card)| match card {
                ChatItem::Permission { request, .. } => {
                    let id = request.id;
                    let on_choose =
                        Rc::new(cx.listener(move |this, choice: &PermissionChoice, _, cx| {
                            this.answer(id, choice, cx);
                        }));
                    let diffs = self.card_diffs.get(&id).map_or(&[][..], Vec::as_slice);
                    let page = self.diff_page.get(&id).copied().unwrap_or(0);
                    let view = cx.weak_entity();
                    let on_page: permission::OnPage = Rc::new(move |to, _, cx| {
                        view.update(cx, |this, cx| {
                            this.diff_page.insert(id, to);
                            cx.notify();
                        })
                        .ok();
                    });
                    permission::card(
                        &self.agent,
                        request,
                        diffs,
                        permission::Pager {
                            page,
                            total: diffs.len(),
                            on_page,
                        },
                        on_choose,
                        &on_open,
                        k == 0,
                        cx,
                    )
                    .into_any_element()
                }
                ChatItem::Question { request, .. } => {
                    question::card(request, &mut self.questions, window, cx)
                }
                _ => div().into_any_element(),
            });
        let cards: Vec<_> = cards.collect();
        let len = self.queued.len();
        let queued: Vec<_> = (self.queued.iter().enumerate())
            .map(|(ix, message)| {
                let remove = Button::new(("queued-remove", ix))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip("Back to the prompt box")
                    .accessibility_label("Back to the prompt box")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.queued.len() != len {
                            return;
                        }
                        let message = this.queued.remove(ix);
                        this.take_back(message);
                        cx.notify();
                    }));
                // Registers the id so tests can find it.
                pinned_message(
                    ("queued", ix).into(),
                    "Queued",
                    message.text(),
                    Some(remove),
                    cx,
                )
                .test_support()
            })
            .collect();
        let steering: Vec<_> = (self.model.steering.iter().enumerate())
            .map(|(ix, steer)| {
                pinned_message(("steering", ix).into(), "Sent", &steer.text, None, cx)
                    .test_support()
            })
            .collect();
        let view = cx.entity();
        let height = canvas(
            move |bounds, _, cx| {
                view.update(cx, |this, cx| {
                    // The canvas fills the stack.
                    this.set_waiting_height(bounds.size.height, cx)
                })
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        // The sheets are opaque cards; the stack itself draws nothing.
        let stack = v_flex()
            .id("waiting")
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            // Room inside the scroller for the sheets' shadows.
            .px(px(24.))
            .pt(px(28.))
            .pb(px(8.))
            .max_h(relative(0.8))
            .overflow_y_scroll()
            .occlude()
            .gap_2();
        Some(
            stack
                .child(height)
                .children(cards)
                .children(queued)
                .children(steering)
                .test_support()
                .into_any_element(),
        )
    }
}

impl Render for ChatSession {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_mode_select(window, cx);
        self.sync_pickers(window, cx);
        self.sync_unsent(window, cx);
        self.prune_agents();
        let empty = self.model.items.is_empty() && self.model.state == TurnState::Idle;
        let messages = div()
            .id("transcript")
            .font_family(fonts::chat_family(cx))
            .relative()
            .flex_1()
            .min_h_0()
            .test_support();
        let waiting = self.render_waiting(window, cx);
        if waiting.is_none() && self.waiting_height != px(0.) {
            self.set_waiting_height(px(0.), cx);
        }
        let inset = self.waiting_height + px(16.);
        let messages = match empty {
            true => messages
                .flex()
                .items_center()
                .justify_center()
                .child(aurora::pill(cx).child("No messages yet.")),
            // Rows sit 12 px apart, not the scroller's 32: the scroller's gap goes and each
            // row but the last carries its own, except rows inside a card (only the card's last
            // does). The scroller remeasures the row before an append, whose "last" flips.
            false => messages.child({
                let dim = self.drawer.is_some();
                let scroller = MessageScroller::new(
                    "messages",
                    self.scroller.clone(),
                    cx.processor(|this, ix, _, cx| {
                        let last = ix + 1 == this.model.items.len();
                        let edges = card_edges(&this.model.items, ix, |j| this.shown(j));
                        let row = this.render_item(ix, cx);
                        let row = match (row, edges) {
                            (Some(row), Some(edges)) => Some(
                                card_segment(edges)
                                    .id(("card", ix))
                                    .children(edges.header.then(|| this.card_header(ix, cx)))
                                    .child(row)
                                    .test_support()
                                    .into_any_element(),
                            ),
                            (row, _) => row,
                        };
                        let gap = edges.is_none_or(|e| e.last);
                        div()
                            .when(!last && gap && row.is_some(), |el| el.pb(px(12.)))
                            .children(row)
                    }),
                )
                .with_row_style(StyleRefinement::default().pb_0());
                let scroller = match self.waiting_height > px(0.) {
                    true => scroller
                        .with_list_style(StyleRefinement::default().pb(inset))
                        .with_jump_button_style(StyleRefinement::default().mb(inset)),
                    false => scroller,
                };
                // The transcript dims behind the drawer.
                match dim {
                    true => div()
                        .size_full()
                        .opacity(0.35)
                        .child(scroller)
                        .into_any_element(),
                    false => scroller.into_any_element(),
                }
            }),
        };
        let drawer = self.render_drawer(cx);
        v_flex()
            .key_context("ChatSession")
            .relative()
            .on_action(cx.listener(Self::cancel))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.attach(paths.paths(), window, cx)
            }))
            .size_full()
            .children(self.in_split.then(|| self.render_header(cx)))
            .child(messages.children(drawer).children(waiting))
            .child(self.render_prompt(window, cx))
            .children(self.render_agents(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::first_line;

    #[test]
    fn first_line_skips_blank_lines() {
        assert_eq!(first_line("\n\n  Pick one\nmore"), "Pick one");
        assert_eq!(first_line("Pick"), "Pick");
        assert_eq!(first_line(" \n"), "");
    }

    use wai_agent::ToolStatus;

    use super::{CardEdges, card_edges, code_ranges, cost_label, tokens};
    use crate::chat::model::{ChatItem, ToolItem};

    #[test]
    fn token_counts_are_short() {
        assert_eq!(
            [999, 43_000, 1_000_000, 1_500_000].map(tokens),
            ["999", "43k", "1M", "1.5M"]
        );
    }

    #[test]
    fn cost_reads_in_dollars() {
        assert_eq!(
            [0.0, 0.4237, 12.3].map(cost_label),
            ["$0.00", "$0.42", "$12.30"]
        );
    }

    fn u() -> ChatItem {
        ChatItem::User {
            text: String::new(),
        }
    }
    fn s() -> ChatItem {
        ChatItem::Steered {
            text: String::new(),
        }
    }
    fn a() -> ChatItem {
        ChatItem::Agent {
            text: String::new(),
        }
    }
    fn n() -> ChatItem {
        ChatItem::Notice {
            text: String::new(),
            kind: crate::chat::model::NoticeKind::Info,
        }
    }
    fn t() -> ChatItem {
        let text = String::new;
        ChatItem::Tool(ToolItem {
            id: text(),
            title: text(),
            kind: text(),
            status: ToolStatus::Completed,
            text: text(),
            diffs: Vec::new(),
            locations: Vec::new(),
            first_sight: Vec::new(),
            expanded: false,
            subagent: None,
        })
    }

    #[test]
    fn card_edges_frame_each_run() {
        let all = |_| true;
        let e = |first, last, header| {
            Some(CardEdges {
                first,
                last,
                header,
            })
        };
        let items = [u(), t(), t(), a()];
        assert_eq!(card_edges(&items, 0, all), None);
        assert_eq!(card_edges(&items, 1, all), e(true, false, true));
        assert_eq!(card_edges(&items, 2, all), e(false, false, false));
        assert_eq!(card_edges(&items, 3, all), e(false, true, false));
        let items = [u(), a(), n(), a()];
        assert_eq!(card_edges(&items, 1, all), e(true, true, true));
        assert_eq!(
            card_edges(&items, 3, all),
            e(true, true, false),
            "one header per turn"
        );
        assert_eq!(card_edges(&[a()], 0, all), e(true, true, true));
        assert_eq!(
            card_edges(&[u(), a(), u(), a()], 3, all),
            e(true, true, true)
        );
        assert_eq!(
            card_edges(&[u(), a(), s(), a()], 3, all),
            e(true, true, true)
        );
    }

    #[test]
    fn card_edges_skip_hidden_rows() {
        let shown = |items: &[ChatItem]| {
            let steps: Vec<bool> = (items.iter())
                .map(|i| !matches!(i, ChatItem::Tool(_)))
                .collect();
            move |j: usize| steps[j]
        };
        let alone = Some(CardEdges {
            first: true,
            last: true,
            header: true,
        });
        let items = [u(), t(), t(), a()];
        assert_eq!(card_edges(&items, 1, shown(&items)), None);
        assert_eq!(card_edges(&items, 3, shown(&items)), alone);
        let items = [u(), a(), t()];
        assert_eq!(card_edges(&items, 1, shown(&items)), alone);
        let items = [u(), t(), n(), a()];
        assert_eq!(
            card_edges(&items, 3, shown(&items)).map(|e| e.header),
            Some(true),
            "an invisible card gives no header"
        );
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn code_ranges_split_titles() {
        assert_eq!(
            code_ranges("Read README.md"),
            ("Read README.md".into(), vec![])
        );
        assert_eq!(
            code_ranges("`git status`"),
            ("git status".into(), vec![0..10])
        );
        assert_eq!(
            code_ranges("Run `cargo test` now"),
            ("Run cargo test now".into(), vec![4..14])
        );
        assert_eq!(
            code_ranges("a `b"),
            ("a `b".into(), vec![]),
            "an unclosed backtick stays text"
        );
        assert_eq!(code_ranges(""), (String::new(), vec![]));
    }
}
