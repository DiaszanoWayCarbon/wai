//! A session's own Chromium page, in a pane beside it (`browser` feature, macOS).

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
#[cfg(all(feature = "browser", target_os = "macos"))]
use wai_browser::{BrowserEvent, BrowserView, Browsers};

use wai_agent::McpServer;

use crate::chat::ChatSession;

/// Whether this build has the browser: ⌘⇧B is bound only then.
pub(crate) const BUILT: bool = cfg!(all(feature = "browser", target_os = "macos"));

/// A session's proxy token: 32 hex characters.
pub(crate) fn token() -> String {
    use std::hash::{BuildHasher as _, RandomState};
    let state = RandomState::new();
    format!("{:016x}{:016x}", state.hash_one(0u8), state.hash_one(1u8))
}

/// The Playwright MCP server that drives a session's page through the proxy.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
pub(crate) fn server(port: u16, token: &str) -> McpServer {
    let fixed = [
        "--prefix=/",
        "-y",
        "@playwright/mcp@0.0.84",
        "--cdp-endpoint",
    ];
    let endpoint = format!("ws://127.0.0.1:{port}/{token}");
    McpServer {
        name: "browser".into(),
        command: "npx".into(),
        args: fixed
            .map(String::from)
            .into_iter()
            .chain([endpoint])
            .collect(),
        env: Vec::new(),
    }
}

/// The agents' proxy, once `Workspace::serve_browser` started it.
#[cfg(all(feature = "browser", target_os = "macos"))]
pub(crate) struct BrowserProxy(pub wai_browser::Proxy);

#[cfg(all(feature = "browser", target_os = "macos"))]
impl Global for BrowserProxy {}

/// Adds the session's browser server, when the proxy runs.
pub(crate) fn with_browser(_mcp: &mut Vec<McpServer>, _token: &str, _cx: &App) {
    #[cfg(all(feature = "browser", target_os = "macos"))]
    if let Some(proxy) = _cx.try_global::<BrowserProxy>() {
        _mcp.push(server(proxy.0.port(), _token));
    }
}

/// What the address bar loads: a scheme added when it has none, `http` for local hosts. No search
/// engine: Chromium's error page answers a bad host.
pub(crate) fn normalize_url(input: &str) -> Option<String> {
    let typed = input.trim();
    if typed.is_empty() {
        return None;
    }
    let has_scheme = typed.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    if has_scheme
        || ["about:", "data:", "file:", "chrome:"]
            .iter()
            .any(|p| typed.starts_with(p))
    {
        return Some(typed.to_string());
    }
    let host = typed.split('/').next().unwrap_or(typed);
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    let local = host.starts_with('[')
        || name == "localhost"
        || name.ends_with(".localhost")
        || name.parse::<std::net::Ipv4Addr>().is_ok();
    Some(format!(
        "{}://{typed}",
        if local { "http" } else { "https" }
    ))
}

/// CEF, started on the first page; an error is kept too, so CEF never initializes twice.
#[cfg(all(feature = "browser", target_os = "macos"))]
struct BrowserRuntime(Result<wai_browser::Runtime, SharedString>);

#[cfg(all(feature = "browser", target_os = "macos"))]
impl Global for BrowserRuntime {}

#[cfg(all(feature = "browser", target_os = "macos"))]
fn browsers(cx: &mut App) -> Result<Browsers, SharedString> {
    if !cx.has_global::<BrowserRuntime>() {
        let started = wai_browser::start().map(|mut runtime| {
            runtime.drive(cx);
            runtime
        });
        if let Err(e) = &started {
            eprintln!("wai: the browser cannot start: {e}");
        }
        cx.set_global(BrowserRuntime(started.map_err(SharedString::from)));
    }
    match &cx.global::<BrowserRuntime>().0 {
        Ok(runtime) => Ok(runtime.browsers()),
        Err(e) => Err(e.clone()),
    }
}

/// Closes every page and shuts CEF down, from the quit hook. Nothing when CEF never started.
pub(crate) fn shutdown(_cx: &mut App) {
    #[cfg(all(feature = "browser", target_os = "macos"))]
    {
        let cx = _cx;
        if cx.has_global::<BrowserRuntime>() {
            if let Ok(runtime) = cx.remove_global::<BrowserRuntime>().0 {
                runtime.shutdown();
            }
            cx.set_global(BrowserRuntime(Err("The browser has shut down".into())));
        }
    }
}

/// A session's page and its address bar.
pub(crate) struct BrowserPane {
    pub session: WeakEntity<ChatSession>,
    address: Entity<InputState>,
    page: Page,
    /// The page is about:blank: focus goes to the address bar.
    #[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
    blank: bool,
    /// Loading, can go back, can go forward.
    nav: (bool, bool, bool),
    _subscriptions: Vec<Subscription>,
}

enum Page {
    #[cfg(all(feature = "browser", target_os = "macos"))]
    Live(Entity<BrowserView>),
    Unavailable(SharedString),
}

