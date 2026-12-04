//! A session's own Chromium page, in a pane beside it (`browser` feature, macOS).

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
#[cfg(all(feature = "browser", target_os = "macos"))]
use wai_browser::{BrowserEvent, BrowserView, Browsers};

use wai_agent::McpServer;

use crate::aurora;
use crate::chat::ChatSession;
#[cfg(all(feature = "browser", target_os = "macos"))]
use crate::{appearance::fonts, motion};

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

/// The DevTools frontend CEF serves for `target`. `devtools://` is refused: its origin is not
/// allowed on the debug port.
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
fn devtools_url(port: u16, target: &str) -> String {
    format!(
        "http://127.0.0.1:{port}/devtools/inspector.html?ws=127.0.0.1:{port}/devtools/page/{target}"
    )
}

/// Who drives a session's page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AgentState {
    /// No agent is connected.
    #[default]
    Away,
    Driving,
    /// The user took control: the agent's commands wait.
    Waiting,
}

/// The agent as the strip and its cursor name it: "claude" is "Claude".
fn display_name(agent: &str) -> String {
    let mut chars = agent.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "The agent".into(),
    }
}

/// The control strip's text and button, unless no agent is connected.
fn strip(agent: &str, state: AgentState) -> Option<(String, String)> {
    let agent = display_name(agent);
    match state {
        AgentState::Away => None,
        AgentState::Driving => Some((
            format!("{agent} is controlling this page"),
            "Take Control".into(),
        )),
        AgentState::Waiting => Some((
            format!("You have control. {agent} is waiting"),
            format!("Give Back to {agent}"),
        )),
    }
}

/// What the agent's mouse did on its page, from the proxy.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
pub(crate) enum AgentMouse {
    Move(Point<Pixels>),
    /// The element under its last press.
    Ring(Bounds<Pixels>),
}

/// The agent's mouse over its page: the mockup's cursor and click ring.
#[derive(Default)]
#[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
struct Mouse {
    at: Option<Point<Pixels>>,
    /// Where the glide to `at` starts.
    from: Point<Pixels>,
    /// Counts the moves: each one glides anew.
    moves: u64,
    ring: Option<Bounds<Pixels>>,
}

/// A session's page and its address bar.
pub(crate) struct BrowserPane {
    pub session: WeakEntity<ChatSession>,
    pub(crate) agent: AgentState,
    mouse: Mouse,
    address: Entity<InputState>,
    page: Page,
    /// The page's DevTools, docked under it.
    #[cfg(all(feature = "browser", target_os = "macos"))]
    devtools: Option<Entity<BrowserView>>,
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
            agent: AgentState::Away,
            mouse: Mouse::default(),
            address,
            page,
            #[cfg(all(feature = "browser", target_os = "macos"))]
            devtools: None,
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
        self.mouse.ring = None;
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

    /// ⌥⌘I: docks the page's DevTools under it and focuses them, or closes them.
    pub(crate) fn toggle_devtools(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        #[cfg(all(feature = "browser", target_os = "macos"))]
        {
            let (window, cx) = (_window, _cx);
            if self.devtools.take().is_some() {
                self.focus(window, cx);
            } else {
                // Until CEF tells the page's target id: the next press opens them.
                let Some((port, target)) = self.upstream(cx) else {
                    return;
                };
                let Ok(browsers) = browsers(cx) else {
                    return;
                };
                let url = devtools_url(port, &target);
                let view = cx.new(|cx| BrowserView::new(browsers, &url, window, cx));
                window.focus(&view.read(cx).focus_handle(), cx);
                self.devtools = Some(view);
            }
            cx.notify();
        }
    }

    /// Take Control (`true`) pauses the agent's commands at the proxy; Give Back resumes them.
    fn take_control(&mut self, user: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.hold(user, cx);
        self.agent = if user {
            AgentState::Waiting
        } else {
            AgentState::Driving
        };
        if user {
            self.focus(window, cx);
        }
        cx.notify();
    }

