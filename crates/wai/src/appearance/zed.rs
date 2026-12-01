//! Zed theme sets, translated to the gpui-kit shape before they are deserialized.

use serde_json::{Map, Value};

/// gpui-kit `colors` key, then the Zed `style` keys it is read from (first one set wins).
const COLORS: &[(&str, &[&str])] = &[
    ("background", &["background", "editor.background"]),
    ("foreground", &["text"]),
    ("border", &["border"]),
    ("input.border", &["border"]),
    ("muted.background", &["surface.background"]),
    ("muted.foreground", &["text.muted"]),
    ("accent.background", &["element.hover"]),
    ("accent.foreground", &["text"]),
    ("primary.background", &["text.accent"]),
    ("primary.foreground", &["background", "editor.background"]),
    ("secondary.background", &["element.background"]),
    ("secondary.foreground", &["text"]),
    ("secondary.hover.background", &["element.hover"]),
    ("secondary.active.background", &["element.active"]),
    ("ring", &["border.focused"]),
    ("drag.border", &["border.focused"]),
    ("drop_target.background", &["drop_target.background"]),
    ("popover.background", &["elevated_surface.background"]),
    ("popover.foreground", &["text"]),
    ("sidebar.background", &["panel.background"]),
    ("sidebar.foreground", &["text"]),
    ("sidebar.border", &["border"]),
    ("sidebar.accent.background", &["element.selected"]),
    ("title_bar.background", &["title_bar.background"]),
    ("title_bar.border", &["border"]),
    ("tab_bar.background", &["tab_bar.background"]),
    ("tab.background", &["tab.inactive_background"]),
    ("tab.active.background", &["tab.active_background"]),
    ("tab.foreground", &["text.muted"]),
    ("tab.active.foreground", &["text"]),
    ("list.background", &["panel.background"]),
    ("list.active.background", &["element.selected"]),
    ("list.active.border", &["border.selected"]),
    ("list.hover.background", &["ghost_element.hover"]),
    ("link", &["text.accent"]),
    ("scrollbar.background", &["scrollbar.track.background"]),
    (
        "scrollbar.thumb.background",
        &["scrollbar.thumb.background"],
    ),
    (
        "scrollbar.thumb.hover.background",
        &["scrollbar.thumb.hover_background"],
    ),
    ("danger.background", &["error"]),
    ("success.background", &["success"]),
    ("warning.background", &["warning"]),
    ("info.background", &["info"]),
    ("base.red", &["terminal.ansi.red"]),
    ("base.red.light", &["terminal.ansi.bright_red"]),
    ("base.green", &["terminal.ansi.green"]),
    ("base.green.light", &["terminal.ansi.bright_green"]),
    ("base.blue", &["terminal.ansi.blue"]),
    ("base.blue.light", &["terminal.ansi.bright_blue"]),
    ("base.yellow", &["terminal.ansi.yellow"]),
    ("base.yellow.light", &["terminal.ansi.bright_yellow"]),
    ("base.magenta", &["terminal.ansi.magenta"]),
    ("base.magenta.light", &["terminal.ansi.bright_magenta"]),
    ("base.cyan", &["terminal.ansi.cyan"]),
    ("base.cyan.light", &["terminal.ansi.bright_cyan"]),
];

pub(super) fn is_zed(entry: &Value) -> bool {
    entry.get("style").is_some_and(Value::is_object)
        && entry.get("mode").is_none()
        && entry.get("colors").is_none()
}

/// A `#rrggbb` or `#rrggbbaa` string; Zed's `null` and anything else is not a color.
fn color(style: &Value, key: &str) -> Option<String> {
    let s = style.get(key)?.as_str()?;
    is_color(s).then(|| s.to_string())
}

fn is_color(s: &str) -> bool {
    s.strip_prefix('#')
        .is_some_and(|h| matches!(h.len(), 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Zed reads a color it cannot parse as unset; gpui-kit refuses the whole file. Drop those.
fn drop_bad_colors(v: &mut Value) {
    match v {
        Value::Object(o) => {
            o.retain(|k, v| match v {
                Value::String(s) => k == "font_style" || is_color(s),
                _ => true,
            });
            o.values_mut().for_each(drop_bad_colors);
        }
        Value::Array(a) => a.iter_mut().for_each(drop_bad_colors),
        _ => {}
    }
}

/// Zed's window `background` can be translucent (blurred themes); that is no base for text.
fn opaque(c: &str) -> bool {
    c.len() == 7 || c[7..].eq_ignore_ascii_case("ff")
}

/// The gpui-kit entry for a Zed one: `appearance` -> `mode`, `style` -> `highlight`, UI keys -> `colors`.
/// `wai` is kept, so a Zed file can still carry the optional `"wai"` object.
pub(super) fn translate(entry: &Value) -> Value {
    let style = &entry["style"];
    let mut colors = Map::new();
    for (key, sources) in COLORS {
        let found = sources
            .iter()
            .filter_map(|s| color(style, s))
            .find(|c| sources[0] != "background" || opaque(c));
        if let Some(c) = found {
            colors.insert((*key).into(), c.into());
        }
    }
    let player = style.pointer("/players/0");
    for (key, field) in [("selection.background", "selection"), ("caret", "cursor")] {
        if let Some(c) = player.and_then(|p| color(p, field)) {
            colors.insert(key.into(), c.into());
        }
    }
    let mut out = Map::new();
    out.insert("name".into(), entry["name"].clone());
    let mode = if entry["appearance"] == "light" {
        "light"
    } else {
        "dark"
    };
    out.insert("mode".into(), mode.into());
    out.insert("colors".into(), colors.into());
    let mut highlight = style.clone();
    // gpui-kit requires `syntax` whenever `highlight` is there.
    highlight["syntax"] = style
        .get("syntax")
        .cloned()
        .unwrap_or_else(|| Map::new().into());
    drop_bad_colors(&mut highlight);
    out.insert("highlight".into(), highlight);
    if let Some(wai) = entry.get("wai") {
        out.insert("wai".into(), wai.clone());
    }
    out.into()
}