#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
enum Nav {
    Load(String),
    Back,
    Forward,
    Reload,
}

impl BrowserPane {
    pub(crate) fn new(
        session: WeakEntity<ChatSession>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("Enter an address"));
        let mut subscriptions = vec![cx.subscribe_in(
            &address,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.submit(window, cx);
                }
            },
        )];
        let page = Self::page(&mut subscriptions, window, cx);
        Self {
            session,
            address,
            page,
            blank: true,
            nav: (false, false, false),
            _subscriptions: subscriptions,
        }
    }

    #[cfg(all(feature = "browser", target_os = "macos"))]
    fn page(
        subscriptions: &mut Vec<Subscription>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Page {
        let browsers = match browsers(cx) {
            Ok(browsers) => browsers,
            Err(why) => {
                return Page::Unavailable(format!("The browser is unavailable: {why}").into());
            }
        };
        let view = cx.new(|cx| BrowserView::new(browsers, "about:blank", window, cx));
        subscriptions.push(cx.subscribe_in(
            &view,
            window,
            |this, _, event: &BrowserEvent, window, cx| match event {
                BrowserEvent::Address(url) => this.on_address(url, window, cx),
                BrowserEvent::Nav {
                    loading,
                    back,
                    forward,
                } => {
                    this.nav = (*loading, *back, *forward);
                    cx.notify();
                }
            },
        ));
        Page::Live(view)
    }

    #[cfg(not(all(feature = "browser", target_os = "macos")))]
    fn page(_: &mut Vec<Subscription>, _: &mut Window, _: &mut Context<Self>) -> Page {
        Page::Unavailable("The browser is not in this build".into())
    }

    /// The page moved: the bar follows, unless the user is typing in it.
    #[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
    fn on_address(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.blank = url == "about:blank";
        if self.address.read(cx).focus_handle(cx).is_focused(window) {
            return;
        }
        let shown = if self.blank { "" } else { url };
        self.address
            .update(cx, |s, cx| s.set_value(shown, window, cx));
    }

    /// Enter in the address bar: load what was typed and hand focus to the page, as browsers
    /// do, so redirects show in the bar.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = normalize_url(&self.address.read(cx).value()) else {
            return;
        };
        self.navigate(Nav::Load(url), cx);
        match &self.page {
            #[cfg(all(feature = "browser", target_os = "macos"))]
            Page::Live(view) => window.focus(&view.read(cx).focus_handle(), cx),
            _ => window.blur(cx),
        }
    }

    fn navigate(&self, nav: Nav, cx: &App) {
        #[cfg(all(feature = "browser", target_os = "macos"))]
        if let Page::Live(view) = &self.page {
            let view = view.read(cx);
            match nav {
                Nav::Load(url) => view.load_url(&url),
                Nav::Back => view.go_back(),
                Nav::Forward => view.go_forward(),
                Nav::Reload => view.reload(),
            }
        }
        #[cfg(not(all(feature = "browser", target_os = "macos")))]
        let _ = (nav, cx);
    }

    /// The address bar on a blank or unavailable page, else the page.
    pub(crate) fn focus(&self, window: &mut Window, cx: &mut App) {
        let target = match &self.page {
            #[cfg(all(feature = "browser", target_os = "macos"))]
            Page::Live(view) if !self.blank => view.read(cx).focus_handle(),
            _ => self.address.read(cx).focus_handle(cx),
        };
        window.focus(&target, cx);
    }

    /// CEF's debug port and the page's target id, once CEF told it.
    #[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
    pub(crate) fn upstream(&self, _cx: &App) -> Option<(u16, String)> {
        #[cfg(all(feature = "browser", target_os = "macos"))]
        if let Page::Live(view) = &self.page {
            let runtime = _cx.try_global::<BrowserRuntime>()?.0.as_ref().ok()?;
            return view.read(_cx).target_id().map(|t| (runtime.debug_port, t));
        }
        None
    }

    pub(crate) fn unavailable(&self) -> Option<&SharedString> {
        match &self.page {
            Page::Unavailable(why) => Some(why),
            #[cfg(all(feature = "browser", target_os = "macos"))]
            Page::Live(_) => None,
        }
    }
}

