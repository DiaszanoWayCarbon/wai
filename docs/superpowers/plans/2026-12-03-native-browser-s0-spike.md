# Native browser S0 (CEF spike) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Prove that a full Chromium (CEF) runs inside a GPUI window on macOS, renders a page into a GPUI element, takes mouse/wheel/keys, and is driven by Playwright MCP over CDP; record the numbers the owner needs for go/no-go.

**Architecture:** New crate `crates/wai-browser` wrapping the `cef` crate behind an optional `cef` feature (without it the crate is empty, so CI and Windows are unaffected). A spike binary opens a gpui-kit window with one off-screen-rendered browser. CEF runs on GPUI's main thread through the external message pump; `GPUIApplication` gets CEF's NSApplication protocol methods at runtime.

**Tech Stack:** Rust 2024, `cef =158.0.0` (Chromium 158), `gpui-kit =0.9.0` (gpui-fast 0.1.13), `objc2`, `export-cef-dir`/`bundle-cef-app` 158.0.0, Node `npx @playwright/mcp@0.0.84`.

**Spec:** `docs/superpowers/specs/2026-12-03-native-browser-design.md`

## Global Constraints

- macOS arm64 only: every CEF/objc2 item is `#[cfg(target_os = "macos")]`; objc2 deps are `[target.'cfg(target_os = "macos")'.dependencies]`.
- `cef` is optional (`features = { cef = ["dep:cef"] }`); `cargo build --workspace` and `cargo clippy --workspace` without features must not download CEF.
- `crates/wai` does not depend on `wai-browser` in S0.
- CEF distribution lives at `$HOME/.local/share/cef` (`CEF_PATH`), never inside the repo.
- Build in this worktree's own `target/` (never `wai/target`); `cargo clean` at the end (disk is nearly full).
- Commits: `chore:` (spike, no release), no scope, no Co-Authored-By. Stay on branch `feat/native-browser`; do not merge or push to `development`/`main`.
- Code and docs in English; no comments beyond what the codebase does.

## Review Focus

1. Window resize and Retina scale: the page re-renders at the new size and scale, never stretched or blurry (Task 5 check).
2. Quit while a page loads: no hang, no orphan `Helper` processes (Task 6 check).
3. Debug port already taken: a free port is picked, never a fixed one (Task 4).
4. App shortcuts while the page has focus: ⌘Q still quits (Task 6 check).
5. A `target=_blank` link: no crash; it opens in the same browser (Task 5, `on_before_popup`).

---

### Task 1: Crate, CEF distribution, helper binary

**Files:**
- Modify: `Cargo.toml` (workspace `members`)
- Create: `crates/wai-browser/Cargo.toml`, `crates/wai-browser/src/lib.rs`, `crates/wai-browser/src/bin/wai-browser-helper.rs`, `crates/wai-browser/scripts/cef-dev.sh`

**Interfaces:**
- Produces: crate `wai_browser`; feature `cef`; bin `wai-browser-helper` (`required-features = ["cef"]`); `scripts/cef-dev.sh fetch` installs CEF 158 at `$HOME/.local/share/cef`.

- [ ] **Step 1:** `crates/wai-browser/Cargo.toml`: `cef = { version = "=158.0.0", optional = true, default-features = false, features = ["build-util"] }` (sandbox off in S0), `gpui-kit = { workspace = true }`, macOS-only `objc2`, `objc2-foundation`, `objc2-app-kit` at the versions already in `Cargo.lock`; `[package.metadata.cef.bundle] helper_name = "wai-browser-helper"`.
- [ ] **Step 2:** `wai-browser-helper.rs` = cef-rs `examples/cefsimple/src/bin/cefsimple_helper.rs` without the sandbox block (`LibraryLoader::new(&current_exe, true).load()`, `api_hash(sys::CEF_API_VERSION_LAST, 0)`, `execute_process`).
- [ ] **Step 3:** `cef-dev.sh fetch`: `cargo install export-cef-dir@=158.0.0 --locked` if missing, then `export-cef-dir --force "$HOME/.local/share/cef"`; prints the `CEF_PATH`/`DYLD_FALLBACK_LIBRARY_PATH` exports.
- [ ] **Step 4: Verify**
  Run: `cargo build -p wai-browser` → builds, no CEF download (check `target/debug/build` has no `cef-dll-sys`).
  Run: `scripts/cef-dev.sh fetch && CEF_PATH=$HOME/.local/share/cef cargo build -p wai-browser --features cef --bin wai-browser-helper` → builds.
