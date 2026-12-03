//! The permission card and the unified diffs it shares with tool rows and the Edits block.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wai_agent::{ChoiceKind, FileDiff, PermissionChoice, PermissionRequest};

use super::edits::{DiffLine, bounded_diff};
use super::render::boxed_line;
use crate::appearance::fonts;
use crate::aurora;
use crate::campo;

/// What a choice button calls.
pub type OnChoose = Rc<dyn Fn(&PermissionChoice, &mut Window, &mut App)>;
/// Opens a file (as the agent named it) at a 1-based line.
pub type OnOpen = Rc<dyn Fn(&(PathBuf, u32), &mut Window, &mut App)>;

/// What a pager arrow calls with the new page.
pub type OnPage = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// The "N of M" pager of a sheet with several files: the page shown and what a click on an
/// arrow calls with the new page.
pub struct Pager {
    pub page: usize,
    pub total: usize,
    pub on_page: OnPage,
}

/// A file's unified diff, computed once when its row changes.
pub struct DiffView {
    /// The file and the line its first change is on.
    at: (PathBuf, u32),
    label: SharedString,
    rows: Vec<DiffRow>,
    truncated: bool,
    added: usize,
    removed: usize,
}

/// A row of the shown diff: the hunk headers become gaps, each line gets its number.
enum DiffRow {
    /// Lines of the file are skipped here.
    Gap,
    Line {
        /// The old line number of a removal, else the new one.
        number: usize,
        sign: char,
        text: SharedString,
    },
}

/// `@@ -a,b +c,d @@` as `(a, c)`.
fn hunk_start(header: &str) -> Option<(usize, usize)> {
    let mut parts = header.split_whitespace().skip(1);
    let start = |part: Option<&str>, sign: char| {
        let n = part?.strip_prefix(sign)?;
        n.split(',').next()?.parse().ok()
    };
    Some((start(parts.next(), '-')?, start(parts.next(), '+')?))
}

fn diff_rows(lines: &[SharedString]) -> Vec<DiffRow> {
    let (mut old, mut new) = (1, 1);
    let mut rows = Vec::new();
    for line in lines {
        if let Some((o, n)) = line.starts_with("@@").then(|| hunk_start(line)).flatten() {
            (old, new) = (o.max(1), n.max(1));
            if !rows.is_empty() {
                rows.push(DiffRow::Gap);
            }
            continue;
        }
        let mut chars = line.chars();
        let sign = chars.next().unwrap_or(' ');
        let text: SharedString = chars.as_str().to_string().into();
        let number = match sign {
            '-' => {
                old += 1;
                old - 1
            }
            '+' => {
                new += 1;
                new - 1
            }
            _ => {
                old += 1;
                new += 1;
                new - 1
            }
        };
        rows.push(DiffRow::Line { number, sign, text });
    }
    rows
}

impl DiffView {
    /// The path shows relative to `cwd`, the session's folder, when it is inside; `line` is
    /// where Open puts the caret.
    pub fn new(diff: &FileDiff, cwd: &Path, line: u32) -> Self {
        let old = diff.old_text.as_deref().unwrap_or("");
        let mut truncated = false;
        let lines: Vec<SharedString> = bounded_diff(old, &diff.new_text)
            .into_iter()
            .filter_map(|line| match line {
                DiffLine::Text(text) => Some(text.into()),
                DiffLine::Truncated => {
                    truncated = true;
                    None
                }
            })
            .collect();
        let count = |sign: u8| {
            lines
                .iter()
                .filter(|l: &&SharedString| l.as_bytes().first() == Some(&sign))
                .count()
        };
        let (added, removed) = (count(b'+'), count(b'-'));
        Self {
            added,
            removed,
            at: (diff.path.clone(), line),
            label: wai_settings::shown(diff.path.strip_prefix(cwd).unwrap_or(&diff.path)).into(),
            rows: diff_rows(&lines),
            truncated,
        }
    }

