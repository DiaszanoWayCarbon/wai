//! The "wai Aurora" look: its palette roles, its gpui-component themes (dark and "wai Aurora
//! Light") and the shared card, chip and button helpers.
//! The design system and the rules for new UI: docs/design-system.md.

use std::rc::Rc;

use crate::appearance::colors::Palette;
use crate::appearance::fonts;
use gpui_kit::base::{ResizeHandleRenderer, ResizeHandleState};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Axis, Bounds, ContentMask, Corners, Div, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, StyleRefinement, Styled, canvas, div, point, px, size,
};

/// Window background.
pub(crate) fn noite(cx: &App) -> Hsla {
    Palette::global(cx).noite
}
/// Popovers, dialogs, menus.
#[allow(dead_code)] // the popover role, kept for the palette
pub(crate) fn noite_2(cx: &App) -> Hsla {
    Palette::global(cx).noite_2
}
/// Primary, focus ring, "working", send.
pub(crate) fn boreal(cx: &App) -> Hsla {
    Palette::global(cx).boreal
}
/// Info, links.
pub(crate) fn ceu(cx: &App) -> Hsla {
    Palette::global(cx).ceu
}
/// Agent header star, eyebrows, numbered badges.
pub(crate) fn brasa(cx: &App) -> Hsla {
    Palette::global(cx).brasa
}
/// Warning.
pub(crate) fn ambar(cx: &App) -> Hsla {
    Palette::global(cx).ambar
}
/// Yellow text on a warning fill.
pub(crate) fn ambar_text(cx: &App) -> Hsla {
    Palette::global(cx).ambar_text
}
pub(crate) fn erro(cx: &App) -> Hsla {
    Palette::global(cx).erro
}
/// Text.
pub(crate) fn tinta(cx: &App) -> Hsla {
    Palette::global(cx).tinta
}
/// Secondary text.
pub(crate) fn tinta_2(cx: &App) -> Hsla {
    Palette::global(cx).tinta_2
}
/// Muted text.
pub(crate) fn nevoa(cx: &App) -> Hsla {
    Palette::global(cx).nevoa
}
/// Faint text.
pub(crate) fn nevoa_2(cx: &App) -> Hsla {
    Palette::global(cx).nevoa_2
}
/// A step that finished.
pub(crate) fn ok(cx: &App) -> Hsla {
    Palette::global(cx).ok
}
/// Hover, chips, inputs.
pub(crate) fn vidro(cx: &App) -> Hsla {
    Palette::global(cx).vidro
}
pub(crate) fn vidro_forte(cx: &App) -> Hsla {
    Palette::global(cx).vidro_forte
}
pub(crate) fn borda(cx: &App) -> Hsla {
    Palette::global(cx).borda
}
pub(crate) fn borda_forte(cx: &App) -> Hsla {
    Palette::global(cx).borda_forte
}
/// Text on a filled `boreal` button.
pub(crate) fn on_boreal(cx: &App) -> Hsla {
    Palette::global(cx).on_boreal
}
/// The numbered badge's text, a light `brasa`.
pub(crate) fn brasa_text(cx: &App) -> Hsla {
    Palette::global(cx).brasa_text
}
/// Settings tiles with no state colour (also the 1st and 4th group swatch).
pub(crate) fn tile_indigo(cx: &App) -> Hsla {
    Palette::global(cx).tile_indigo
}
pub(crate) fn tile_pink(cx: &App) -> Hsla {
    Palette::global(cx).tile_pink
}

/// A glass panel's border and the lit line along its top edge (`.glass`: `shadow-panel`'s
/// hairline and the inset rim): the border softened, the rim a 1 px line inside the corners.
pub(crate) fn glass_edge(card: Div, cx: &App) -> Div {
    let theme = cx.theme();
    card.relative()
        .border_color(theme.border.opacity(0.6))
        .child(
            div()
                .absolute()
                .top_0()
                .left(px(14.))
                .right(px(14.))
                .h(px(1.))
                .bg(Palette::global(cx).rim),
        )
}

