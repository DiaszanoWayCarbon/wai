//! "Campo": one look for every control, dark and light. Colors gpui-component paints itself come
//! from the theme (aurora.json); the shapes it cannot express live here.
//! Spec: docs/superpowers/specs/2026-11-16-wai-campo-design.md.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{Dialog, DialogFooter};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wai_ext::panel::{RowTone, Swatch, Tone};

use crate::appearance::colors::Palette;
use crate::appearance::fonts;

/// Height of every clickable control in a row: field, select, button, menu trigger.
pub(crate) const H: f32 = 28.;
/// Control corners.
pub(crate) const RADIUS: f32 = 8.;

/// Inputs, selects and logs sit below the surface.
pub(crate) fn recessed(cx: &App) -> Hsla {
    Palette::global(cx).control_recessed
}
/// Cards, list rows, the default button.
pub(crate) fn glass(cx: &App) -> Hsla {
    Palette::global(cx).control_glass
}
pub(crate) fn glass_hover(cx: &App) -> Hsla {
    Palette::global(cx).control_glass_hover
}
/// A control's border.
pub(crate) fn line(cx: &App) -> Hsla {
    cx.theme().border
}
/// Faint text: table headers, placeholders.
pub(crate) fn dim(cx: &App) -> Hsla {
    Palette::global(cx).control_dim
}
/// The one blue: selection, the active tab, progress.
pub(crate) fn violet(cx: &App) -> Hsla {
    Palette::global(cx).boreal
}

/// The focus halo: 3 px of violet around the control.
pub(crate) fn halo(cx: &App) -> Vec<BoxShadow> {
    let alpha = if cx.theme().is_dark() { 0x33 } else { 0x2e };
    let color = cx.theme().ring.alpha(alpha as f32 / 255.);
    vec![BoxShadow::new(px(0.), px(0.), color).spread_radius(px(3.))]
}

/// A field: 28 px, 8 px corners, recessed, a hairline border; violet with the halo when `focused`.
/// gpui-component's `Input` and `Select` draw their own focus from the theme's `ring`, so pass
/// `false` for them.
pub(crate) fn field<E: Styled>(el: E, focused: bool, cx: &App) -> E {
    let el = el.h(px(H)).rounded(px(8.)).border_1().bg(recessed(cx));
    match focused {
        true => el.border_color(cx.theme().ring).shadow(halo(cx)),
        false => el.border_color(line(cx)),
    }
}

/// A tone's (background, text, border): tinted, the tone as text.
pub(crate) fn tint(tone: Tone, cx: &App) -> (Hsla, Hsla, Hsla) {
    let theme = cx.theme();
    let color = match tone {
        Tone::Neutral => return (glass_hover(cx), theme.muted_foreground, line(cx)),
        tone => tone_color(tone, cx),
    };
    let fill = if theme.is_dark() { 0.15 } else { 0.12 };
    (color.opacity(fill), color, color.opacity(0.38))
}

/// A tone's colour, from the palette roles: `ceu` info, `ok` success, `ambar` warning, `erro`
/// danger. Never `brasa`, which is for what needs the user.
pub(crate) fn tone_color(tone: Tone, cx: &App) -> Hsla {
    let p = Palette::global(cx);
    match tone {
        Tone::Neutral => p.nevoa,
        Tone::Info => p.ceu,
        Tone::Success => p.ok,
        Tone::Warning => p.ambar,
        Tone::Danger => p.erro,
    }
}

/// A table row's tint (API 1.19) as (fill, edge colour): warning, danger and success are the tone
/// roles; added and removed are the diff pair (`ok` and `erro`), a little stronger.
pub(crate) fn row_tone(tone: RowTone, cx: &App) -> (Hsla, Hsla) {
    let (color, fill) = match tone {
        RowTone::Warning => (tone_color(Tone::Warning, cx), 0.10),
        RowTone::Danger => (tone_color(Tone::Danger, cx), 0.10),
        RowTone::Success => (tone_color(Tone::Success, cx), 0.10),
        RowTone::Added => (tone_color(Tone::Success, cx), 0.16),
        RowTone::Removed => (tone_color(Tone::Danger, cx), 0.16),
    };
    (color.opacity(fill), color)
}