- [ ] **Step 5: Commit** `chore: add the wai-browser crate with the CEF helper`

### Task 2: Dev bundle

**Files:**
- Modify: `crates/wai-browser/scripts/cef-dev.sh` (add `bundle`)
- Create: `crates/wai-browser/src/bin/wai-browser-spike.rs` (stub `fn main` that only loads the library and exits 0; Task 6 fills it)

**Interfaces:**
- Produces: `scripts/cef-dev.sh bundle` → `target/debug/wai-browser-spike.app` with `Contents/Frameworks/Chromium Embedded Framework.framework` and the five helper apps `wai-browser-spike Helper{, (GPU), (Renderer), (Plugin), (Alerts)}.app`.

- [ ] **Step 1:** `bundle` builds both bins with `--features cef` and runs `bundle-cef-app` (`cargo install cef@=158.0.0 --bin bundle-cef-app --features build-util --locked` if missing; read its `--help` for the name/output flags).
- [ ] **Step 2: Verify**
  Run: `ls "target/debug/wai-browser-spike.app/Contents/Frameworks"` → the framework and five helper apps.
  Run: `plutil -extract LSUIElement raw "…/wai-browser-spike Helper (GPU).app/Contents/Info.plist"` → `true`.
  Run: `open -W target/debug/wai-browser-spike.app; echo $?` → `0` (library loads from the bundle).
  Record `du -sh` of the framework and of the `.app`, and the size of `ditto -c -k --keepParent` of the `.app`.
- [ ] **Step 3: Commit** `chore: bundle the CEF spike app for development`

### Task 3: CEF protocols on GPUIApplication

**Files:**
- Create: `crates/wai-browser/src/mac_app.rs`
- Test: same file, `#[cfg(test)] mod tests`

**Interfaces:**
- Consumes: the `GPUIApplication` class (registered by gpui-fast-macos in a `#[ctor]`); cef's `application_mac` protocols.
- Produces: `pub fn install_app_protocol() -> Result<(), String>`. Call after `LibraryLoader::load()` and before `gpui_kit::application()`. Adds to `GPUIApplication` (with `class_addMethod`; a registered class takes no new ivars, so the flag is a `static AtomicBool`, NSApp being a singleton): `isHandlingSendEvent`, `setHandlingSendEvent:`, a `sendEvent:` that sets the flag, calls `NSApplication`'s `sendEvent:` (super) and restores it; then `class_addProtocol` for `CrAppProtocol`, `CrAppControlProtocol`, `CefAppProtocol`. Idempotent (second call returns `Ok`).

- [ ] **Step 1: Write the failing test** (skips with `eprintln!("SKIPPED: CEF_PATH not set")` like `navegador_mcp_reaches_new_session`)

```rust
#[test]
fn gpui_application_speaks_cef() {
    let Some(_loader) = load_from_cef_path() else { return eprintln!("SKIPPED: CEF_PATH not set") };
    install_app_protocol().unwrap();
    install_app_protocol().unwrap();
    let class = AnyClass::get(c"GPUIApplication").unwrap();
    assert!(class.responds_to(sel!(isHandlingSendEvent)));
    assert!(class.responds_to(sel!(setHandlingSendEvent:)));
    for name in [c"CrAppProtocol", c"CrAppControlProtocol", c"CefAppProtocol"] {
        assert!(class.conforms_to(AnyProtocol::get(name).unwrap()), "{name:?}");
    }
}
```

- [ ] **Step 2:** Run `CEF_PATH=$HOME/.local/share/cef cargo test -p wai-browser --features cef gpui_application_speaks_cef` → FAIL (no `install_app_protocol`).
- [ ] **Step 3:** Implement `install_app_protocol` and the test helper `load_from_cef_path() -> Option<LibraryLoader>` (loads `$CEF_PATH/Chromium Embedded Framework.framework`). The test must reference a `gpui_kit` symbol so the linker keeps gpui-fast-macos and its `#[ctor]` registers `GPUIApplication`.
- [ ] **Step 4:** Run the test → PASS.
- [ ] **Step 5: Commit** `chore: teach GPUIApplication CEF's NSApplication protocols`