impl Render for BrowserPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (_, back, forward) = self.nav;
        let live = self.unavailable().is_none();
        let button = |id: &'static str, icon: Lucide, tip: &'static str, enabled: bool| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(tip)
                .accessibility_label(tip)
                .disabled(!enabled)
        };
        let bar = h_flex()
            .gap(px(6.))
            .p(px(6.))
            .child(
                button("browser-back", Lucide::ArrowLeft, "Back", back)
                    .on_click(cx.listener(|this, _, _, cx| this.navigate(Nav::Back, cx))),
            )
            .child(
                button("browser-forward", Lucide::ArrowRight, "Forward", forward)
                    .on_click(cx.listener(|this, _, _, cx| this.navigate(Nav::Forward, cx))),
            )
            .child(
                button("browser-reload", Lucide::RotateCw, "Reload", live)
                    .on_click(cx.listener(|this, _, _, cx| this.navigate(Nav::Reload, cx))),
            )
            .child(Input::new(&self.address).small().flex_1());
        let page = match &self.page {
            #[cfg(all(feature = "browser", target_os = "macos"))]
            Page::Live(view) => div().flex_1().min_h_0().w_full().child(view.clone()),
            Page::Unavailable(why) => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(why.clone()),
        };
        v_flex().size_full().child(bar).child(page)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, WeakEntity};
    use wai_settings::Settings;

    use super::{BrowserPane, normalize_url};
    use crate::app;

    #[test]
    fn browser_server_args() {
        let server = super::server(4100, "abc");
        assert_eq!(server.name, "browser");
        assert_eq!(server.command, std::path::PathBuf::from("npx"));
        assert_eq!(
            server.args,
            [
                "--prefix=/",
                "-y",
                "@playwright/mcp@0.0.84",
                "--cdp-endpoint",
                "ws://127.0.0.1:4100/abc"
            ]
        );
        assert!(server.env.is_empty());
    }

    #[test]
    fn addresses_get_a_scheme() {
        assert_eq!(
            normalize_url("example.com").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            normalize_url("  http://a.test/x ").as_deref(),
            Some("http://a.test/x")
        );
        assert_eq!(normalize_url("about:blank").as_deref(), Some("about:blank"));
        assert_eq!(
            normalize_url("localhost:3000/a").as_deref(),
            Some("http://localhost:3000/a")
        );
        assert_eq!(
            normalize_url("app.localhost").as_deref(),
            Some("http://app.localhost")
        );
        assert_eq!(
            normalize_url("127.0.0.1:5173").as_deref(),
            Some("http://127.0.0.1:5173")
        );
        assert_eq!(
            normalize_url("[::1]:8080").as_deref(),
            Some("http://[::1]:8080")
        );
        // A URL in the query is not a scheme.
        assert_eq!(
            normalize_url("localhost:3000/?next=http://x").as_deref(),
            Some("http://localhost:3000/?next=http://x")
        );
        assert_eq!(normalize_url("   "), None);
    }

    /// A `BrowserPane` alone in a window; no CEF in tests, so its page is unavailable.
    fn pane_window(cx: &mut TestAppContext) -> (Entity<BrowserPane>, &mut VisualTestContext) {
        cx.update(|cx| app::init(&Settings::default(), cx));
        let (window, pane) = cx
            .update(|cx| {
                gpui_kit::open_window(Default::default(), cx, |window, cx| {
                    cx.new(|cx| BrowserPane::new(WeakEntity::new_invalid(), window, cx))
                })
            })
            .expect("open window");
        let cx = Box::leak(Box::new(VisualTestContext::from_window(window, cx)));
        (pane, cx)
    }

    fn bar(pane: &Entity<BrowserPane>, cx: &mut VisualTestContext) -> String {
        pane.read_with(cx, |p, cx| p.address.read(cx).value().to_string())
    }

    #[gpui_kit::test]
    fn address_change_spares_a_focused_bar(cx: &mut TestAppContext) {
        let (pane, cx) = pane_window(cx);
        cx.update(|window, cx| {
            pane.update(cx, |p, cx| {
                p.focus(window, cx);
                p.address.update(cx, |s, cx| s.set_value("loc", window, cx));
                p.on_address("https://x.test/", window, cx);
            })
        });
        assert_eq!(bar(&pane, cx), "loc", "typing is not overwritten");
        cx.update(|window, cx| {
            window.blur(cx);
            pane.update(cx, |p, cx| p.on_address("https://x.test/", window, cx));
        });
        assert_eq!(bar(&pane, cx), "https://x.test/");
    }

    #[gpui_kit::test]
    fn enter_lets_the_bar_follow_redirects(cx: &mut TestAppContext) {
        let (pane, cx) = pane_window(cx);
        cx.update(|window, cx| {
            pane.update(cx, |p, cx| {
                p.focus(window, cx);
                p.address
                    .update(cx, |s, cx| s.set_value("x.test", window, cx));
                p.submit(window, cx);
                p.on_address("https://x.test/login", window, cx);
            })
        });
        assert_eq!(bar(&pane, cx), "https://x.test/login");
    }

    #[cfg(not(all(feature = "browser", target_os = "macos")))]
    #[gpui_kit::test]
    fn pane_without_cef_says_why(cx: &mut TestAppContext) {
        let (pane, cx) = pane_window(cx);
        let why = pane.read_with(cx, |p, _| p.unavailable().cloned());
        assert_eq!(why.as_deref(), Some("The browser is not in this build"));
    }

    #[cfg(all(feature = "browser", target_os = "macos"))]
    #[test]
    fn runtime_without_framework_is_an_error() {
        // The test binary has no framework beside it.
        let err = wai_browser::start().err().expect("no framework");
        assert!(err.contains("framework"), "{err}");
    }
}