/// The colour a `pixels` palette token names.
pub(crate) fn swatch(swatch: Swatch, cx: &App) -> Hsla {
    let p = Palette::global(cx);
    match swatch {
        Swatch::Ink => p.tinta,
        Swatch::Dim => p.nevoa,
        Swatch::Accent => p.boreal,
        Swatch::Signal => p.brasa,
        Swatch::Ok => p.ok,
        Swatch::Warn => p.ambar,
        Swatch::Danger => p.erro,
        Swatch::Info => p.ceu,
        Swatch::Plate(n) => p.plate[usize::from(n).min(5)],
        Swatch::PlateInk => p.plate_ink,
    }
}

/// The default button: glass (the theme's `button.*`), 28 px, 12 px semibold.
pub(crate) fn button(b: Button, cx: &App) -> Button {
    Styled::h(b, px(H))
        .px_3()
        .text_size(fonts::ui(cx, 12.))
        .font_weight(FontWeight::SEMIBOLD)
}

/// The one filled button: cyan.
pub(crate) fn primary(b: Button, cx: &App) -> Button {
    button(b.primary(), cx)
}

/// Grey like the default button, the label red (the theme's `button.danger.*`).
pub(crate) fn danger(b: Button, cx: &App) -> Button {
    button(b.danger(), cx)
}

/// An alert's grey button: the `vidro` fill and no border (the mockup's `.btn` in a dialog).
pub(crate) fn flat(b: Button, cx: &App) -> Button {
    let p = Palette::global(cx);
    b.border_0().bg(p.vidro)
}

/// An icon-only button: a 28 px square.
pub(crate) fn icon(b: Button) -> Button {
    b.ghost().size(px(H))
}

/// The tile over an alert's title (`t-app`): 32 px, `vidro` fill, a `tinta_2` glyph.
pub(crate) fn alert_tile(icon: Lucide, cx: &App) -> Div {
    let p = Palette::global(cx);
    div()
        .flex_none()
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(p.vidro)
        .child(Icon::new(icon).with_size(px(18.)).text_color(p.tinta_2))
}

