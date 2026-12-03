# wai design system

The look of wai: macOS Tahoe, Liquid Glass, system blue. Read this before you build or change any UI. The values here were checked against the code; when code and doc disagree, the code wins and this file needs a fix.

The design source was a set of mockups that are not in the repo. This file and the code stand on their own.

## Principles

1. **Orange is for a session that needs the user.** The rail's Sessions badge, Needs You rows, needs-you toasts. Nothing else is orange (`brasa`, text `brasa_text`).
2. **Red means failed.** Failed turns, failed items, invalid fields. A stopped extension is grey, not red. A destructive button is grey with a red label, never a red fill.
3. **Yellow warns.** A warning that waits on nothing: file changed on disk, sign-in needed, limit hit (`ambar`, theme `warning`).
4. **One blue button per view.** One filled `boreal` primary button per sheet, dialog or form: the action Return triggers. Everything else is plain or glass.
5. **Glass is chrome only.** Rail, sidebar, inspector, toolbar capsules, menus, toasts. Transcript, editor, sheets and fields are opaque. gpui has no backdrop blur: "glass" is the translucent `glass` colour plus a hairline border.
6. **Sentence case, no tracked caps.** Two weights: regular and semibold. No uppercase labels, no letter spacing (gpui has none).
7. **No decorative status dots.** A status is a word, an icon with a meaning, or a count. A dot that only says "something is here" is noise.
8. **Concentric corners, capsule controls.** Panel 16, card 10, row 8, item 6. Buttons, chips and badges are capsules (`rounded_full`). Text fields stay at 8.

## Colour roles

Never write a literal colour in a component. Read it from the palette (`aurora::tinta(cx)`, `Palette::global(cx).field`) or from the gpui theme (`cx.theme().ring`). Both come from `crates/wai/assets/theme/aurora.json`, which has a dark and a light theme (`wai Aurora`, `wai Aurora Light`). The names are Portuguese for historical reasons; keep them.

The palette is `Palette` in `crates/wai/src/appearance/colors.rs`, built by `appearance::apply` from the theme's `"wai"` object. Each field has a free function in `crates/wai/src/aurora.rs` with the same name (`aurora::noite(cx)`), except the control colours, which live in `crates/wai/src/campo.rs` (`campo::recessed`, `glass`, `glass_hover`, `dim`).

| Role | Palette field (theme key) | Dark | Light |
|---|---|---|---|
| Window and content ground | `noite` | #1e1e1f | #fdfdfe |
| Popovers, dialogs, menus | `noite_2` | #292a2c | #fdfeff |
| Accent, primary button, focus | `boreal` (`lilas` is the same blue) | #0070ea | #0070ea |
| Text on the accent | `on_boreal` | #fbfeff | #fbfeff |
| Accent as text, links, rail glyph | `ceu` | #60b0ff | #0062d8 |
| Needs you (signal) | `brasa` | #ff9d36 | #e96500 |
| Needs-you text, badge text | `brasa_text` | #ffb567 | #993e00 |
| Warn | `ambar` | #f0c543 | #e0a61e |
| Failed | `erro` | #ff655a | #db2c2b |
| Done | `ok` | #44d070 | #009342 |
| Text, secondary, muted, faint | `tinta`, `tinta_2`, `nevoa`, `nevoa_2` | #eeeeef, #d0d1d2, #b0b1b4, #797a7d | #1a1b1c, #3c3d3f, #5b5c5f, #858689 |
| Fill, fill hover (chips, hover) | `vidro`, `vidro_forte` | #363738, #404143 | #e8e9eb, #dee0e2 |
| Hairline, strong hairline | `borda`, `borda_forte` | #353536, #4c4d4f | #dfdfe1, #c6c7c9 |
| Sidebar, rail, inspector | `glass` | #292a2cdb | #eeeff2db |
| Card fill | `card_fill` | #1e1e1f | #fdfdfe |
| Inputs, logs (below the surface) | `control_recessed` (`control.recessed`) | #272829 | #f2f2f4 |
| Default button, loose rows | `control_glass`, `control_glass_hover` | #323335c7, #404143 | #f9fafbc7, #dee0e2 |
| Table headers, placeholders | `control_dim` (`control.dim`) | #b0b1b4 | #5b5c5f |
| Selected row | theme `list.active.background` (`theme.list_active`) | #3c3d3f | #dddee1 |
| Hovered row | theme `list.hover.background` (`theme.list_hover`) | #363738 | #e8e9eb |
| Focus ring | theme `ring` (`theme.ring`) | #59a0f9 | #3a85ea |
| Danger button label | theme `button.danger.foreground` | #ff655a | #db2c2b |

