# Native browser S1 (pane) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** You open a per-session Chromium page in a pane beside the session with ⌘⇧B, browse it (address bar, back/forward/reload, copy/paste, select popups, cursors), and two sessions keep separate logins.

**Architecture:** `wai-browser` keeps owning CEF: `BrowserView` gains navigation, events, cursors, popups, edit commands and a Drop that closes its browser. `wai` gets a `browser` module (lazy CEF runtime as a GPUI global, `BrowserPane` with the bar and the page) and a `Pane::Browser` the workspace shows beside the focused session, plus a toolbar button, a status item and a sidebar globe. Pane logic compiles everywhere; CEF and the entry points are behind the `browser` feature on macOS.

**Tech Stack:** Rust 2024, GPUI via `gpui-kit =0.9.0` (gpui-pre 0.3.11), `cef =158.0.0`, Node 22 for the CDP checks.

**Spec:** `docs/superpowers/specs/2026-12-03-native-browser-design.md` (slice S1; S0 results at the end).

## Global Constraints

- Rendering stays CPU `on_paint` into a GPUI image: GPUI's `surface()` only takes NV12 (`gpui-pre-apple-0.3.11/src/metal_renderer.rs:1411`), CEF paints BGRA. The spec's Rendering row is updated with this plan.
- CEF code is `#[cfg(all(feature = "browser", target_os = "macos"))]` in `wai`, `#[cfg(all(target_os = "macos", feature = "cef"))]` in `wai-browser`. The `browser` feature stays off by default (S5 turns it on).
- One browser per session, each with its own in-memory `RequestContext`. Browser panes are not restored between runs.
- CEF starts lazily, the first time a browser pane opens; it shuts down in the workspace's `on_app_quit` hook.
- Binding `secondary-shift-b` → `ToggleBrowser`, context `Workspace`. Status item key `wai.browser`, text "Browser 1 page" / "Browser N pages", shown only when N > 0.
- Commits: `chore:` (no scope, no Co-Authored-By): feature work behind an off-by-default flag must not cut a wai release.
- Every cargo call: `export _ZO_DOCTOR=0 PATH="$HOME/.cargo/bin:$PATH" CEF_PATH=$HOME/.local/share/cef; cd <worktree>`. Builds use the worktree's own `target/`.
- Never kill the running wai (`~/Applications/wai.app`); kill only processes started from this worktree's `target/`.

## Review Focus

1. wai built with `browser` but run outside a bundle (no framework next to the binary): the pane says the browser is unavailable and why; no panic, and CEF is not initialized twice. Test: Task 3 `runtime_without_framework_is_an_error`.
2. Quitting with browser pages open, some hidden: no CEF helper process survives, and dropping a view after `shutdown` does not call into CEF. Check: Task 2 Step 7 (`pgrep` after ⌘Q / SIGTERM with two views).
3. Ending a session whose browser pane is hidden: its page closes and "Browser N pages" drops. Test: Task 4 `end_session_drops_its_hidden_browser`.
4. A redirect changes the address while you are typing in the bar: what you typed stays. Test: Task 3 `address_change_spares_a_focused_bar`.
5. ⌘⇧B at `MAX_PANES` (4 panes): the browser never replaces the focused session's pane; the replaced session stays in the open list. Test: Task 4 `browser_at_max_panes_spares_the_focused_session`.

---

### Task 1: BrowserView input fidelity

**Files:**
- Modify: `crates/wai-browser/src/keys.rs` (add `Edit`, `edit_command`)
- Modify: `crates/wai-browser/src/view.rs` (cursor, popup, mouse up outside, scale, Drop)

**Interfaces:**
- Produces: `pub(crate) enum Edit { Undo, Redo, Cut, Copy, Paste, SelectAll }`; `pub(crate) fn edit_command(k: &Keystroke) -> Option<Edit>`; `fn cursor_style(t: CursorType) -> CursorStyle`; `fn popup_bounds(rect: &Rect, view: Size<Pixels>) -> Bounds<Pixels>` (all in `wai-browser`, private to it).