/// A macOS alert: 300 px, centred, no close button; the tile, the title and the body in the
/// middle. Its buttons go in `alert_actions`.
pub(crate) fn alert(
    dialog: Dialog,
    icon: Lucide,
    title: impl IntoElement,
    body: impl IntoElement,
    cx: &App,
) -> Dialog {
    let p = Palette::global(cx);
    let title = gpui_kit::component::v_flex()
        .w_full()
        .items_center()
        .gap(px(8.))
        .child(alert_tile(icon, cx))
        .child(
            div()
                .text_center()
                .text_size(fonts::ui(cx, 13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        );
    let body = div()
        .w_full()
        .text_center()
        .text_size(fonts::ui(cx, 12.))
        .text_color(p.tinta_2)
        .child(body);
    dialog
        .w(px(300.))
        .centered()
        .close_button(false)
        .rounded(px(16.))
        .shadow_lg()
        .p(px(20.))
        .title(title)
        .child(body)
}

/// An alert's buttons: one column, each as wide as the alert. The default (blue) first, Cancel
/// last.
pub(crate) fn alert_actions(buttons: impl IntoIterator<Item = Button>, cx: &App) -> DialogFooter {
    DialogFooter::new()
        .flex_col()
        .items_stretch()
        .pt(px(8.))
        .children(
            buttons
                .into_iter()
                .map(|b| b.w_full().h(px(32.)).into_any_element()),
        )
        .text_size(fonts::ui(cx, 13.))
}

/// A form sheet: 420 px, the blue tile and the title in a row. Its buttons end the footer, the
/// default one last.
pub(crate) fn sheet(dialog: Dialog, icon: Lucide, title: impl IntoElement, cx: &App) -> Dialog {
    dialog
        .w(px(420.))
        .close_button(false)
        .rounded(px(16.))
        .shadow_lg()
        .p(px(20.))
        .title(sheet_head(icon, title, cx))
}

/// A sheet's heading: the blue tile and the title in a row.
pub(crate) fn sheet_head(icon: Lucide, title: impl IntoElement, cx: &App) -> Div {
    let p = Palette::global(cx);
    gpui_kit::component::h_flex()
        .gap(px(12.))
        .items_center()
        .child(
            div()
                .flex_none()
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(p.boreal)
                .child(Icon::new(icon).with_size(px(18.)).text_color(p.on_boreal)),
        )
        .child(
            div()
                .text_size(fonts::ui(cx, 15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
}

/// Toasts: a tone icon, a semibold title, and the detail under it (`.message`). An action goes
/// at the right (`.action`). Orange is only for a session that needs the user.
pub(crate) mod toast {
    use gpui_kit::assets::IconName as Lucide;
    use gpui_kit::component::Icon;
    use gpui_kit::component::button::Button;
    use gpui_kit::component::notification::Notification;
    use gpui_kit::*;

    use crate::appearance::colors::Palette;

    fn make(icon: Lucide, color: Hsla, title: impl Into<SharedString>) -> Notification {
        Notification::new()
            .icon(Icon::new(icon).text_color(color))
            .title(title)
            .rounded(px(16.))
    }

    /// A button under a toast's text (the mockup's `.acts`) instead of beside it, which keeps a
    /// narrow toast readable. Like `Notification::action`, the toast stays until dismissed.
    pub(crate) trait Below {
        fn below(
            self,
            button: impl Fn(&mut Notification, &mut Window, &mut Context<Notification>) -> Button
            + 'static,
        ) -> Self;
    }

    impl Below for Notification {
        fn below(
            self,
            button: impl Fn(&mut Notification, &mut Window, &mut Context<Notification>) -> Button
            + 'static,
        ) -> Self {
            self.content(move |n, window, cx| {
                div()
                    .pt(px(8.))
                    .child(button(n, window, cx))
                    .into_any_element()
            })
            .autohide(false)
        }
    }

    /// A session needs the user.
    pub(crate) fn needs_you(title: impl Into<SharedString>, cx: &App) -> Notification {
        make(Lucide::CircleAlert, Palette::global(cx).brasa, title)
    }

    /// A warning that waits on nothing.
    pub(crate) fn warn(title: impl Into<SharedString>, cx: &App) -> Notification {
        make(Lucide::TriangleAlert, Palette::global(cx).ambar, title)
    }

    pub(crate) fn fail(title: impl Into<SharedString>, cx: &App) -> Notification {
        make(Lucide::CircleX, Palette::global(cx).erro, title)
    }

    pub(crate) fn done(title: impl Into<SharedString>, cx: &App) -> Notification {
        make(Lucide::CircleCheck, Palette::global(cx).ok, title)
    }

    pub(crate) fn info(title: impl Into<SharedString>, cx: &App) -> Notification {
        make(Lucide::Info, Palette::global(cx).ceu, title)
    }
}

/// An empty or error state, centred in its pane: a 36 px glyph, a title, a line under it and the
/// buttons (the one blue first). Nothing is toned: the words say what happened.
pub(crate) fn empty(
    icon: Lucide,
    title: impl IntoElement,
    body: Option<SharedString>,
    actions: Vec<AnyElement>,
    cx: &App,
) -> Div {
    let p = Palette::global(cx);
    gpui_kit::component::v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .px_6()
        .child(Icon::new(icon).with_size(px(44.)).text_color(p.nevoa))
        .child(
            div()
                .text_size(fonts::ui(cx, 17.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_center()
                .child(title),
        )
        .children(body.map(|body| {
            div()
                .max_w(px(320.))
                .text_size(fonts::ui(cx, 13.))
                .text_color(cx.theme().muted_foreground)
                .text_center()
                .child(body)
        }))
        .when(!actions.is_empty(), |el| {
            el.child(
                gpui_kit::component::h_flex()
                    .gap(px(8.))
                    .pt(px(8.))
                    .children(actions),
            )
        })
}

/// A small sentence-case label: table and section headers, settings groups.
pub(crate) fn label(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(fonts::ui(cx, 11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// A card, as extension panels and settings groups draw it: `noite_2`, a hairline, radius 10.
pub(crate) fn card(cx: &App) -> Div {
    let p = Palette::global(cx);
    div()
        .rounded(px(10.))
        .border_1()
        .border_color(p.borda)
        .bg(p.noite_2)
}

/// A tinted capsule, no border.
pub(crate) fn badge(text: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    let (fill, color, _) = tint(tone, cx);
    div()
        .flex_none()
        .px(px(8.))
        .rounded_full()
        .bg(fill)
        .text_size(fonts::ui(cx, 11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(text.into())
}

/// A badge with an icon before the text: a tone says its state in words and a glyph too.
pub(crate) fn tag(
    icon: Option<Lucide>,
    text: impl Into<SharedString>,
    tone: Tone,
    cx: &App,
) -> Div {
    let (fill, color, _) = tint(tone, cx);
    gpui_kit::component::h_flex()
        .flex_none()
        .h(px(18.))
        .px(px(8.))
        .gap(px(3.))
        .items_center()
        .rounded_full()
        .bg(fill)
        .text_size(fonts::ui(cx, 11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .children(icon.map(|i| Icon::new(i).with_size(px(11.))))
        .child(text.into())
}

/// A status line: an icon that means something (check, alert, cross, a dashed circle for "not
/// run", a spinner while `busy`) and the words. Only the icon is toned: there is no yellow text
/// colour, and the words say the state on their own.
pub(crate) fn status(tone: Tone, busy: bool, text: impl Into<SharedString>, cx: &App) -> Div {
    let p = Palette::global(cx);
    let mark = match (busy, tone) {
        (true, _) => Spinner::new().xsmall().color(p.nevoa).into_any_element(),
        (_, tone) => {
            let (icon, color) = match tone {
                Tone::Success => (Lucide::CircleCheck, p.ok),
                Tone::Warning => (Lucide::CircleAlert, p.ambar),
                Tone::Danger => (Lucide::CircleX, p.erro),
                _ => (Lucide::CircleDashed, p.nevoa),
            };
            Icon::new(icon)
                .with_size(px(13.))
                .text_color(color)
                .into_any_element()
        }
    };
    gpui_kit::component::h_flex()
        .gap_1()
        .items_center()
        .text_size(fonts::ui(cx, 12.))
        .text_color(p.tinta_2)
        .child(div().flex_none().child(mark))
        .child(text.into())
}

/// The colour of a settings icon tile: the state colours, then the five tile keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tile {
    Blue,
    Orange,
    Green,
    Grey,
    Purple,
    Teal,
    Pink,
    Indigo,
}

impl Tile {
    pub(crate) fn color(self, cx: &App) -> Hsla {
        let p = Palette::global(cx);
        match self {
            Tile::Blue => p.boreal,
            Tile::Orange => p.brasa,
            Tile::Green => p.ok,
            Tile::Grey => p.tile_grey,
            Tile::Purple => p.tile_purple,
            Tile::Teal => p.tile_teal,
            Tile::Pink => p.tile_pink,
            Tile::Indigo => p.tile_indigo,
        }
    }
}

/// A 24 px rounded square in `kind`'s colour with a white (dark: dark) glyph: a settings
/// category. The glyph uses `noite`, the ground colour, which contrasts with the tile in both
/// themes.
pub(crate) fn tile(kind: Tile, icon: Lucide, cx: &App) -> Div {
    div()
        .flex_none()
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(kind.color(cx))
        .child(
            Icon::new(icon)
                .with_size(px(14.))
                .text_color(Palette::global(cx).noite),
        )
}

/// `text` with each match of `query` (case-insensitive) marked: the accent at 22%.
pub(crate) fn marked(text: &str, query: &str, cx: &App) -> StyledText {
    let style = HighlightStyle {
        background_color: Some(Palette::global(cx).boreal.opacity(0.22)),
        ..Default::default()
    };
    StyledText::new(text.to_string()).with_highlights(matches(text, query).map(|r| (r, style)))
}

/// Byte ranges of `text` that equal `query` ignoring case. Only for text whose lowercase form
/// keeps its byte offsets (ASCII, or the same length), else nothing is marked.
pub(crate) fn matches(text: &str, query: &str) -> impl Iterator<Item = std::ops::Range<usize>> {
    let (lower, query) = (text.to_lowercase(), query.trim().to_lowercase());
    let ok = lower.len() == text.len() && !query.is_empty();
    let found: Vec<_> = match ok {
        true => lower
            .match_indices(&query)
            .map(|(i, m)| i..i + m.len())
            .collect(),
        false => Vec::new(),
    };
    found.into_iter()
}

/// A segmented control: a `vidro_forte` track of capsules, the chosen one `noite` with a
/// hairline. `options` are (id, label, selected); the caller adds the click handlers.
pub(crate) fn segmented<const N: usize, L: Into<SharedString>>(
    options: [(&'static str, L, bool); N],
    on_pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    segment_track(options, on_pick, false, cx)
}

/// `segmented`, as wide as its container, the capsules sharing it.
pub(crate) fn segmented_fill<const N: usize, L: Into<SharedString>>(
    options: [(&'static str, L, bool); N],
    on_pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    segment_track(options, on_pick, true, cx)
}

fn segment_track<const N: usize, L: Into<SharedString>>(
    options: [(&'static str, L, bool); N],
    on_pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    fill: bool,
    cx: &App,
) -> Div {
    let p = Palette::global(cx);
    let (track, chosen, line, ink, muted) = (p.vidro, p.noite, p.borda_forte, p.tinta, p.nevoa);
    let hover = cx.theme().list_hover;
    gpui_kit::component::h_flex()
        .when(fill, |el| el.w_full())
        .when(!fill, |el| el.flex_none())
        .p(px(2.))
        .gap(px(2.))
        .rounded_full()
        .bg(track)
        .children(
            options
                .into_iter()
                .enumerate()
                .map(|(ix, (id, label, on))| {
                    let on_pick = on_pick.clone();
                    let label: SharedString = label.into();
                    div()
                        .id(id)
                        .h(px(H - 6.))
                        .px_3()
                        .flex()
                        .items_center()
                        .when(fill, |el| el.flex_1().justify_center())
                        .rounded_full()
                        .cursor_pointer()
                        .text_size(fonts::ui(cx, 12.))
                        .aria_label(label.clone())
                        .test_support()
                        .map(|el| match on {
                            true => el
                                .bg(chosen)
                                .border_1()
                                .border_color(line)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink),
                            false => el
                                .text_color(muted)
                                .hover(move |el| el.bg(hover).text_color(ink)),
                        })
                        .child(label)
                        .on_click(move |_, window, cx| on_pick(ix, window, cx))
                }),
        )
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use wai_ext::panel::Tone;

    use crate::app;
    use crate::aurora::{erro, hex};

    #[test]
    fn matches_ignore_case_and_find_every_hit() {
        let hits: Vec<_> = super::matches("Fonts and fonts", " FONT").collect();
        assert_eq!(hits, [0..4, 10..14]);
        assert_eq!(super::matches("abc", "").count(), 0);
    }

    #[gpui_kit::test]
    fn tint_mixes_the_tone(cx: &mut TestAppContext) {
        cx.update(|cx| {
            app::init(&Default::default(), cx);
            let (fill, text, border) = super::tint(Tone::Danger, cx);
            assert_eq!(hex(text), hex(erro(cx)));
            assert!((fill.a - 0.15).abs() < 0.01);
            assert!((border.a - 0.38).abs() < 0.01);
        });
    }
}