`magenta`, `mark_orange` (the `rs` file mark), `backdrop.*` and `backdrop.glow_*` exist but are legacy; do not use them in new UI.

**Fallbacks.** An imported Zed theme or a user theme may lack any `"wai"` key. `Palette::from` then derives it from the theme's base colours: `noite` from `background`, `boreal` and `lilas` from `primary`, `ceu` from `info`, `brasa` and `ambar` from `warning`, `erro` from `danger`, `ok` from `success`, `tinta` from `foreground`, `nevoa` from `muted.foreground`, `vidro` and `vidro_forte` as 5.5% and 9% of `foreground`, `borda` from `border`, `glass` from `background` (opaque), `on_boreal` from `primary.foreground`. A value that does not parse is reported and derived too. Because of this, a component must work when `brasa` equals `ambar` or `glass` is opaque: never tell states apart by colour alone, add a word or an icon.

Light mode: `aurora::tab`, `card`, `pill`, `badge` and `soon` branch on `theme.is_dark()` and fall back to theme tokens. New code should not branch; use a palette role that both themes define.

## Type

Families are settings, not constants. `appearance/mod.rs` builds `FontDefaults` from the system fonts; `crates/wai/src/appearance/fonts.rs` reads them from the `Fonts` global.

- UI text: `fonts::ui(cx, base)`. Chat transcript and prompt: `fonts::chat(cx, base)`, family `fonts::chat_family(cx)`. Editor, mono labels, paths: `fonts::editor(cx, base)`, family `fonts::editor_family(cx)`. Chat code and diffs: `fonts::chat_code(cx, base)`, `fonts::chat_code_family(cx)`. Terminal: `fonts::terminal(cx)`.
- `base` is the size in px at the default font size of that area (UI 16, editor 13, chat 13). The helper scales it with the user's setting, to the nearest half pixel. Never pass a scaled size in.
- Bundled display face: Nunito Bold, `aurora::DISPLAY_FONT`, used only for the settings title. Plan: drop it for the system font.

The ramp as written in code (`fonts::ui(cx, N)`), all regular unless noted:

| Use | Base px | Weight |
|---|---|---|
| Panel title, toolbar title (`panel_title`, `render_top_bar`) | 15 | semibold |
| Chat prose | 14 (chat) | regular |
| Body: rows, buttons, menus, fields | 12 to 13 (`campo::button` 12 semibold; `two_line_row` 13) | regular |
| Footnote: status bar, chips, badges | 11 to 12 (`text_xs`, `aurora::badge` 11) | regular or semibold |
| Rail label | 11 | semibold when selected |
| Tag, rail count | 10 to 10.5 (`campo::badge` 10.5 bold, rail badge 10 semibold) | semibold |

Sizes between 9 and 20 appear as literals across files; use the closest row above. Use `FontWeight::SEMIBOLD` for emphasis. `campo::badge` uses `BOLD` and `campo::label` uppercases its text: both predate the redesign, do not copy them.

## Spacing, radii, sizes

Almost none of these are constants. They are literals in each file. Use the canonical values; do not invent new ones.

- **Spacing scale:** 2, 4, 8, 12, 16, 24 px. Row padding 4 x 8. Panel section padding 12 to 16. Related controls 8 apart. gpui helpers `gap_1`, `gap_2`, `p_1` are 4 and 8.
- **Radii:** panel 16 (`aurora::card`, literal `px(16.)`), card 10 (`campo::loose_row` uses 9, `ext_panel` alerts 10), row 8 (`render_rail` item, `campo::RADIUS`), session row 9 (`two_line_row`), item 6 (`aurora::badge`, `campo::badge`). Controls: `rounded_full`.