/// The ink of a drop shadow.
pub(crate) fn shadow(cx: &App) -> Hsla {
    Palette::global(cx).shadow
}

/// The floating sidebar and rail (C's `--color-glass`).
pub(crate) fn glass(cx: &App) -> Hsla {
    Palette::global(cx).glass
}

/// A floating card (`.painel-cartao`): an opaque panel with a hairline border; `focused` (the
/// focused pane of a split) takes the focus ring's colour.
pub(crate) fn card(focused: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let border = if focused { theme.ring } else { theme.border };
    div()
        .bg(theme.background)
        .border_1()
        .border_color(border)
        .rounded(px(16.))
        .overflow_hidden()
}

/// `shadow-panel` for a glass card: its drop shadow, painted only outside the card, so it does
/// not darken the translucent fill (gpui paints a shadow under the element's own fill). Put it
/// in the card's padded wrapper (`relative`, the card inset by `inset` = top, right, bottom,
/// left); it takes no room and no clicks.
pub(crate) fn panel_shadow(inset: [f32; 4], cx: &App) -> AnyElement {
    let ink = shadow(cx);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let [top, right, bottom, left] = inset.map(px);
            let card = Bounds::from_corners(
                bounds.origin + point(left, top),
                bounds.bottom_right() - point(right, bottom),
            );
            let reach: Pixels = px(40.);
            let sides = [
                Bounds::new(
                    card.origin - point(reach, reach),
                    size(card.size.width + reach * 2., reach),
                ),
                Bounds::new(
                    card.bottom_left() - point(reach, px(0.)),
                    size(card.size.width + reach * 2., reach),
                ),
                Bounds::new(
                    card.origin - point(reach, px(0.)),
                    size(reach, card.size.height),
                ),
                Bounds::new(card.top_right(), size(reach, card.size.height)),
            ];
            let drop = gpui_kit::BoxShadow::new(px(0.), px(10.), ink).blur_radius(px(16.));
            for side in sides {
                window.with_content_mask(Some(ContentMask { bounds: side }), |window| {
                    window.paint_drop_shadows(
                        card,
                        Corners::all(px(16.)),
                        std::slice::from_ref(&drop),
                    )
                });
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// A card's header strip (`.painel-barra`).
pub(crate) fn card_bar(cx: &App) -> Div {
    h_flex()
        .flex_shrink_0()
        .border_b_1()
        .border_color(borda(cx))
}

/// A chip (`.chip`): fully rounded, glass.
pub(crate) fn pill(cx: &App) -> Div {
    h_flex()
        .h(px(26.))
        .px(px(10.))
        .gap(px(6.))
        .rounded_full()
        .bg(vidro(cx))
        .border_1()
        .border_color(borda(cx))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tinta_2(cx))
}

/// "Coming soon": yellow.
pub(crate) fn soon(cx: &App) -> Div {
    let color = ambar(cx);
    div()
        .px(px(8.))
        .py(px(2.))
        .rounded_full()
        .border_1()
        .border_color(color.opacity(0.35))
        .bg(color.opacity(0.10))
        .text_size(fonts::ui(cx, 11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ambar_text(cx))
        .child("Coming soon")
}

/// A selectable chip for tabs and rows (`.janela-aba`): the selected one is a plain fill. The
/// caller sets size and radius.
pub(crate) fn tab(active: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let base = h_flex()
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .cursor_pointer();
    // The selected row is a plain fill, no border (Apple sidebar selection).
    if active {
        base.bg(theme.list_active).text_color(tinta(cx))
    } else {
        base.text_color(nevoa(cx))
            .hover(|el| el.bg(theme.list_hover))
    }
}

/// A capsule tab (editor and terminal tabs): 26 px, `vidro` when selected, `list_hover` under
/// the pointer. The caller adds padding.
pub(crate) fn capsule_tab(active: bool, cx: &App) -> Div {
    let base = h_flex()
        .h(px(26.))
        .rounded_full()
        .text_size(fonts::ui(cx, 12.))
        .cursor_pointer();
    match active {
        true => base.bg(vidro(cx)).text_color(tinta(cx)),
        false => {
            let hover = cx.theme().list_hover;
            base.text_color(nevoa(cx)).hover(move |el| el.bg(hover))
        }
    }
}

/// R89: a pane's drop zone while a session is dragged over it: `boreal` at 16% in a `boreal`
/// 45% border, rounded like the card inside its border.
pub(crate) fn drop_target(style: StyleRefinement, cx: &App) -> StyleRefinement {
    style
        .bg(boreal(cx).alpha(0.16))
        .border_1()
        .border_color(boreal(cx).alpha(0.45))
        .rounded(px(15.))
}

/// `button` filled with `fill`, `hover` under the pointer and pressed, `text` for its label and
/// icon. A gpui-component custom variant draws its color at 20% (`mix_oklab(transparent, 0.2)`),
/// so the fill is also set over it; hover and press keep the variant's.
pub(crate) fn filled(button: Button, fill: Hsla, hover: Hsla, text: Hsla, cx: &App) -> Button {
    let colors = ButtonCustomVariant::new(cx)
        .color(fill)
        .foreground(text)
        .hover(hover)
        .active(hover);
    button.custom(colors).bg(fill)
}

/// Resize handles draw nothing at rest (the gap between cards is the divider) and a
/// `drag_border` line while hovered or dragged. gpui-component's own renderer paints a
/// `theme.border` hairline at rest.
pub(crate) fn handle() -> ResizeHandleRenderer {
    Rc::new(|handle, _, cx| {
        let line = div()
            .flex_none()
            .when(handle.state() != ResizeHandleState::Idle, |el| {
                el.bg(cx.theme().drag_border)
            });
        let line = match handle.axis() {
            Axis::Horizontal => line.w(px(1.)).h_full(),
            Axis::Vertical => line.h(px(1.)).w_full(),
        };
        Some(line.into_any_element())
    })
}

/// `c` as 0xRRGGBBAA, each channel rounded to a byte: a color parsed from the theme file and the
/// same one built here may differ in the last float bits.
#[cfg(test)]
pub(crate) fn hex(c: Hsla) -> u32 {
    let c = gpui_kit::Rgba::from(c);
    [c.r, c.g, c.b, c.a]
        .into_iter()
        .fold(0, |acc, v| acc << 8 | (v * 255.).round() as u32)
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use wai_settings::{Settings, ThemeChoice, ThemeSettings};

    use super::*;
    use crate::app;

    #[gpui_kit::test]
    fn aurora_is_the_default_dark_theme(cx: &mut TestAppContext) {
        cx.update(|cx| {
            app::init(&Settings::default(), cx);
            let theme = cx.theme();
            assert_eq!(theme.theme_name(), "wai Aurora");
            assert_eq!(hex(theme.background), hex(noite(cx)));
            assert_eq!(hex(theme.primary), hex(boreal(cx)));
            assert_eq!(hex(theme.ring), 0x59a0f9ff);
            // Keys the theme file misspells are skipped silently (Default Dark's own
            // `link.foreground` and `drag_border` are).
            assert_eq!(hex(theme.link), hex(ceu(cx)));
            assert_eq!(hex(theme.drag_border), hex(boreal(cx)));
        });
    }

    #[gpui_kit::test]
    fn light_theme_is_aurora_light(cx: &mut TestAppContext) {
        let settings = Settings {
            theme: ThemeSettings {
                mode: ThemeChoice::Light,
                ..Default::default()
            },
            ..Default::default()
        };
        cx.update(|cx| {
            app::init(&settings, cx);
            assert_eq!(cx.theme().theme_name(), "wai Aurora Light");
            assert_eq!(hex(cx.theme().background), 0xfdfdfeff);
        });
    }
}