    /// `id` sets this diff apart from its siblings; its path and "Open file to see all" open the
    /// file at the first change. `pager` adds "N of M" arrows to the file row.
    pub fn render(
        &self,
        id: ElementId,
        on_open: &OnOpen,
        pager: Option<Pager>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let (added, removed) = (aurora::ok(cx), aurora::erro(cx));
        let rows = self.rows.iter().map(|row| match row {
            DiffRow::Gap => div()
                .h(px(20.))
                .pl(px(44.))
                .text_color(aurora::nevoa(cx))
                .child("⋯"),
            DiffRow::Line { number, sign, text } => {
                let (tint, ink) = match sign {
                    '+' => (Some(added.alpha(0.16)), added),
                    '-' => (Some(removed.alpha(0.14)), removed),
                    _ => (None, aurora::tinta_2(cx)),
                };
                let sign_ink = if tint.is_some() {
                    ink
                } else {
                    aurora::nevoa(cx)
                };
                h_flex()
                    .h(px(20.))
                    .whitespace_nowrap()
                    .when_some(tint, |el, tint| el.bg(tint))
                    .child(
                        div()
                            .w(px(44.))
                            .flex_none()
                            .pr_2()
                            .text_right()
                            .text_color(aurora::nevoa(cx))
                            .child(number.to_string()),
                    )
                    .child(
                        div()
                            .w(px(18.))
                            .flex_none()
                            .text_color(sign_ink)
                            .child(sign.to_string()),
                    )
                    .child(div().text_color(ink).child(text.clone()))
            }
        });
        let link = |id: &'static str| {
            let (on_open, at) = (on_open.clone(), self.at.clone());
            div()
                .id(id)
                .cursor_pointer()
                .on_click(move |_, window, cx| on_open(&at, window, cx))
        };
        let arrow = |id: &'static str, icon: IconName, to: Option<usize>, pager: &Pager| {
            let on_page = pager.on_page.clone();
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon)
                .disabled(to.is_none())
                .accessibility_label(id)
                .on_click(move |_, window, cx| {
                    if let Some(to) = to {
                        on_page(to, window, cx)
                    }
                })
        };
        let pager = pager.map(|p| {
            let prev = p.page.checked_sub(1);
            let next = (p.page + 1 < p.total).then_some(p.page + 1);
            h_flex()
                .flex_none()
                .gap_1()
                .text_color(aurora::nevoa(cx))
                .child(arrow("diff-prev", IconName::ChevronLeft, prev, &p))
                .child(format!("{} of {}", p.page + 1, p.total))
                .child(arrow("diff-next", IconName::ChevronRight, next, &p))
        });
        let file = h_flex()
            .gap_2()
            .pl_3()
            .pr_1()
            .py_1()
            .border_b_1()
            .border_color(aurora::borda(cx))
            .text_size(fonts::chat_code(cx, 12.))
            .font_family(fonts::chat_code_family(cx))
            .child(
                link("diff-path")
                    .min_w_0()
                    .truncate()
                    .text_color(aurora::tinta(cx))
                    .child(self.label.clone()),
            )
            .child(div().text_color(added).child(format!("+{}", self.added)))
            .child(
                div()
                    .text_color(removed)
                    .child(format!("-{}", self.removed)),
            )
            .child(div().flex_1())
            .children(pager);
        v_flex()
            .id(id)
            .rounded(px(10.))
            .bg(crate::terminal_view::ground(cx))
            .overflow_hidden()
            .child(file)
            .child(
                v_flex()
                    .pb_1()
                    .font_family(fonts::chat_code_family(cx))
                    .text_size(fonts::chat_code(cx, 12.))
                    .children(rows),
            )
            .when(self.truncated, |el| {
                el.child(
                    link("diff-open-all")
                        .px_2()
                        .py_1()
                        .text_size(fonts::chat(cx, 12.))
                        .text_color(aurora::ceu(cx))
                        .child("Open file to see all"),
                )
            })
    }
}

/// The element id of a choice's button, e.g. `perm-allow_once`.
fn button_id(kind: ChoiceKind) -> &'static str {
    match kind {
        ChoiceKind::AllowOnce => "perm-allow_once",
        ChoiceKind::AllowAlways => "perm-allow_always",
        ChoiceKind::RejectOnce => "perm-reject_once",
        ChoiceKind::RejectAlways => "perm-reject_always",
    }
}