| Size | Value | Where |
|---|---|---|
| Rail width | 72 px | literal `.w(px(72.))` at the end of `render_rail`, `crates/wai/src/sidebar.rs` |
| Rail item | 50 px tall, 20 px icon, 11 px label | `render_rail` (literals) |
| Top row (traffic-light gap, sidebar header, toolbar) | 44 px | `sidebar::TOP_ROW` (const) |
| Sidebar width | 264 px | `SIDEBAR_WIDTH` in `crates/wai/src/workspace.rs` (const) |
| Inspector width | 264 px, same const | `SIDEBAR_WIDTH`, fixed panel `agents-panel` |
| Status bar height | 24 px | literal in `render_bottom_bar`, `crates/wai/src/bars.rs` |
| Control height | 28 px | `campo::H` (const); also `sidebar::ROW_HEIGHT` 28 |
| Chip, toolbar capsule | 26 px | literal in `aurora::pill` |
| Panel gap (inset around cards) | 4 px (`p_1`) | `Workspace::render` |

## Components

Use a helper before you write styling. Colours in these helpers come from the palette or the theme.

- **Glass panel:** `aurora::card(focused, cx).bg(aurora::glass(cx))` in `crates/wai/src/aurora.rs`. Radius 16, hairline border, clips its content. Plain `aurora::card(false, cx)` is the opaque content card. `aurora::card_bar` is a card's header strip.
- **Toolbar capsule:** `aurora::pill(cx)`: 26 px, capsule, `vidro` fill, hairline. See the status capsule in `render_top_bar`, `crates/wai/src/topbar.rs` (selector `topbar-status`).
- **Rail item:** the `item` closure in `Workspace::render_rail`, `crates/wai/src/sidebar.rs`: icon over label, selected = `theme.list_active` fill and `ceu` glyph, `focus_visible` ring, `tab_index(0)`, tooltip.
- **Sidebar row:** `two_line_row(active, grouped, cx)` in `sidebar.rs`, built on `aurora::tab(active, cx)`. Hover chip actions: `hover_chip`, `chip_button`. Section titles: `section_header`, `panel_title(label, cx)`.
- **Buttons:** default `campo::button(b, cx)` (28 px, glass). Primary `campo::primary(b, cx)`, once per view. Icon only `campo::icon(b)`. Destructive: `campo::danger(b, cx)` today draws a red tint and border; the target is grey with a red label (see not implemented). Custom fill: `aurora::filled(button, fill, hover, text, cx)`.
- **Badges, counters:** `aurora::badge(text, cx)` for a neutral label, `campo::badge(text, tone, cx)` for a toned one, `aurora::pill` for a chip, `aurora::soon(cx)` for "Coming soon". The rail count is a literal in `render_rail` (`sessions-badge`: `brasa` fill, `on_boreal` text).
- **Banners, toasts, alerts:** toasts are `window.push_notification(Notification::warning(text), cx)` (also `success`, `error`); see `crates/wai/src/areas.rs`. Add `.autohide(false)` for failures. Inline alerts in extension panels: `Node::Alert` in `crates/wai/src/ext_panel.rs`, tinted by `campo::tint(tone, cx)`. Needs-you notices use `brasa`; other warnings use `ambar`; failures use `erro`.
- **Inputs:** gpui-kit `Input::new(&state)` and `Select`, wrapped with `campo::field(el, focused, cx)` (28 px, recessed, 8 radius, hairline; the halo is `campo::halo`). Pass `focused = false` for gpui-kit inputs: they draw the ring from the theme.
- **Menus:** gpui-kit `PopupMenu`, `PopupMenuItem` and `.dropdown_menu(...)`; context menus via `ContextMenuExt`. Examples: `sidebar.rs` (row menus) and `ext_panel.rs` (`Node::Menu`). They take `noite_2` and the theme.
- **Sheets, dialogs:** `window.open_dialog(cx, |dialog, window, cx| ...)` with `DialogFooter`. Example with a confirm button: `ext_panel.rs` near line 529, and `extensions_view.rs`. The dialog has one primary button.
- **Resize handles:** `aurora::handle()`: draws nothing at rest, a `drag_border` line while dragged.
- **Bottom-bar item:** `bars::bottom_item(id, &status, icon, clickable, cx)`; extension items go through `bars::ext_item`.

## Layout

Window anatomy, left to right and top to bottom:

```
| rail 72 | sidebar 264 | toolbar (44)                  | inspector 264 |
|  glass  |    glass    | content: panes + terminal     |    glass      |
| ------------------------- status bar (24) ---------------------------- |
```

- **Rail:** `Workspace::render_rail`, `sidebar.rs`. Its first row is `rail_top` (traffic lights, drags the window, 8 px in full screen).
- **Sidebar:** the active tab's body, with `panel_title` on the top row. Sessions are in `render_sessions`.
- **Toolbar:** `Workspace::render_top_bar`, `topbar.rs`. Pane title left, status capsule centre (project, branch, status), actions right. It sits inside the main panel, not across the window.
- **Content:** panes are `aurora::card` in an `h_resizable`, with the terminal below (`TERMINAL_HEIGHT` 288). All assembled in `Workspace::render`, `crates/wai/src/workspace.rs`.
- **Inspector:** `render_agents` (`agents_view.rs`), shown when `agents_right` is on, in `agents-panel`.
- **Status bar:** `render_bottom_bar`, `bars.rs`. Built-in items (MCP, usage, version) plus extension items declared with `bar = "bottom"`.

`crates/wai/src/layout.rs` is not window layout: it is the rules for dropping a session onto a pane.

## Extensions

Extensions do not style themselves. They send nodes and the host draws them with these roles (`crates/wai/src/ext_panel.rs`, node reference in [`docs/extensions.md`](extensions.md)). Do not add colour or size fields to the node schema.

| Tone | Colour | Where it shows |
|---|---|---|
| `neutral` | `muted_foreground` | default |
| `info` | theme `info` (blue) | `ext_panel::tone_color`, `campo::tint` |
| `success` | theme `success` (`ok`, green) | same |
| `warning` | theme `warning` (`ambar`) | same |
| `danger` | theme `danger` (`erro`) | same; an `alert` with `neutral` also draws as danger |

An extension's `needs you` signal is not a tone. Orange is reserved for sessions, so an extension asks for attention with `warning`. Button `style`: `primary` is the one blue button, `danger` uses `campo::danger`. Bar items go through `bars::ext_item`.

## Checklist for a new component

- Colours from `Palette` or `cx.theme()` only. No `rgb(...)`, `hsla(...)` or hex literals, except a white or black alpha for a scrim.
- Check dark and light. Run with each theme, or add a test that builds both.
- Keyboard: `tab_index(0)`, `focus_visible` with `theme.ring` (copy `render_rail` or `bottom_item`), Enter and Space click.
- Accessibility: `aria_label` and `role` on icon-only and custom controls.
- Test ids: `.test_support()` on clickable elements and `.debug_selector(|| "name".into())` on panels you assert bounds on, as in `topbar.rs` and `workspace.rs`.
- Sizes from the canonical table. Text via `fonts::ui(cx, base)`, never a bare `px` text size.
- Sentence case labels. No uppercase, no new font weight.
- Orange only for a session that needs the user. Red only for failure.
- Reuse `aurora::` and `campo::` helpers. If you add a reusable one, add it there and list it here.
- Run `cargo fmt --all`, `cargo check -p wai`, `cargo test -p wai -- --test-threads=4`.

## Not implemented yet

Surfaces that still have the old look, in plan order:

- Sidebar content: Open/History segmented control, Needs You / Working / Done / Drafts sections, 2-line rows with a state glyph. History is still a rail item. The rail "More" item is not built.
- Rail and sidebar are two glass cards, not one panel. The inspector is not yet a glass panel and is off by default (`agents_right: false`).
- Chat surface: activity viewer lines, the attached permission sheet with its diff, composer capsule row. Many `is_dark()` branches remain.
- Editor, search, command palette, settings, extensions manager and panels, dialogs, toasts and empty states.
- Light mode keeps the old chrome of the plain `card`; not tuned.
- Fonts: the system font is not the default yet, Nunito remains, and the themes are still named "wai Aurora".
- `campo::danger` is still a red tint; `campo::label` still uppercases; `aurora::pill` is 26 px, not the 38 px toolbar capsule; status bar items are 5 px rounded, not capsules.
- Extension repos are not restyled. `wai-rotinas` has a new bottom item; it needs a `chore:` release.
- No palette key yet for the diff pair (add/del), the yellow text colour or a segmented-control track.