    /// The agent disconnected: nothing waits, and the strip goes.
    #[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
    pub(crate) fn agent_left(&mut self, cx: &mut Context<Self>) {
        self.hold(false, cx);
        self.agent = AgentState::Away;
        self.mouse = Mouse::default();
        cx.notify();
    }

    /// The agent moved its mouse or pressed something.
    pub(crate) fn agent_mouse(&mut self, event: AgentMouse, cx: &mut Context<Self>) {
        let mouse = &mut self.mouse;
        match event {
            AgentMouse::Move(at) if mouse.at == Some(at) => return,
            AgentMouse::Move(at) => {
                mouse.from = mouse.at.unwrap_or(at);
                mouse.at = Some(at);
                mouse.moves += 1;
                mouse.ring = None;
            }
            AgentMouse::Ring(ring) => mouse.ring = Some(ring),
        }
        cx.notify();
    }

    /// The agent's cursor and ring, drawn only while it drives.
    #[cfg_attr(not(all(feature = "browser", target_os = "macos")), allow(dead_code))]
    pub(crate) fn agent_marks(&self) -> Option<(Point<Pixels>, Option<Bounds<Pixels>>)> {
        let at = self
            .mouse
            .at
            .filter(|_| self.agent == AgentState::Driving)?;
        Some((at, self.mouse.ring))
    }

    fn hold(&self, _held: bool, _cx: &App) {
        #[cfg(all(feature = "browser", target_os = "macos"))]
        if let (Some(session), Some(proxy)) =
            (self.session.upgrade(), _cx.try_global::<BrowserProxy>())
        {
            proxy.0.hold(&session.read(_cx).browser_token, _held);
        }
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
            .child(Input::new(&self.address).small().flex_1())
            .child(
                button("browser-devtools", Lucide::CodeXml, "DevTools", live)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_devtools(window, cx))),
            );
        let agent = (self.session.upgrade())
            .map(|s| s.read(cx).agent.clone())
            .unwrap_or_default();
        let control =
            strip(&agent, self.agent).map(|(text, label)| {
                let user = self.agent == AgentState::Waiting;
                let (tone, text_color, icon) = match user {
                    true => (
                        aurora::brasa(cx).opacity(0.18),
                        aurora::brasa_text(cx),
                        Lucide::Hand,
                    ),
                    false => (
                        aurora::boreal(cx).opacity(0.12),
                        aurora::boreal(cx),
                        Lucide::Bot,
                    ),
                };
                let button = Button::new("browser-control").xsmall().label(label);
                h_flex()
                    .flex_none()
                    .gap(px(6.))
                    .mx(px(6.))
                    .mb(px(6.))
                    .py(px(6.))
                    .pl(px(10.))
                    .pr(px(6.))
                    .rounded(px(8.))
                    .bg(tone)
                    .text_color(text_color)
                    .text_sm()
                    .child(Icon::new(icon).size_3p5().flex_none())
                    .child(div().flex_1().min_w_0().truncate().child(text))
                    .child(
                        match user {
                            true => button.primary(),
                            false => button.outline(),
                        }
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.take_control(!user, window, cx),
                        )),
                    )
            });
        let page = match &self.page {
            #[cfg(all(feature = "browser", target_os = "macos"))]
            Page::Live(view) => {
                let accent = aurora::boreal(cx);
                let frame = div().absolute().inset_0().rounded(px(8.));
                let frame = match self.agent == AgentState::Driving {
                    true => frame.border_2().border_color(accent.opacity(0.55)),
                    false => frame.border_1().border_color(cx.theme().border),
                };
                let marks = (self.agent_marks()).map(|(_, ring)| {
                    agent_overlay(&self.mouse, ring, display_name(&agent), accent, cx)
                });
                div()
                    .flex_1()
                    .min_h_0()
                    .mx(px(6.))
                    .mb(px(6.))
                    .rounded(px(8.))
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .child(view.clone())
                            .children(marks.into_iter().flatten())
                            .child(frame),
                    )
            }
            Page::Unavailable(why) => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(why.clone()),
        };
        #[cfg(all(feature = "browser", target_os = "macos"))]
        let devtools = self.devtools.clone().map(|view| {
            div()
                .flex_none()
                .h(relative(0.38))
                .mx(px(6.))
                .mb(px(6.))
                .rounded(px(8.))
                .overflow_hidden()
                .border_1()
                .border_color(cx.theme().border)
                .child(view)
        });
        #[cfg(not(all(feature = "browser", target_os = "macos")))]
        let devtools: Option<Div> = None;
        v_flex()
            .size_full()
            .child(bar)
            .children(control)
            .child(page)
            .children(devtools)
    }
}