- [ ] **Step 1: Write the failing tests**

In `keys.rs` tests:
```rust
#[test]
fn edit_shortcuts_become_frame_commands() {
    let k = |s| Keystroke::parse(s).unwrap();
    assert_eq!(edit_command(&k("cmd-c")), Some(Edit::Copy));
    assert_eq!(edit_command(&k("cmd-v")), Some(Edit::Paste));
    assert_eq!(edit_command(&k("cmd-x")), Some(Edit::Cut));
    assert_eq!(edit_command(&k("cmd-a")), Some(Edit::SelectAll));
    assert_eq!(edit_command(&k("cmd-z")), Some(Edit::Undo));
    assert_eq!(edit_command(&k("cmd-shift-z")), Some(Edit::Redo));
    assert_eq!(edit_command(&k("c")), None);
    assert_eq!(edit_command(&k("cmd-alt-c")), None);
    assert_eq!(edit_command(&k("ctrl-c")), None);
}
```
In `view.rs` tests:
```rust
#[test]
fn cef_cursors_map_to_gpui() {
    assert_eq!(cursor_style(CursorType::HAND), CursorStyle::PointingHand);
    assert_eq!(cursor_style(CursorType::IBEAM), CursorStyle::IBeam);
    assert_eq!(cursor_style(CursorType::CROSS), CursorStyle::Crosshair);
    assert_eq!(cursor_style(CursorType::EASTWESTRESIZE), CursorStyle::ResizeLeftRight);
    assert_eq!(cursor_style(CursorType::NORTHSOUTHRESIZE), CursorStyle::ResizeUpDown);
    assert_eq!(cursor_style(CursorType::COLUMNRESIZE), CursorStyle::ResizeColumn);
    assert_eq!(cursor_style(CursorType::ROWRESIZE), CursorStyle::ResizeRow);
    assert_eq!(cursor_style(CursorType::NOTALLOWED), CursorStyle::OperationNotAllowed);
    assert_eq!(cursor_style(CursorType::WAIT), CursorStyle::Arrow);
}

#[test]
fn popups_stay_inside_the_view() {
    let view = size(px(400.), px(300.));
    let r = |x, y, width, height| Rect { x, y, width, height };
    assert_eq!(popup_bounds(&r(10, 20, 100, 50), view), bounds(point(px(10.), px(20.)), size(px(100.), px(50.))));
    // Past the bottom-right corner: moved back in.
    assert_eq!(popup_bounds(&r(350, 280, 100, 50), view), bounds(point(px(300.), px(250.)), size(px(100.), px(50.))));
    // Negative origin: clamped to 0.
    assert_eq!(popup_bounds(&r(-5, -5, 100, 50), view).origin, point(px(0.), px(0.)));
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p wai-browser --features cef 2>&1 | tail -5`
Expected: compile errors, `edit_command` / `cursor_style` / `popup_bounds` not found.

- [ ] **Step 3: Implement**

