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
    lines: Vec<SharedString>,
    truncated: bool,
    added: usize,
    removed: usize,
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
            lines,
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
        let lines = self.lines.iter().map(|line| {
            let row = div()
                .px_2()
                .whitespace_nowrap()
                .text_color(aurora::tinta(cx));
            match line.as_bytes().first() {
                Some(b'+') => row.bg(added.alpha(0.16)),
                Some(b'-') => row.bg(removed.alpha(0.14)),
                Some(b'@') => row.text_color(aurora::nevoa(cx)),
                _ => row,
            }
            .child(line.clone())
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
            .px_2()
            .py(px(6.))
            .bg(aurora::vidro(cx))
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
            .border_1()
            .border_color(aurora::borda(cx))
            .bg(campo::recessed(cx))
            .overflow_hidden()
            .child(file)
            .child(
                v_flex()
                    .py_1()
                    .font_family(fonts::chat_code_family(cx))
                    .text_size(fonts::chat_code(cx, 12.))
                    .children(lines),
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

/// The sheet the permission and question cards share: opaque `noite`, hairline, radius 16,
/// a lifted shadow, a `brasa` tile and the `title`.
pub(super) fn frame(title: impl Into<SharedString>, cx: &App) -> Div {
    let tile = div()
        .flex_none()
        .size(px(28.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .bg(aurora::brasa(cx))
        .text_color(aurora::on_boreal(cx))
        .child(Icon::new(IconName::Bell).size(px(16.)));
    let heading = h_flex().gap_3().child(tile).child(
        div()
            .min_w_0()
            .text_size(fonts::chat(cx, 14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(aurora::tinta(cx))
            .child(title.into()),
    );
    v_flex()
        .gap_3()
        .p_4()
        .rounded(px(16.))
        .border_1()
        .border_color(aurora::borda_forte(cx))
        .bg(aurora::noite(cx))
        .shadow(vec![
            BoxShadow::new(px(0.), px(8.), aurora::shadow(cx).alpha(0.18))
                .blur_radius(px(12.))
                .spread_radius(px(-6.)),
        ])
        .child(heading)
}

/// An action: a capsule. Allow Once is the one blue primary; Reject is grey with a red label.
/// `key` is the number that answers it from the prompt box.
fn action(choice: &PermissionChoice, key: Option<usize>, primary: bool, cx: &App) -> Button {
    let reject = matches!(
        choice.kind,
        ChoiceKind::RejectOnce | ChoiceKind::RejectAlways
    );
    // The name is a child, not the label: it is the accessible name only when given as one.
    let button = Button::new(button_id(choice.kind)).accessibility_label(choice.name.clone());
    let button = match (primary, reject) {
        (true, _) => campo::primary(button, cx),
        (false, true) => campo::danger(button, cx),
        (false, false) => campo::button(button, cx),
    };
    let hint = key.map(|n| {
        div()
            .text_size(fonts::ui(cx, 11.))
            .opacity(0.7)
            .child((n + 1).to_string())
    });
    button.rounded_full().child(
        h_flex()
            .gap(px(6.))
            .child(choice.name.clone())
            .children(hint),
    )
}

/// A waiting request: title, one file's diff preview (the `pager` flips between files) and
/// the actions, numbered when `numbered` (the keys 1 to 4 answer them).
pub fn card(
    request: &PermissionRequest,
    diffs: &[DiffView],
    pager: Pager,
    on_choose: OnChoose,
    on_open: &OnOpen,
    numbered: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let allow = (request.options.iter()).position(|c| c.kind == ChoiceKind::AllowOnce);
    let page = pager.page.min(diffs.len().saturating_sub(1));
    let button = |n: usize, c: &PermissionChoice| {
        let on_choose = on_choose.clone();
        let choice = c.clone();
        action(c, numbered.then_some(n), allow == Some(n), cx)
            .on_click(move |_, window, cx| on_choose(&choice, window, cx))
    };
    let of = |kind| {
        request
            .options
            .iter()
            .enumerate()
            .filter(move |(_, c)| c.kind == kind)
    };
    let is_reject_always = |c: &PermissionChoice| c.kind == ChoiceKind::RejectAlways;
    // Reject Always on the left, the rest on the right, the primary last.
    let left = of(ChoiceKind::RejectAlways).map(|(n, c)| button(n, c));
    let right = request
        .options
        .iter()
        .enumerate()
        .filter(|(_, c)| !is_reject_always(c))
        .map(|(n, c)| button(n, c));
    let actions = h_flex()
        .gap_2()
        .child(h_flex().gap_2().children(left))
        .child(div().flex_1())
        .child(h_flex().gap_2().children(right));
    let hint = numbered.then(|| {
        div()
            .text_size(fonts::chat(cx, 12.))
            .text_color(aurora::nevoa(cx))
            .child("Return allows once, Esc rejects, or press a number")
    });
    let total = diffs.len();
    frame(request.title.clone(), cx)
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
        .children(hint)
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