### Task 4: Runtime and message pump

**Files:**
- Create: `crates/wai-browser/src/runtime.rs`

**Interfaces:**
- Produces:
  - `pub struct RuntimeOptions { pub helper: PathBuf, pub framework_dir: PathBuf, pub main_bundle: PathBuf }`
  - `pub struct Runtime { pub debug_port: u16, .. }`
  - `pub fn start(opts: RuntimeOptions) -> Result<Runtime, String>`: `Settings { windowless_rendering_enabled, external_message_pump, no_sandbox, remote_debugging_port: free_port(), root_cache_path: $TMPDIR/wai-browser-<pid>, browser_subprocess_path, framework_dir_path, main_bundle_path }`; an `App` whose browser-process handler's `on_schedule_message_pump_work(delay_ms)` stores the next due time.
  - `pub fn drive(&self, cx: &mut gpui::App)`: a foreground task that calls `do_message_loop_work()` when due, and at least every 33 ms.
  - `pub fn shutdown(self)`: closes browsers, pumps until they are gone, `cef::shutdown()`.
  - `fn free_port() -> u16`: bind `127.0.0.1:0`, read the port, drop the listener.

- [ ] **Step 1: Write the failing test** `free_port_is_usable`: `let p = free_port(); assert!(p >= 1024); TcpListener::bind(("127.0.0.1", p)).unwrap();`
- [ ] **Step 2:** Run `cargo test -p wai-browser --features cef free_port_is_usable` → FAIL.
- [ ] **Step 3:** Implement `runtime.rs`.
- [ ] **Step 4:** Run the test → PASS. `start`/`drive`/`shutdown` are verified by Task 6.
- [ ] **Step 5: Commit** `chore: run CEF on GPUI's main thread with the external pump`

### Task 5: Off-screen browser view

**Files:**
- Create: `crates/wai-browser/src/view.rs`, `crates/wai-browser/src/keys.rs`

**Interfaces:**
- Consumes: `Runtime` (Task 4).
- Produces:
  - `pub struct BrowserView` (a GPUI entity, `impl Render`).
  - `pub fn new(runtime: &Runtime, url: &str, window: &mut Window, cx: &mut Context<BrowserView>) -> BrowserView`: `browser_host_create_browser_sync` with `WindowInfo { windowless_rendering_enabled: 1, .. }`, `BrowserSettings { windowless_frame_rate: 60, .. }`, its own `request_context_create_context(RequestContextSettings::default())` (empty cache path = in-memory).
  - Render handler: `view_rect` = last laid-out bounds in logical px; `screen_info` = the window's scale factor; `on_paint` (CPU BGRA, `PaintElementType::VIEW`) → `Arc<RenderImage>` stored in shared state, then the entity is notified; render = `img(ImageSource::Render(frame))` filling the bounds; bounds change → `host.was_resized()`; scale change → `host.notify_screen_info_changed()`.
  - Life-span handler `on_before_popup` → load the popup URL in this browser and cancel the popup.
  - Input: mouse move/down/up → `send_mouse_move_event`/`send_mouse_click_event` (and `set_focus(1)` on down); scroll → `send_mouse_wheel_event` (pixel deltas); keys → `keys::key_events`.
  - `pub fn key_events(keystroke: &gpui::Keystroke) -> Vec<cef::KeyEvent>` in `keys.rs`: RAWKEYDOWN, CHAR (when the key prints), KEYUP; `windows_key_code` for letters, digits, `enter` 0x0D, `backspace` 0x08, `tab` 0x09, `escape` 0x1B, arrows 0x25–0x28, `delete` 0x2E; `native_key_code` = the macOS virtual key code (Chromium on macOS reads it: `a` 0x00, `enter` 0x24, `backspace` 0x33, `tab` 0x30, `escape` 0x35, `delete` 0x75, arrows 0x7B–0x7E); `modifiers` from shift/ctrl/alt/cmd.

- [ ] **Step 1: Write the failing test** in `keys.rs`:

