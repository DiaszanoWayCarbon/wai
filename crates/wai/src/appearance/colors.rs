//! wai's own colors (the `"wai"` object of a theme): the Aurora palette the views paint with.
//! A key a theme leaves out is derived from the theme's base colors.

use gpui_kit::component::{ThemeColor, try_parse_color};
use gpui_kit::{App, Global, Hsla, hsla};
use serde_json::{Map, Value};

/// The keys of a theme's `"wai"` object, glows last.
pub(crate) const KEYS: &[&str] = &[
    "noite",
    "noite_2",
    "boreal",
    "lilas",
    "magenta",
    "ceu",
    "brasa",
    "ambar",
    "erro",
    "tinta",
    "tinta_2",
    "nevoa",
    "nevoa_2",
    "ok",
    "vidro",
    "vidro_forte",
    "borda",
    "borda_forte",
    "card_fill",
    "glass",
    "control.recessed",
    "control.glass",
    "control.glass_hover",
    "control.dim",
    "on_boreal",
    "mark.orange",
    "brasa_text",
    "backdrop.top",
    "backdrop.bottom",
    "backdrop.glow_1",
    "backdrop.glow_2",
    "backdrop.glow_3",
];

const GLOWS: [&str; 3] = ["backdrop.glow_1", "backdrop.glow_2", "backdrop.glow_3"];

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Palette {
    pub noite: Hsla,
    pub noite_2: Hsla,
    pub boreal: Hsla,
    pub lilas: Hsla,
    pub magenta: Hsla,
    pub ceu: Hsla,
    pub brasa: Hsla,
    pub ambar: Hsla,
    pub erro: Hsla,
    pub tinta: Hsla,
    pub tinta_2: Hsla,
    pub nevoa: Hsla,
    pub nevoa_2: Hsla,
    pub ok: Hsla,
    pub vidro: Hsla,
    pub vidro_forte: Hsla,
    pub borda: Hsla,
    pub borda_forte: Hsla,
    pub card_fill: Hsla,
    pub glass: Hsla,
    pub control_recessed: Hsla,
    pub control_glass: Hsla,
    pub control_glass_hover: Hsla,
    pub control_dim: Hsla,
    pub on_boreal: Hsla,
    pub mark_orange: Hsla,
    pub brasa_text: Hsla,
    pub backdrop_top: Hsla,
    pub backdrop_bottom: Hsla,
    /// The three backdrop blobs' base colors; `None` where the theme sets none.
    pub glows: [Option<Hsla>; 3],
}

impl Global for Palette {}

impl Palette {
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Each key from `wai`, else derived from `colors`; a value that does not parse is reported
    /// and derived too.
    pub fn from(wai: &Map<String, Value>, colors: &ThemeColor) -> (Self, Vec<String>) {
        let mut notices = Vec::new();
        let mut get = |key: &str, derived: Hsla| -> Hsla {
            match wai.get(key) {
                None => derived,
                Some(value) => parse(value)
                    .inspect_err(|reason| {
                        notices.push(format!("Ignored wai color \"{key}\": {reason}."))
                    })
                    .unwrap_or(derived),
            }
        };
        let c = colors;
        let (black, white) = (hsla(0., 0., 0., 1.), hsla(0., 0., 1., 1.));
        let palette = Palette {
            noite: get("noite", c.background),
            noite_2: get("noite_2", c.popover),
            boreal: get("boreal", c.primary),
            lilas: get("lilas", c.primary),
            magenta: get("magenta", c.danger),
            ceu: get("ceu", c.info),
            brasa: get("brasa", c.warning),
            ambar: get("ambar", c.warning),
            erro: get("erro", c.danger),
            tinta: get("tinta", c.foreground),
            tinta_2: get("tinta_2", c.foreground.opacity(0.8)),
            nevoa: get("nevoa", c.muted_foreground),
            nevoa_2: get("nevoa_2", c.muted_foreground.opacity(0.7)),
            ok: get("ok", c.success),
            vidro: get("vidro", c.foreground.opacity(0.055)),
            vidro_forte: get("vidro_forte", c.foreground.opacity(0.09)),
            borda: get("borda", c.border),
            borda_forte: get("borda_forte", c.border),
            card_fill: get("card_fill", c.background.opacity(0.84)),
            glass: get("glass", c.background),
            control_recessed: get("control.recessed", black.alpha(0.2)),
            control_glass: get("control.glass", c.foreground.opacity(0.045)),
            control_glass_hover: get("control.glass_hover", c.foreground.opacity(0.09)),
            control_dim: get("control.dim", c.muted_foreground),
            on_boreal: get("on_boreal", c.primary_foreground),
            mark_orange: get("mark.orange", c.warning),
            brasa_text: get("brasa_text", c.warning.blend(white.alpha(0.35))),
            backdrop_top: get("backdrop.top", c.background.blend(black.alpha(0.25))),
            backdrop_bottom: get("backdrop.bottom", c.background),
            glows: GLOWS.map(|key| {
                let value = wai.get(key)?;
                parse(value)
                    .inspect_err(|reason| {
                        notices.push(format!("Ignored wai color \"{key}\": {reason}."))
                    })
                    .ok()
            }),
        };
        (palette, notices)
    }
}

