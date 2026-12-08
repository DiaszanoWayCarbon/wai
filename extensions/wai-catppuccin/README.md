# Catppuccin for wai

The four [Catppuccin](https://catppuccin.com/palette/) flavors as wai themes: **Latte** (light), **Frappé**, **Macchiato** and **Mocha** (dark). Blue is the accent in all four.

A theme-only extension: no process, no permissions. Install it, enable it, then pick a theme in Settings > Appearance, or in `~/.config/wai/settings.toml`:

```toml
[theme]
mode = "system"
light = "Catppuccin Latte"
dark = "Catppuccin Mocha"
```

The colours are the official palette (MIT, see `LICENSE`) mapped onto wai's roles (`docs/design-system.md`, "Colour roles"): `base` is the ground, `text` the ink, `peach` the needs-you signal, `yellow` the warning, `red` failures, `green` done.