```rust
#[test]
fn letters_and_enter_become_cef_key_events() {
    let a = key_events(&Keystroke::parse("a").unwrap());
    assert_eq!(a.iter().map(|e| e.type_).collect::<Vec<_>>(), [KeyEventType::RAWKEYDOWN, KeyEventType::CHAR, KeyEventType::KEYUP]);
    assert_eq!(a[0].windows_key_code, 0x41);
    assert_eq!(a[1].character, 'a' as u16);
    let enter = key_events(&Keystroke::parse("enter").unwrap());
    assert_eq!(enter[0].windows_key_code, 0x0D);
    assert_eq!(enter[0].native_key_code, 0x24);
    let shift_a = key_events(&Keystroke::parse("shift-a").unwrap());
    assert_eq!(shift_a[1].character, 'A' as u16);
}
```

- [ ] **Step 2:** Run `cargo test -p wai-browser --features cef letters_and_enter` → FAIL.
- [ ] **Step 3:** Implement `keys.rs`, then `view.rs`.
- [ ] **Step 4:** Run the test → PASS. Rendering and input are verified in Task 6.
- [ ] **Step 5: Commit** `chore: render a CEF browser off screen in a GPUI view`

### Task 6: Spike app, end to end

**Files:**
- Modify: `crates/wai-browser/src/bin/wai-browser-spike.rs`

**Interfaces:**
- Consumes: Tasks 3–5.
- Produces: an app that loads the library from its bundle, calls `install_app_protocol`, `start`s the runtime, prints `debug_port=<port>` and per-second `paints=<n>` to stderr, opens a 1200×800 window with one `BrowserView` on `https://example.com`, and calls `shutdown` on quit.

- [ ] **Step 1:** Implement; `scripts/cef-dev.sh bundle`.
- [ ] **Step 2: Verify render and input** (run the binary inside the bundle so stderr shows: `target/debug/wai-browser-spike.app/Contents/MacOS/wai-browser-spike`)
  - The page shows "Example Domain"; `screencapture -x /tmp/spike-1.png` and look at it.
  - Clicking "More information…" navigates; wheel scrolls; typing works in a `data:text/html,<input autofocus>` page.
  - Resize the window and move it to a non-Retina display if one is available: crisp, correct size.
  - A `data:text/html,<a target=_blank href=https://example.org>x</a>` click opens example.org in the same view.
  - ⌘Q with the page focused quits; then `pgrep -fl "wai-browser-spike Helper"` prints nothing.
  - Record: launch-to-first-paint (stderr timestamps), steady `paints=` while scrolling, total RSS (`ps -o rss= -p` over the app and its helpers).
- [ ] **Step 3: Commit** `chore: spike app shows a CEF page inside GPUI`

### Task 7: Playwright MCP over CDP

**Files:**
- Create: `crates/wai-browser/scripts/mcp-check.mjs`

**Interfaces:**
- Consumes: the running spike and its `debug_port`.
- Produces: `node scripts/mcp-check.mjs <port>` exits 0 when Playwright MCP drives the spike's page.

- [ ] **Step 1:** The script spawns `npx --prefix=/ -y @playwright/mcp@0.0.84 --cdp-endpoint http://127.0.0.1:<port>`, speaks MCP over stdio (`initialize`, `notifications/initialized`), calls `browser_snapshot` (expects `Example Domain`), `browser_navigate` to `https://example.org` and `browser_snapshot` again (expects `Example Domain` and the new URL), then `browser_click` on the "More information" link. Prints each tool result's first line; exits 1 on any error result.
- [ ] **Step 2: Verify** with the spike running: `node scripts/mcp-check.mjs <port>` → exit 0, and the spike window shows each navigation. If Playwright fails (for example on `Target.createBrowserContext`), record the exact error; do not work around it in S0.
- [ ] **Step 3: Commit** `chore: check Playwright MCP drives the CEF spike over CDP`

### Task 8: Results and gate

**Files:**
- Modify: `docs/superpowers/specs/2026-12-03-native-browser-design.md` (append `## S0 results`)

- [ ] **Step 1:** Append a table: framework size, `.app` size, zipped size, launch-to-first-paint, steady paints per second while scrolling, total RSS with one page, Playwright result (pass or the exact error), what failed or felt off (input, scale, popups), and the risks from the spec that are now closed or still open.
- [ ] **Step 2:** `cargo clean` in this worktree.
- [ ] **Step 3: Commit** `chore: record the CEF spike results`
- [ ] **Step 4:** Stop. The owner decides go/no-go for S1.