/// A gpui-kit color string (`#rrggbb`, `#rrggbbaa`, `white/5.5`) or `#rrggbb/<opacity percent>`.
pub(crate) fn parse(value: &Value) -> Result<Hsla, String> {
    let text = value.as_str().ok_or("not a string")?;
    match text.split_once('/').filter(|_| text.starts_with('#')) {
        Some((color, percent)) => {
            let percent: f32 = percent.parse().map_err(|_| "bad opacity".to_string())?;
            if !(0. ..=100.).contains(&percent) {
                return Err("opacity is not between 0 and 100".into());
            }
            let color = try_parse_color(color).map_err(|e| e.to_string())?;
            Ok(color.opacity(percent / 100.))
        }
        None => try_parse_color(text).map_err(|e| e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{hsla, rgb};
    use serde_json::json;

    use super::*;
    use crate::appearance::catalog;

    const BUNDLED: &str = include_str!("../../assets/theme/aurora.json");

    /// The bundled themes' roles, from `docs/design-system.md`.
    fn pinned(key: &str, dark: bool) -> Hsla {
        let (d, l) = match key {
            "noite" => (0x1e1e1f, 0xfdfdfe),
            "noite_2" => (0x292a2c, 0xfdfeff),
            "boreal" => (0x0070ea, 0x0070ea),
            "lilas" => (0x0070ea, 0x0070ea),
            "ceu" => (0x60b0ff, 0x0062d8),
            "brasa" => (0xff9d36, 0xe96500),
            "ambar" => (0xf0c543, 0xe0a61e),
            "erro" => (0xff655a, 0xdb2c2b),
            "ok" => (0x44d070, 0x009342),
            "tinta" => (0xeeeeef, 0x1a1b1c),
            "nevoa" => (0xb0b1b4, 0x5b5c5f),
            "borda" => (0x353536, 0xdfdfe1),
            _ => unreachable!("{key}"),
        };
        rgb(if dark { d } else { l }).into()
    }

    fn control_fields(p: &Palette) -> [(&'static str, Hsla); 4] {
        [
            ("control.recessed", p.control_recessed),
            ("control.glass", p.control_glass),
            ("control.glass_hover", p.control_glass_hover),
            ("control.dim", p.control_dim),
        ]
    }

    fn fields(p: &Palette) -> Vec<(&'static str, Hsla)> {
        vec![
            ("noite", p.noite),
            ("noite_2", p.noite_2),
            ("boreal", p.boreal),
            ("lilas", p.lilas),
            ("magenta", p.magenta),
            ("ceu", p.ceu),
            ("brasa", p.brasa),
            ("ambar", p.ambar),
            ("erro", p.erro),
            ("tinta", p.tinta),
            ("tinta_2", p.tinta_2),
            ("nevoa", p.nevoa),
            ("nevoa_2", p.nevoa_2),
            ("ok", p.ok),
            ("vidro", p.vidro),
            ("vidro_forte", p.vidro_forte),
            ("borda", p.borda),
            ("borda_forte", p.borda_forte),
            ("card_fill", p.card_fill),
            ("on_boreal", p.on_boreal),
            ("mark.orange", p.mark_orange),
            ("brasa_text", p.brasa_text),
        ]
    }

    fn bundled(name: &str, mode: gpui_kit::component::ThemeMode) -> Map<String, Value> {
        let (catalog, notices) = catalog::load(BUNDLED, None, &[]);
        assert!(notices.is_empty(), "{notices:?}");
        catalog.find(name, mode).unwrap().wai.clone()
    }

    #[test]
    fn bundled_keys_follow_the_c_tokens() {
        use gpui_kit::component::ThemeMode::{Dark, Light};
        for (name, mode) in [("wai Aurora", Dark), ("wai Aurora Light", Light)] {
            let wai = bundled(name, mode);
            let (palette, notices) = Palette::from(&wai, &ThemeColor::default());
            assert!(notices.is_empty(), "{notices:?}");
            for (key, color) in fields(&palette) {
                if let Some(want) = [
                    "noite", "noite_2", "boreal", "lilas", "ceu", "brasa", "ambar", "erro", "ok",
                    "tinta", "nevoa", "borda",
                ]
                .contains(&key)
                .then(|| pinned(key, mode == Dark))
                {
                    assert_eq!(color, want, "{name} {key}");
                }
            }
            assert_eq!(palette.backdrop_top, palette.noite);
            assert_eq!(palette.backdrop_bottom, palette.noite);
        }
    }

    #[test]
    fn glows_only_where_theme_sets_them() {
        use gpui_kit::component::ThemeMode::{Dark, Light};
        let colors = ThemeColor::default();
        for (name, mode) in [("wai Aurora", Dark), ("wai Aurora Light", Light)] {
            let (palette, _) = Palette::from(&bundled(name, mode), &colors);
            assert_eq!(palette.glows, [None, None, None]);
        }
        let one = json!({"backdrop.glow_2": "#112233"});
        let (partial, _) = Palette::from(one.as_object().unwrap(), &colors);
        assert_eq!(partial.glows, [None, Some(rgb(0x112233).into()), None]);
    }

    #[test]
    fn missing_wai_keys_derive_from_base_colors() {
        let colors = ThemeColor::dark();
        let (p, notices) = Palette::from(&Map::new(), &colors);
        assert!(notices.is_empty());
        let expected = [
            ("noite", colors.background),
            ("noite_2", colors.popover),
            ("boreal", colors.primary),
            ("lilas", colors.primary),
            ("magenta", colors.danger),
            ("ceu", colors.info),
            ("brasa", colors.warning),
            ("ambar", colors.warning),
            ("erro", colors.danger),
            ("ok", colors.success),
            ("tinta", colors.foreground),
            ("tinta_2", colors.foreground.opacity(0.8)),
            ("nevoa", colors.muted_foreground),
            ("nevoa_2", colors.muted_foreground.opacity(0.7)),
            ("vidro", colors.foreground.opacity(0.055)),
            ("vidro_forte", colors.foreground.opacity(0.09)),
            ("borda", colors.border),
            ("borda_forte", colors.border),
            ("card_fill", colors.background.opacity(0.84)),
            ("control.recessed", hsla(0., 0., 0., 0.2)),
            ("control.glass", colors.foreground.opacity(0.045)),
            ("control.glass_hover", colors.foreground.opacity(0.09)),
            ("control.dim", colors.muted_foreground),
            ("on_boreal", colors.primary_foreground),
            ("mark.orange", colors.warning),
            ("brasa_text", colors.warning.blend(hsla(0., 0., 1., 0.35))),
        ];
        let got: Vec<_> = fields(&p).into_iter().chain(control_fields(&p)).collect();
        assert_eq!(
            p.backdrop_top,
            colors.background.blend(hsla(0., 0., 0., 0.25))
        );
        assert_eq!(p.backdrop_bottom, colors.background);
        for (key, want) in expected {
            let (_, have) = got.iter().find(|(k, _)| *k == key).unwrap();
            assert_eq!(*have, want, "{key}");
        }
        assert_eq!(p.glows, [None, None, None]);
    }

    #[test]
    fn bad_value_notifies_and_derives() {
        let colors = ThemeColor::dark();
        let wai = json!({"boreal": "nonsense", "ok": "#00ff00/150", "ceu": 5});
        let (p, notices) = Palette::from(wai.as_object().unwrap(), &colors);
        assert_eq!(p.boreal, colors.primary);
        assert_eq!(p.ok, colors.success);
        assert_eq!(p.ceu, colors.info);
        assert_eq!(notices.len(), 3, "{notices:?}");
        assert!(notices[0].starts_with("Ignored wai color \"boreal\": "));
    }
}