/// How long the agent's cursor takes to reach a new spot.
#[cfg(all(feature = "browser", target_os = "macos"))]
const GLIDE: std::time::Duration = std::time::Duration::from_millis(320);

/// The ring around what the agent pressed, and its named cursor gliding to `mouse.at`.
#[cfg(all(feature = "browser", target_os = "macos"))]
fn agent_overlay(
    mouse: &Mouse,
    ring: Option<Bounds<Pixels>>,
    name: String,
    accent: Hsla,
    cx: &Context<BrowserPane>,
) -> Vec<AnyElement> {
    let ring = ring.map(|r| {
        div()
            .absolute()
            .left(r.origin.x - px(4.))
            .top(r.origin.y - px(4.))
            .w(r.size.width + px(8.))
            .h(r.size.height + px(8.))
            .rounded(px(11.))
            .border_2()
            .border_color(accent)
            .shadow(vec![BoxShadow {
                color: accent.opacity(0.22),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(4.),
                inset: false,
            }])
            .into_any_element()
    });
    let (from, to) = (mouse.from, mouse.at.unwrap_or_default());
    // The arrow's tip sits 3px into its 18px box.
    let place = move |el: Div, d: f32| {
        el.left(from.x + (to.x - from.x) * d - px(3.))
            .top(from.y + (to.y - from.y) * d - px(3.))
    };
    let cursor = h_flex()
        .absolute()
        .items_start()
        .gap(px(2.))
        .child(
            canvas(
                |_, _, _| (),
                move |b, _, window, _| paint_arrow(b, accent, window),
            )
            .size(px(18.))
            .flex_none(),
        )
        .child(
            div()
                .mt(px(12.))
                .px(px(6.))
                .py(px(1.))
                .rounded(px(6.))
                .bg(accent)
                .text_color(white())
                .text_size(fonts::ui(cx, 10.))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child(name),
        );
    let cursor = match motion::reduced() || from == to {
        true => place(cursor, 1.).into_any_element(),
        false => place(cursor, 0.)
            .with_animation(
                ElementId::NamedInteger(
                    format!("agent-mouse-{}", cx.entity_id()).into(),
                    mouse.moves,
                ),
                Animation::new(GLIDE).with_easing(ease_out_quint()),
                place,
            )
            .into_any_element(),
    };
    ring.into_iter().chain([cursor]).collect()
}

