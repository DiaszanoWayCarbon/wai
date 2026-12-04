# Native browser (embedded Chromium) — design

Date: 2026-12-03. Status: approved direction, S0 spike next.

Mockup: `design/browser/browser.html` (untracked; copied from `/tmp/wai-mockups/browser/`). Three states: the agent tests in the browser, you take control, DevTools docked.

## Goal

Each agent session can have its own browser, a real Chromium inside wai, in a pane beside the session. The agent drives it with Playwright's tools; you watch live, take control (type a password, click around) and give it back; DevTools sits in the same pane, and the agent reads the same console.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Engine | Full Chromium via CEF, crate `cef` (tauri-apps/cef-rs) `=158.0.0` (Chromium 158), embedded in the bundle | Owner's choice (2026-12-03) over a CDP screencast of the system Chrome: smoother interaction, wai owns the browser |
| Rendering | Off-screen rendering (OSR). `on_paint` (CPU BGRA) into a GPUI image. Accelerated paint is dropped (S1): GPUI's `surface()` only takes NV12 CVPixelBuffers and CEF's IOSurface is BGRA; S0 measured 0 paints idle and a crisp 2x frame on the CPU path | A windowed CEF NSView would sit over GPUI's Metal layer: no clipping, popups under it, manual resize sync |
| Event loop | `external_message_pump`; `on_schedule_message_pump_work` schedules `do_message_loop_work` on GPUI's main thread | `multi_threaded_message_loop` is not available on macOS |
| NSApplication | At startup, before GPUI runs, add CEF's `CrAppProtocol`/`CrAppControlProtocol`/`CefAppProtocol` methods (`isHandlingSendEvent`, `setHandlingSendEvent:`) and a `sendEvent:` wrapper to the runtime class `GPUIApplication` (registered by gpui-fast in a `#[ctor]`, no `sendEvent:` of its own) | No fork of gpui-fast |
| Processes | One helper binary `wai-browser-helper`, copied into the five helper apps (`wai Helper`, `(GPU)`, `(Renderer)`, `(Plugin)`, `(Alerts)`) under `Contents/Frameworks`, next to `Chromium Embedded Framework.framework` | CEF's macOS layout; cef-rs `bundle-cef-app` shows it |
| Isolation | One browser per session, each with its own in-memory `RequestContext` (no cache path): own cookies and logins, gone when the session closes | The owner asked for "each session its own browser"; no profile lock between sessions |
| Agent control | wai passes each session a Playwright MCP server pointed at a per-session CDP proxy: `npx --prefix=/ -y @playwright/mcp@0.0.84 --cdp-endpoint ws://127.0.0.1:<port>/<token>`. The proxy (Orca's model) shows the agent only its session's page and can hold its commands | Reuses Playwright's tools; the proxy is what scopes and pauses |
| Take Control | The proxy holds the agent's input commands (and answers nothing) until Give Back; your mouse and keyboard go to the page | Mockup states 1 and 2 |
| DevTools | A second OSR browser showing the CEF inspector frontend for the page, docked at the bottom of the browser pane | Mockup state 3 |
| Platform | macOS arm64 only. Everything is `#[cfg(target_os = "macos")]` and behind the cargo feature `browser` on `wai` (off until S5) | CI and Windows build unchanged until packaging lands |
| wai-navegador | Superseded once S2 ships: sessions get the native browser's MCP instead; the extension is deprecated in the index | One browser story |

## UI (from the mockup, mapped to code)

- **Toolbar:** a capsule button "Show/Hide Browser ⌘⇧B" after Terminal (`topbar.rs`, action `ToggleBrowser` in `app.rs`, binding `secondary-shift-b`, free today).
- **Pane:** `Pane::Browser(Entity<BrowserPane>)` beside the session (`workspace.rs`, same "push beside if < `MAX_PANES`" pattern as `editor_pane`). Head: "Browser" + a tag with the session title + ×. Bar: back, forward, reload, address, DevTools (⌥⌘I), more.
- **Control strip:** "Claude is controlling this page [Take Control]" while the agent holds it; "You have control. Claude is waiting [Give Back to Claude]" while you do. The agent's name comes from the session.
- **Activity capsule:** "Claude is testing in the browser" / "You have the browser, Claude is waiting".
- **Status bar:** item `wai.browser`, "Browser N pages" (open browser pages across sessions), next to usage (`bars.rs`).
- **Sidebar:** a globe mark on rows of sessions that have a browser (`sidebar.rs` `open_row`).
- **Transcript:** the agent's browser tool calls already render as tool calls; no change.
- Browser panes are not restored between runs (like extension panes).

## Lifecycle

- CEF initializes once per wai process, lazily, the first time a browser is needed (not at launch: no cost for sessions without a browser). It shuts down in the existing `on_app_quit` hook.
- A session's browser is created when you open its pane or when its agent first connects to the proxy; it closes with the session.
- The proxy listens on `127.0.0.1:0`, one random token per session; a wrong token is refused at the WebSocket upgrade.

## Packaging (S5)

- The framework and helpers go into the bundle; size to be measured in S0 (CEF minimal archive is ~140 MB compressed). The updater's 512 MiB download cap (`update/download.rs`) holds.
- CI fetches the CEF distribution once per version (cached) with `export-cef-dir`, sets `CEF_PATH`, and signs the helpers with the app's identity.

## Slices

| Slice | Delivers | Done when |
|---|---|---|
| **S0 spike** | Crate `wai-browser`; CEF runs inside a GPUI window; a page renders and takes mouse, wheel and keys; Playwright MCP drives it over CDP; dev `.app` with helpers | The spike app shows example.com, scrolls and clicks; `mcp-check` navigates and snapshots it; numbers recorded (bundle size, cold start, memory, frame rate). **Owner decides go/no-go** |
| S1 pane | `Pane::Browser`, ⌘⇧B, address bar, per-session context, status item, globe | You browse localhost in a pane beside a session; two sessions keep separate logins |
| S2 agent | Per-session CDP proxy + Playwright MCP passed to sessions; control strip and activity text | The fake agent receives the server; a real Claude session navigates and clicks in its own pane only |
| S3 control | Take Control / Give Back | While you hold it, the agent's actions wait and resume after Give Back |
| S4 DevTools | Inspector docked in the pane | Console errors show in the pane and the agent's `console_messages` sees them |
| S5 ship | Bundle, CI, signing, feature on by default, navegador deprecated | A released wai has the browser; the updater installs it |

## Risks

1. CEF conformance on `GPUIApplication` and the external pump (S0 proves or kills it).
2. Playwright over CDP on CEF: `Target.createBrowserContext` and new-page creation may fail; the proxy may need to answer them (S0 measures, S2 handles).
3. OSR input fidelity: IME, select popups, drag and drop, cursors (S1 covers basics, IME later).
4. Bundle size and signing nested helpers in CI (S5).
5. Take Control vs agent timeouts: held commands may time out in Playwright; S3 decides hold vs error.

## Out of scope

Tabs inside a session's browser, browser extensions, downloads UI, mobile emulation, element picker, Windows/Linux, restoring browser pages across runs.

## S0 results

Measured 2026-12-03 on this Mac (arm64, debug build, CEF 158.0.0). This session had no Screen Recording or Accessibility permission, so the spike was driven in process (cargo feature `shot`, `SPIKE_STEPS`: GPUI `dispatch_event`/`dispatch_keystroke`, frames saved with `render_to_image`), and page state was checked over CDP. The owner has not checked a visible window yet.

| Measure | Result |
|---|---|
| Framework size | 340 MB (`Chromium Embedded Framework.framework`) |
| `.app` size | 343 MB (debug binaries) |
| Zipped (`ditto`) | 160 MB, under the updater's 512 MiB cap |
| Launch to first paint | 2.4–3.2 s cold, 0.26–1.3 s warm |
| Paints per second | 0 idle; one per wheel event while scrolling (~7/s at the driver's 150 ms step), ~2/s with a blinking caret. The 60 fps ceiling was not measured |
| Total RSS, one page | 926 MB summed over 7 processes (main 333 MB; shared framework pages counted in every process) |
| Playwright MCP 0.0.84 | Pass. `mcp-check.mjs`: snapshot, navigate to example.org, snapshot, then a click lands on iana.org. No `Target.createBrowserContext` error when it attaches to the existing page |
| Rendering | example.com is crisp at 2x (a 1200×801 window gives a 2400×1602 frame). A 700×500 resize gives a 1400×1000 frame and the page reflows |
| Input | Click navigates. Typed keys land with or without a prior click, and a click places the caret. The wheel scrolls in the right direction. `target=_blank` loads in the same view. ⌘Q exits 0 with the page focused |
| Quit | ⌘Q and SIGTERM leave no helper processes (SIGTERM takes up to ~5 s) |

**What failed or felt off**
- Select popups (`PaintElementType::POPUP`) are not drawn.
- Only single-UTF-16-unit text is sent: no IME or composed input.
- Cursors don't change, and drag and drop is not wired.
- Playwright's `browser_click` takes `target` (not `ref`).
- CDP also lists a `chrome-extension://…/background.js` service worker target. The S2 proxy must hide it from the agent.
- From the final review, not tried by hand:
  - ⌘C, ⌘V, ⌘X, ⌘A and ⌘Z are sent as plain keys. OSR has no Edit menu to turn them into commands, so they probably do nothing (S1: call the frame's `copy`/`paste`/`cut`/`select_all`/`undo`).
  - A drag released outside the view never sends `mouse_up` (S1).
- Security for S2 and S5:
  - CEF's own remote debugging port is open to every local process. The per-session token proxy only scopes the agent if that raw port is unreachable (S2: a pipe or an unguessable binding).
  - The spike runs with `no_sandbox`. Turn the sandbox back on together with signing (S5).
- Correction to Decisions: CEF checks only `CrAppProtocol`/`CrAppControlProtocol`. `CefAppProtocol` was dropped, because the framework never references it.

**Risks**
1. CEF on `GPUIApplication` with the external pump: **closed**. It initializes, renders, takes input and shuts down cleanly.
2. Playwright over CDP: **mostly closed**. Attaching, snapshots, navigation and clicks work. New-page and browser-context creation were not exercised and stay open for S2.
3. OSR input fidelity: **open**. The basics work; popups, IME, cursors and drag and drop are still S1 and later.
4. Bundle size and signing: size **known** (160 MB zipped). Signing nested helpers in CI is **open** (S5).
5. Take Control vs agent timeouts: **open** (S3).

## S1 results

Measured 2026-12-03 on this Mac (debug build, CEF 158.0.0), without Screen Recording or Accessibility permission, so nothing below was clicked in a visible window.

**Passed**
- `cargo test -p wai-browser --features cef --lib`: 9 passed. `cargo test -p wai`: 940 passed, including seven workspace tests for the browser pane:
  - it opens beside its session;
  - hiding keeps the page;
  - each session has its own page;
  - a pane without a session gets no browser;
  - `end_session` drops the session's page;
  - at four panes it spares both the focused session and the editor.
- Isolation check: a cookie set on one session's page is not visible on another's (`ok`). Run with the shared context it fails, as it should.
- `mcp-check.mjs` still drives the page over CDP (`ok`).
- Lazy start: the dev `wai.app` runs with 0 `wai Helper` processes until a browser opens. SIGTERM exits it in under 1 s and leaves no helpers.
- `crates/wai-browser/scripts/cef-dev.sh bundle wai` builds `target/debug/wai.app` (id `dev.wai.browser`).
- Rendering stays CPU (`on_paint`). Accelerated paint is not in S1.

**Owner's manual check**
1. Quit the installed wai, or launch the dev app from a terminal with `WAI_STATE_PATH` set. Without `TERM`, wai loads the cached login-shell environment, and its `WAI_STATE_PATH` replaces yours.
2. Open `target/debug/wai.app`, open a session and press ⌘⇧B: the page opens beside the session.
3. Browse to a localhost app. Type, click, scroll, and try ⌘C/⌘V and a select dropdown.
4. Log in on one session's page, open a second session's browser and see it logged out.

## S2–S5 results

Measured 2026-12-03 on this Mac (CEF 158.0.0). As in S1, nothing was clicked in a visible window: this session has no Screen Recording or Accessibility permission.

**Passed**
- Agent (S2):
  - every new, forked and restored session gets the `browser` MCP server (Playwright MCP 0.0.84) with its own proxy endpoint, and wai-navegador's server is skipped;
  - in the packaged release `wai.app`, a real Claude session started its Playwright MCP against that endpoint. Through the same endpoint, `mcp-check.mjs` opened the session's pane, navigated, snapshotted and clicked, and saw one tab;
  - workspace tests: tokens differ per session, an unknown token is refused, an agent connecting first opens the pane, and leaving clears the strip.
- Control (S3): Take Control pauses the agent's socket (`Proxy::hold`), and Give Back resumes it. An agent that disconnects drops the hold. The strip reads "X is controlling this page" / "You have control. X is waiting".
- DevTools (S4):
  - ⌥⌘I docks CEF's own inspector (`http://127.0.0.1:<port>/devtools/inspector.html?ws=…`) in the bottom 38% of the pane. The spike's frame shows Elements connected;
  - through the proxy, the agent's `browser_console_messages` returns a page's `console.error`.
- Ship (S5):
  - Sandbox: on. Every helper (GPU, utility, renderer) reports `sandbox_check` = 1 and runs with `--seatbelt-client`, both in the spike and in the packaged app.
  - Feature: `browser` is on by default (macOS only; on Windows it turns nothing on).
  - Packaging: `cef-dev.sh release` writes the framework and five helper apps to `target/release/cef`, and `cargo packager` copies them into the bundle. CI fetches CEF once per version (cache key `cef-158.0.0`).
- Size of the release build:

| Measure | Result |
|---|---|
| `wai.app` | 398 MB |
| Zipped (`ditto`, what the updater downloads) | 166 MB, under the 512 MiB cap |
| DMG | 165 MB |
| Quit | SIGTERM exits the packaged app in 2 s and leaves no helpers |

**Not done**
- Signing: the repository has no Apple identity, so the app and its helpers ship unsigned, as before.
- Claude's own browser tool calls were not exercised: its permission card needs a person. The endpoint it was given was driven by the same Playwright MCP version.
- Still from S0/S1: IME, drag and drop, and accelerated paint.
- The raw debug port is still open on 127.0.0.1, and each token is in its MCP server's argv (`ps`). The proxy keeps agents off each other's pages by accident, not against an agent that sets out to cross: any agent with a shell already runs as you. Closing it means `--remote-debugging-pipe` or the proxy in front of the port.