/// The sheet the permission and question cards share (`.sheet`): `noite_2`, radius 16, the
/// sheet shadow, a 32 px `brasa` tile with `icon`, the `title` and an optional `subtitle`.
pub(super) fn frame(
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    icon: Icon,
    cx: &App,
) -> Div {
    let tile = div()
        .flex_none()
        .size(px(32.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .bg(aurora::brasa(cx))
        .text_color(aurora::on_boreal(cx))
        .child(icon.size(px(18.)));
    let heading = h_flex().gap_3().items_start().child(tile).child(
        v_flex()
            .min_w_0()
            .gap(px(2.))
            .child(
                div()
                    .text_size(fonts::chat(cx, 13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(aurora::tinta(cx))
                    .child(title.into()),
            )
            .children(subtitle.map(|text| {
                div()
                    .text_size(fonts::chat(cx, 13.))
                    .text_color(aurora::tinta_2(cx))
                    .child(text)
            })),
    );
    let ink = aurora::tinta(cx);
    v_flex()
        .gap_3()
        .p_4()
        .rounded(px(16.))
        .bg(aurora::noite_2(cx))
        .shadow(vec![
            BoxShadow::new(px(0.), px(0.), ink.alpha(0.14)).spread_radius(px(0.5)),
            BoxShadow::new(px(0.), px(12.), aurora::shadow(cx).alpha(0.3)).blur_radius(px(40.)),
        ])
        .child(heading)
}

/// An action: a capsule, grey; Allow Once is the one blue default. The label is the agent's.
fn action(choice: &PermissionChoice, primary: bool, cx: &App) -> Button {
    // The name is a child, not the label: it is the accessible name only when given as one.
    let button = Button::new(button_id(choice.kind)).accessibility_label(choice.name.clone());
    let button = match primary {
        true => campo::primary(button, cx),
        false => campo::button(button, cx),
    };
    button.rounded_full().child(choice.name.clone())
}

/// A waiting request: title, one file's diff preview (the `pager` flips between files) and the
/// actions. A request with diffs reads "{agent} wants to edit N files" over the agent's own
/// title; the keys 1 to 4 answer the options in order when `keys` (the top card).
#[allow(clippy::too_many_arguments)]
pub fn card(
    agent: &str,
    request: &PermissionRequest,
    diffs: &[DiffView],
    pager: Pager,
    on_choose: OnChoose,
    on_open: &OnOpen,
    keys: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let allow = (request.options.iter()).position(|c| c.kind == ChoiceKind::AllowOnce);
    let page = pager.page.min(diffs.len().saturating_sub(1));
    let button = |n: usize, c: &PermissionChoice| {
        let on_choose = on_choose.clone();
        let choice = c.clone();
        action(c, allow == Some(n), cx)
            .on_click(move |_, window, cx| on_choose(&choice, window, cx))
    };
    // Reject Always on the left; the rest on the right as Reject, Allow Always, Allow Once.
    let rank = |kind| match kind {
        ChoiceKind::RejectOnce => 0,
        ChoiceKind::AllowAlways => 1,
        ChoiceKind::AllowOnce => 2,
        ChoiceKind::RejectAlways => 3,
    };
    let left = (request.options.iter().enumerate())
        .filter(|(_, c)| c.kind == ChoiceKind::RejectAlways)
        .map(|(n, c)| button(n, c));
    let mut rest: Vec<_> = (request.options.iter().enumerate())
        .filter(|(_, c)| c.kind != ChoiceKind::RejectAlways)
        .collect();
    rest.sort_by_key(|(_, c)| rank(c.kind));
    let right = rest.into_iter().map(|(n, c)| button(n, c));
    let hint = div()
        .flex_1()
        .min_w_0()
        .truncate()
        .px_1()
        .text_size(fonts::chat(cx, 12.))
        .text_color(aurora::nevoa(cx))
        .child(match keys {
            true => "Return allows once, Esc rejects, 1-4 answer",
            false => "",
        });
    let actions = h_flex()
        .gap_2()
        .child(h_flex().gap_2().children(left))
        .child(hint)
        .child(h_flex().gap_2().children(right));
    let total = diffs.len();
    let (title, subtitle) = match total {
        0 => (request.title.clone(), None),
        n => {
            let files = if n == 1 { "file" } else { "files" };
            (
                format!(
                    "{} wants to edit {n} {files}",
                    wai_settings::agent_label(agent)
                ),
                Some(request.title.clone().into()),
            )
        }
    };
    let icon = match total {
        0 => Icon::new(IconName::Bell),
        _ => Icon::new(gpui_kit::assets::IconName::FilePen),
    };
    frame(title, subtitle, icon, cx)
        .id(("waiting-permission", request.id))
        .children(diffs.get(page).map(|diff| {
            let pager = (total > 1).then_some(Pager {
                page,
                total,
                on_page: pager.on_page,
            });
            diff.render(("diff", page).into(), on_open, pager, cx)
        }))
        .child(actions)
}

/// A closed card in the list: its title, then the answer.
pub fn closed(id: ElementId, title: &str, answer: &str, cx: &App) -> Stateful<Div> {
    boxed_line(cx)
        .id(id)
        .cursor_default()
        .child(div().flex_1().min_w_0().truncate().child(title.to_string()))
        .child(
            div()
                .flex_none()
                .text_color(aurora::tinta(cx))
                .child(answer.to_string()),
        )
}