- `edit_command`: only `platform` (⌘) set, plus `shift` for redo only; key c/v/x/a/z. The view's `on_key_down` runs it first: a hit calls the focused frame's `copy`/`paste`/`cut`/`select_all`/`undo`/`redo` (`browser.focused_frame()`), stops propagation and sends no key event.
- `cursor_style`: CEF's resize families map to the nearest GPUI resize cursor (E/W → `ResizeLeftRight`, N/S → `ResizeUpDown`, NE/SW → `ResizeUpRightDownLeft`, NW/SE → `ResizeUpLeftDownRight`); `GRAB`/`GRABBING` → `OpenHand`/`ClosedHand`; `CONTEXTMENU`, `ALIAS`, `COPY` → `ContextualMenu`, `DragLink`, `DragCopy`; anything else → `Arrow`. A `wrap_display_handler!` `on_cursor_change` stores it in `Shared::cursor: Cell<CursorStyle>`, wakes the view and returns 1; render puts `.cursor(style)` on the view's div.
- Popups: `RenderHandler::on_popup_show(show == 0)` clears `Shared::popup`; `on_popup_size` stores the rect; `on_paint` with `PaintElementType::POPUP` stores the frame (old frames go to `stale`, like the view's). Render draws the popup image absolutely at `popup_bounds(rect, view size)` over the page frame. CEF rect units are logical px.
- `on_mouse_up_out` for left, right and middle → the existing `mouse_up` (a drag released outside the view ends).
- Render: on a scale change call `was_resized()` after `notify_screen_info_changed()`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p wai-browser --features cef 2>&1 | tail -5`
Expected: `test result: ok`, the three new tests among them.

- [ ] **Step 5: Commit**

```bash
git add crates/wai-browser/src
git commit -m "chore: browser view edit commands, cursors and select popups"
```

### Task 2: Runtime handle, navigation and events; lazy start and isolation proof

**Files:**
- Modify: `crates/wai-browser/src/runtime.rs`, `crates/wai-browser/src/view.rs`, `crates/wai-browser/src/lib.rs`
- Modify: `crates/wai-browser/src/bin/wai-browser-spike.rs`
- Create: `crates/wai-browser/scripts/isolation-check.mjs`

**Interfaces:**
- Consumes: Task 1's view.
- Produces:
  - `#[derive(Clone)] pub struct Browsers(Rc<RefCell<Vec<Browser>>>)`; `Runtime::browsers(&self) -> Browsers`.
  - `pub fn start() -> Result<Runtime, String>` now loads the framework itself (`LibraryLoader::new(current_exe, false)`, kept in `Runtime`, dropped after `cef::shutdown`); `Err("Chromium framework not found next to <exe>")` when `load()` fails, before anything else runs.
  - `Runtime::shutdown` clears the list after `cef::shutdown()`; `impl Drop for BrowserView` calls `close_browser(1)` only while its browser is still in the list (a view dropped after shutdown never calls into CEF).
  - `BrowserView::new(browsers: Browsers, url: &str, window, cx)`.
  - `BrowserView::{load_url(&self, url: &str), go_back(&self), go_forward(&self), reload(&self)}`.
  - `pub enum BrowserEvent { Address(String), Nav { loading: bool, back: bool, forward: bool } }`; `impl EventEmitter<BrowserEvent> for BrowserView`.
  - `pub use view::{BrowserEvent, BrowserView, PAINTS}; pub use runtime::{Browsers, Runtime, start};`

- [ ] **Step 1: Implement the handle, navigation and events**

CEF callbacks run inside `do_message_loop_work`, outside any entity update: `on_address_change` (main frame only, `frame.is_main()`) and `LoadHandler::on_loading_state_change` push a `BrowserEvent` into `Shared::events: RefCell<Vec<BrowserEvent>>` and wake the view on the existing coalescing channel (rename `painted` → `wake`); the view's task drains `events` and `cx.emit`s each before `cx.notify()`. Nav methods call `Browser::go_back`/`go_forward`/`reload` and `main_frame().load_url`.

- [ ] **Step 2: Spike: lazy start and two views**

The spike opens its window(s) first and starts CEF 1 s later (`cx.spawn` + timer), as wai will. `SPIKE_VIEWS=2` opens two windows, one `BrowserView` each (same URL). It no longer loads the framework itself.

- [ ] **Step 3: Write `isolation-check.mjs <debug_port>`**

Node 22, no dependencies (global `fetch`, `WebSocket`, `node:http`): serve `<html>ok</html>` on `127.0.0.1:0`; list page targets from `http://127.0.0.1:<port>/json/list` (expect exactly 2, else FAIL); over each target's `webSocketDebuggerUrl` send `Page.navigate` to the server, wait 1 s, then `Runtime.evaluate`: first page `document.cookie = "wai=1"; document.cookie`, second page `document.cookie`. Expected: first `"wai=1"`, second `""`; prints `ok`, exits 0, else `FAIL: …` and exit 1. Timeout 60 s.

- [ ] **Step 4: Build the spike bundle**

Run: `SPIKE_FEATURES= crates/wai-browser/scripts/cef-dev.sh bundle 2>&1 | tail -2`
Expected: last line `target/debug/wai-browser-spike.app`.

- [ ] **Step 5: Isolation check**

Run: `SPIKE_VIEWS=2 target/debug/wai-browser-spike.app/Contents/MacOS/wai-browser-spike about:blank 2>spike.log & sleep 6; node crates/wai-browser/scripts/isolation-check.mjs $(grep -o 'debug_port=[0-9]*' spike.log | cut -d= -f2)`
Expected: `ok`.

- [ ] **Step 6: Playwright MCP regression**

Run: with one view on `https://example.com`, `node crates/wai-browser/scripts/mcp-check.mjs <port>`
Expected: `ok` (navigation through the reworked view still works for the agent).

- [ ] **Step 7: Quit leaves nothing**

Run: `pkill -TERM -f 'MacOS/wai-browser-spike( |$)'; sleep 3; pgrep -fl 'wai-browser-spike Helper' | wc -l`
Expected: `0`, and `spike.log` shows no crash after the signal.

- [ ] **Step 8: Commit**

```bash
git add crates/wai-browser
git commit -m "chore: browser runtime handle, navigation events and isolation check"
```

### Task 3: wai `browser` module: runtime global and BrowserPane

**Files:**
- Modify: `crates/wai/Cargo.toml` (dependency `wai-browser = { path = "../wai-browser" }`; feature `browser = ["wai-browser/cef"]`)
- Create: `crates/wai/src/browser.rs`
- Modify: `crates/wai/src/main.rs` (`mod browser;`; `wai_browser::install_app_protocol()` before `app.run` under the gate, logged on error)
- Modify: `crates/wai/src/workspace.rs:386` (quit hook: `browser::shutdown(cx)`)

**Interfaces:**
- Consumes: Task 2's `start`, `Runtime::browsers`, `BrowserView::{new, load_url, go_back, go_forward, reload}`, `BrowserEvent`.
- Produces (in `crate::browser`):
  - `pub(crate) fn normalize_url(input: &str) -> Option<String>`
  - `pub(crate) fn shutdown(cx: &mut App)` (no-op when CEF never started)
  - `pub(crate) struct BrowserPane { pub session: WeakEntity<ChatSession>, .. }` with `BrowserPane::new(session: WeakEntity<ChatSession>, window, cx) -> Self`, `fn focus(&self, window, cx)`, `fn unavailable(&self) -> Option<&SharedString>`.

- [ ] **Step 1: Write the failing tests** (in `browser.rs`)

```rust
#[test]
fn addresses_get_a_scheme() {
    assert_eq!(normalize_url("example.com").as_deref(), Some("https://example.com"));
    assert_eq!(normalize_url("  http://a.test/x ").as_deref(), Some("http://a.test/x"));
    assert_eq!(normalize_url("about:blank").as_deref(), Some("about:blank"));
    assert_eq!(normalize_url("localhost:3000/a").as_deref(), Some("http://localhost:3000/a"));
    assert_eq!(normalize_url("app.localhost").as_deref(), Some("http://app.localhost"));
    assert_eq!(normalize_url("127.0.0.1:5173").as_deref(), Some("http://127.0.0.1:5173"));
    assert_eq!(normalize_url("[::1]:8080").as_deref(), Some("http://[::1]:8080"));
    assert_eq!(normalize_url("   "), None);
}

#[gpui::test]
fn address_change_spares_a_focused_bar(cx: &mut TestAppContext) {
    // A BrowserPane in a test window (its page is Unavailable: no CEF in tests).
    // Type "loc" in the focused bar, then `on_address("https://x.test/", window, cx)`:
    // the bar still reads "loc". Blur it and repeat: it reads "https://x.test/".
}

#[gpui::test]
fn pane_without_cef_says_why(cx: &mut TestAppContext) {
    // Default build: `unavailable()` is Some("The browser is not in this build").
}

#[cfg(all(feature = "browser", target_os = "macos"))]
#[test]
fn runtime_without_framework_is_an_error() {
    // The test binary has no framework beside it.
    let err = wai_browser::start().err().expect("no framework");
    assert!(err.contains("framework"), "{err}");
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p wai browser:: 2>&1 | tail -5`
Expected: compile errors (`normalize_url`, `BrowserPane` not found).

- [ ] **Step 3: Implement `normalize_url`**

Trim; empty → `None`. Kept as typed: contains `://`, or starts with `about:`, `data:`, `file:`, `chrome:`. `http://` when the host (text before the first `/`, port stripped) is `localhost`, ends in `.localhost`, is an IPv4 address, or starts with `[`. Everything else `https://`. No search engine (spec is silent; Chromium's error page answers a bad host).

- [ ] **Step 4: Implement the runtime global and `BrowserPane`**

- `struct BrowserRuntime(Result<wai_browser::Runtime, SharedString>)`, `impl Global`. `fn browsers(cx: &mut App) -> Result<Browsers, SharedString>` starts it on first call (`start()` then `drive(cx)`), caches an error too (never initializes twice).
- `BrowserPane` holds `address: Entity<InputState>` (placeholder `"Enter an address"`), `page: Page` where `enum Page { #[cfg(gate)] Live(Entity<BrowserView>), Unavailable(SharedString) }`, `nav: (bool, bool, bool)` (loading, back, forward), and its subscriptions. New pages open `about:blank`.
- `PressEnter` → `normalize_url` → `load_url`; `BrowserEvent::Address(url)` → `on_address`: set the bar unless it is focused; `BrowserEvent::Nav` → store, `cx.notify()`.
- Render: a bar (`h_flex`, 6px gap): back (`ArrowLeft`), forward (`ArrowRight`), reload (`RotateCw`) ghost xsmall icon buttons, disabled when not possible, then the address input; under it the page (`flex_1`) or the unavailable text centred in `muted_foreground`.
- `focus`: the address bar while the page is `about:blank` or unavailable, else the view's focus handle.
- `shutdown(cx)`: when the global holds `Ok`, remove it and `Runtime::shutdown()`.

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p wai browser:: 2>&1 | tail -5` and `cargo test -p wai --features browser browser:: 2>&1 | tail -5`
Expected: both `test result: ok`.

- [ ] **Step 6: Commit**

```bash
git add crates/wai/Cargo.toml crates/wai/src/browser.rs crates/wai/src/main.rs crates/wai/src/workspace.rs Cargo.lock
git commit -m "chore: wai browser pane with address bar and lazy CEF runtime"
```

### Task 4: Workspace: `Pane::Browser` and ⌘⇧B

**Files:**
- Modify: `crates/wai/src/app.rs` (action `ToggleBrowser`; binding `("secondary-shift-b", ToggleBrowser, workspace)` only when the gate is on)
- Modify: `crates/wai/src/workspace.rs` (variant, `browsers` map, `toggle_browser`, `focus_pane` arm, render arm + `browser_pane` head, `end_session`)
- Modify: `crates/wai/src/topbar.rs:27` (`pane_title`: a browser pane shows its session's title)

**Interfaces:**
- Consumes: Task 3's `BrowserPane::{new, focus}`, `BrowserPane.session`.
- Produces: `Pane::Browser(Entity<BrowserPane>)`; `Workspace.browsers: HashMap<EntityId, Entity<BrowserPane>>` (key: the session entity's id); `fn toggle_browser(&mut self, _: &ToggleBrowser, window, cx)`; `pub(crate) fn browser_shown(&self, cx: &App) -> bool` (the focused pane is a browser, or the focused session's browser is in a pane).

- [ ] **Step 1: Write the failing tests** (workspace tests module; two sessions opened like `workspace_follows_the_focused_session`: `open`, `history_settings(2)`, `load_history`, `resume`)

```rust
#[gpui::test]
fn browser_opens_beside_its_session(cx) {
    // One session in pane 0, focused. toggle_browser →
    // panes == [Session, Browser], focused_pane == 1, browsers.len() == 1,
    // the pane's BrowserPane.session upgrades to that session.
}
#[gpui::test]
fn browser_toggle_hides_and_keeps_the_page(cx) {
    // toggle twice (the second from the focused browser pane) → panes == [Session],
    // browsers.len() == 1. Focus pane 0, toggle → the same Entity<BrowserPane> is shown again.
}
#[gpui::test]
fn each_session_gets_its_own_browser(cx) {
    // Sessions in panes 0 and 1: toggle from each → two different BrowserPane entities.
}
#[gpui::test]
fn browser_needs_a_session(cx) {
    // Only an empty pane: toggle → panes unchanged, browsers empty.
}
#[gpui::test]
fn end_session_drops_its_hidden_browser(cx) {
    // Open then hide the browser; end_session → browsers empty, no Pane::Browser.
    // Same with the browser shown: its pane goes too.
}
#[gpui::test]
fn browser_at_max_panes_spares_the_focused_session(cx) {
    // Four panes, a session focused at 0: toggle → pane 1 becomes the browser, pane 0 keeps
    // the session, the replaced session is still in `sessions`.
}
```

- [ ] **Step 2: Run them to verify they fail**

Run: `cargo test -p wai browser 2>&1 | tail -5`
Expected: compile errors (`toggle_browser`, `Pane::Browser` not found).

- [ ] **Step 3: Implement**

- `toggle_browser`: focused pane is `Pane::Browser` → `close_pane` on it. Else take the focused pane's session (none → return). Its browser shown in pane `ix` → `close_pane(ix)`. Else get or create its `BrowserPane` (`browsers` entry) and place it: first empty pane other than the focused one, else push to the right while `< MAX_PANES`, else the pane after the focused one (wrapping); then `focus_pane(ix)` and `cx.notify()`. No `save_state` change: browser panes are not saved.
- `focus_pane`: `Pane::Browser(p) => p.update(cx, |p, cx| p.focus(window, cx))`.
- Render arm → `self.browser_pane(ix, pane, cx)`: `aurora::card_bar` head like `extension_pane` (Lucide `Globe`, "Browser", a tag with `session_title`, × ghost xsmall `("browser-pane-close", ix)` tooltip "Hide browser (the page stays open)", guarded by `matches!(this.panes.get(ix), Some(Pane::Browser(_)))`), then the `BrowserPane` entity.
- `end_session`: remove the session's `browsers` entry; drop its browser pane if shown (before the session's own pane, with indices re-found after each removal).
- `on_action(cx.listener(Self::toggle_browser))` on the `Workspace` div.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p wai 2>&1 | tail -5`
Expected: `test result: ok` for the whole crate (the six new tests among them).

- [ ] **Step 5: Commit**

```bash
git add crates/wai/src/app.rs crates/wai/src/workspace.rs crates/wai/src/topbar.rs
git commit -m "chore: browser pane beside its session, toggled with cmd-shift-b"
```

### Task 5: Toolbar button, status item, sidebar globe

**Files:**
- Modify: `crates/wai/src/topbar.rs` (button after Terminal; hide entry `("wai.browser-toggle", "Browser")`)
- Modify: `crates/wai/src/bars.rs` (`browser_status`, item after usage, hide entry `("wai.browser", "Browser pages")`)
- Modify: `crates/wai/src/sidebar.rs` (`open_row`: globe after the title)

**Interfaces:**
- Consumes: Task 4's `browsers`, `browser_shown`, `toggle_browser`.
- Produces: `fn browser_status(pages: usize) -> Option<Status>` in `bars.rs`.

- [ ] **Step 1: Write the failing test** (bars tests)

```rust
#[test]
fn browser_status_counts_pages() {
    assert!(browser_status(0).is_none());
    assert_eq!(browser_status(1).unwrap().text, "Browser 1 page");
    assert_eq!(browser_status(3).unwrap().text, "Browser 3 pages");
}
```

- [ ] **Step 2: Run it to verify it fails**

Run: `cargo test -p wai browser_status 2>&1 | tail -5`
Expected: compile error, `browser_status` not found.

- [ ] **Step 3: Implement**

- `browser_status`: `Tone::Neutral`, tooltip `"Open browser pages, one per session"`. Item `bottom_item("bottombar-browser", &status, Some(Lucide::Globe), false, cx)` after usage, when `self.shown("wai.browser")`.
- Topbar: `tb_button("topbar-browser", Lucide::Globe, "Show/Hide Browser (⌘⇧B)", self.browser_shown(cx), cx)` → `toggle_browser`, between terminal and palette in `own_items`, only when the gate is on and `self.shown("wai.browser-toggle")`; its hide entry only when the gate is on.
- Sidebar: `Icon::new(Lucide::Globe).size(px(12.))` in `muted_foreground` after the title in `line_one`, when `self.browsers.contains_key(&session.entity_id())`, aria label "Has a browser".

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p wai 2>&1 | tail -5`
Expected: `test result: ok`.

- [ ] **Step 5: Commit**

```bash
git add crates/wai/src/topbar.rs crates/wai/src/bars.rs crates/wai/src/sidebar.rs
git commit -m "chore: browser toolbar button, pages status item and sidebar globe"
```

### Task 6: Dev wai.app with the browser; spec results

**Files:**
- Modify: `crates/wai-browser/scripts/cef-dev.sh` (`bundle` takes the app: `bundle spike` as today, `bundle wai` builds `cargo build -p wai --features browser` + `-p wai-browser --features cef --bin wai-browser-helper` and assembles `target/debug/wai.app`, id `dev.wai.browser`, helpers `wai Helper*.app`)
- Modify: `docs/superpowers/specs/2026-12-03-native-browser-design.md` (`## S1 results`)

- [ ] **Step 1: Build the dev bundle** (background, several minutes)

Run: `crates/wai-browser/scripts/cef-dev.sh bundle wai 2>&1 | tail -2`
Expected: last line `target/debug/wai.app`; `ls "target/debug/wai.app/Contents/Frameworks"` lists the framework and five `wai Helper*.app`.

- [ ] **Step 2: Smoke launch**

Run: `WAI_STATE_PATH=$(mktemp -d)/state.json target/debug/wai.app/Contents/MacOS/wai 2>wai-dev.log & sleep 8; ps -p $! -o pid= ; pgrep -fl 'wai Helper' | wc -l`
Expected: the pid is alive and `0` helpers (CEF is lazy: nothing starts until a browser opens). Then `kill -TERM $!` and the process exits within 3 s. The running `~/Applications/wai.app` is untouched.

- [ ] **Step 3: Record S1 results in the spec and commit**

`## S1 results`: what passed (tests, isolation `ok`, MCP `ok`, quit with no helpers, lazy start), what is left for the owner's manual check (open a session in the dev app, ⌘⇧B, browse localhost; log in on one session's page and see the other session logged out).

```bash
git add crates/wai-browser/scripts/cef-dev.sh docs/superpowers/specs/2026-12-03-native-browser-design.md
git commit -m "chore: dev wai.app bundle with the browser and S1 results"
```