/// Lucide's mouse-pointer-2 filling `bounds`: accent inside, a white edge, as in the mockup.
#[cfg(all(feature = "browser", target_os = "macos"))]
fn paint_arrow(bounds: Bounds<Pixels>, accent: Hsla, window: &mut Window) {
    const OUTLINE: [(f32, f32); 8] = [
        (4.04, 4.69),
        (4.69, 4.04),
        (20.69, 10.54),
        (20.63, 11.48),
        (14.5, 13.06),
        (13.06, 14.5),
        (11.48, 20.63),
        (10.54, 20.69),
    ];
    let scale = bounds.size.width / 24.;
    let at = |(x, y): (f32, f32)| bounds.origin + point(scale * x, scale * y);
    for (mut path, color) in [
        (PathBuilder::fill(), accent),
        (PathBuilder::stroke(px(1.1)), white()),
    ] {
        path.move_to(at(OUTLINE[0]));
        for p in &OUTLINE[1..] {
            path.line_to(at(*p));
        }
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        AppContext as _, Bounds, Entity, TestAppContext, VisualTestContext, WeakEntity, point, px,
        size,
    };
    use wai_settings::Settings;

    use super::{AgentMouse, AgentState, BrowserPane, devtools_url, normalize_url, strip};
    use crate::app;

    #[test]
    fn devtools_url_points_at_the_page() {
        assert_eq!(
            devtools_url(9222, "AB12"),
            "http://127.0.0.1:9222/devtools/inspector.html?ws=127.0.0.1:9222/devtools/page/AB12"
        );
    }

    #[test]
    fn strip_text_follows_state() {
        assert_eq!(strip("claude", AgentState::Away), None);
        let driving = strip("claude", AgentState::Driving).unwrap();
        assert_eq!(driving.0, "Claude is controlling this page");
        assert_eq!(driving.1, "Take Control");
        let waiting = strip("codex", AgentState::Waiting).unwrap();
        assert_eq!(waiting.0, "You have control. Codex is waiting");
        assert_eq!(waiting.1, "Give Back to Codex");
        assert_eq!(
            strip("", AgentState::Driving).unwrap().0,
            "The agent is controlling this page"
        );
    }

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

    #[gpui_kit::test]
    fn agent_mouse_follows_the_agent(cx: &mut TestAppContext) {
        let (pane, cx) = pane_window(cx);
        let marks = |cx: &mut VisualTestContext| pane.read_with(cx, |p, _| p.agent_marks());
        let at = point(px(10.), px(20.));
        let ring = Bounds::new(point(px(1.), px(2.)), size(px(30.), px(40.)));
        pane.update(cx, |p, cx| {
            p.agent = AgentState::Driving;
            p.agent_mouse(AgentMouse::Move(at), cx);
        });
        assert_eq!(marks(cx), Some((at, None)));
        pane.update(cx, |p, cx| p.agent_mouse(AgentMouse::Ring(ring), cx));
        assert_eq!(marks(cx), Some((at, Some(ring))));
        // The release repeats the press's spot.
        pane.update(cx, |p, cx| p.agent_mouse(AgentMouse::Move(at), cx));
        assert_eq!(marks(cx), Some((at, Some(ring))));
        let away = point(px(50.), px(60.));
        pane.update(cx, |p, cx| p.agent_mouse(AgentMouse::Move(away), cx));
        assert_eq!(marks(cx), Some((away, None)), "moving away drops the ring");
        pane.update(cx, |p, _| p.agent = AgentState::Waiting);
        assert_eq!(marks(cx), None, "hidden while the user has control");
    }

    #[gpui_kit::test]
    fn agent_mouse_goes_with_the_page_and_the_agent(cx: &mut TestAppContext) {
        let (pane, cx) = pane_window(cx);
        let at = point(px(10.), px(20.));
        let ring = Bounds::new(point(px(1.), px(2.)), size(px(30.), px(40.)));
        cx.update(|window, cx| {
            pane.update(cx, |p, cx| {
                p.agent = AgentState::Driving;
                p.agent_mouse(AgentMouse::Move(at), cx);
                p.agent_mouse(AgentMouse::Ring(ring), cx);
                p.on_address("https://x.test/next", window, cx);
            })
        });
        let marks = pane.read_with(cx, |p, _| p.agent_marks());
        assert_eq!(marks, Some((at, None)), "a new page drops the ring");
        pane.update(cx, |p, cx| {
            p.agent_left(cx);
            p.agent = AgentState::Driving;
        });
        assert_eq!(pane.read_with(cx, |p, _| p.agent_marks()), None);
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
