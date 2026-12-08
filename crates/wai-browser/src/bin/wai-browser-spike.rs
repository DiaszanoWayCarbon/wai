//! Spike: CEF pages inside GPUI windows. Run it from its bundle (`scripts/cef-dev.sh bundle`).
//! `wai-browser-spike [url]`; stderr shows the debug port, first paint and paints per second.
//! `SPIKE_VIEWS=2` opens two windows, each with its own page and cookies.
//! `SPIKE_PROXY=1` starts the agent proxy for the first page and prints its endpoint.
//! Pages' JavaScript dialogs show on stderr; `SPIKE_DIALOG=ok|cancel` answers them as the user.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use gpui_kit::*;
use wai_browser::{BrowserEvent, BrowserView, PAINTS, Proxy, ProxyEvent, Runtime, Upstream};

actions!(spike, [Quit]);

fn main() {
    let launched = Instant::now();
    let url = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with('-'))
        .unwrap_or_else(|| "https://example.com".into());

    gpui_kit::application().run(move |cx| {
        let runtime: Rc<RefCell<Option<Runtime>>> = Rc::default();
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let held = runtime.clone();
        cx.on_app_quit(move |_| {
            if let Some(runtime) = held.borrow_mut().take() {
                runtime.shutdown();
            }
            async {}
        })
        .detach();

        // Windows first, CEF a moment later, as wai starts it on first use.
        let views: usize = std::env::var("SPIKE_VIEWS")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(1);
        let windows: Vec<(AnyWindowHandle, Entity<Slot>)> = (0..views)
            .map(|i| {
                let origin = point(px(40. + 60. * i as f32), px(40. + 60. * i as f32));
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        origin,
                        size(px(1200.), px(800.)),
                    ))),
                    ..Default::default()
                };
                gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Slot(None)))
                    .expect("window opens")
            })
            .collect();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            cx.update(|cx| {
                let mut started = wai_browser::start().expect("CEF starts");
                eprintln!("debug_port={}", started.debug_port);
                started.drive(cx);
                let browsers = started.browsers();
                runtime.borrow_mut().replace(started);
                for (window, slot) in &windows {
                    let _ = window.update(cx, |_, window, cx| {
                        let view =
                            cx.new(|cx| BrowserView::new(browsers.clone(), &url, window, cx));
                        window.focus(&view.read(cx).focus_handle(), cx);
                        cx.subscribe(&view, on_dialog).detach();
                        slot.update(cx, |slot, cx| {
                            slot.0 = Some(view);
                            cx.notify();
                        });
                    });
                }
                if std::env::var("SPIKE_PROXY").is_ok() {
                    let page = windows[0].1.read(cx).0.clone().expect("page opened");
                    let debug_port = runtime.borrow().as_ref().expect("CEF started").debug_port;
                    serve_proxy(page, debug_port, cx);
                }
                #[cfg(feature = "shot")]
                if let Ok(steps) = std::env::var("SPIKE_STEPS") {
                    drive::run(windows[0].0, steps, cx);
                }
            });
        })
        .detach();

        cx.spawn(async move |cx| {
            let mut first = true;
            let mut last = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(if first { 5 } else { 1000 }))
                    .await;
                let now = PAINTS.load(Relaxed);
                if first && now > 0 {
                    eprintln!("first_paint_ms={}", launched.elapsed().as_millis());
                    first = false;
                } else if !first {
                    eprintln!("paints={}", now - last);
                }
                last = now;
            }
        })
        .detach();
    });
}

fn on_dialog(view: Entity<BrowserView>, event: &BrowserEvent, cx: &mut App) {
    let BrowserEvent::Dialog(dialog) = event else {
        return;
    };
    eprintln!("dialog {dialog:?}");
    if let (Some(_), Ok(answer)) = (dialog, std::env::var("SPIKE_DIALOG")) {
        view.read(cx).answer_dialog(answer == "ok", None);
    }
}

/// The proxy answers token `spike` with `page`, once CEF has told its target id.
fn serve_proxy(page: Entity<BrowserView>, debug_port: u16, cx: &mut App) {
    let (proxy, events) = Proxy::start().expect("proxy starts");
    eprintln!("proxy ws://127.0.0.1:{}/spike", proxy.port());
    cx.spawn(async move |cx| {
        let _proxy = proxy;
        while let Ok(event) = events.recv().await {
            let ProxyEvent::Connect { token, reply } = event else {
                continue;
            };
            let mut target = None;
            for _ in 0..200 {
                target = cx.update(|cx| page.read(cx).target_id());
                if target.is_some() {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            let answer = match target {
                Some(target) if token == "spike" => Ok(Upstream { debug_port, target }),
                _ => Err(format!("no page for token {token}")),
            };
            let _ = reply.send(answer);
        }
    })
    .detach();
}

/// The window's page, once CEF has started.
struct Slot(Option<Entity<BrowserView>>);

impl Render for Slot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().children(self.0.clone())
    }
}

/// `SPIKE_STEPS="wait:1500;shot:/tmp/a.png;click:120,40;type:hi;key:enter;scroll:0,-400;resize:800,600;key:cmd-q"`:
/// real GPUI events into the window, so the spike can be checked without screen or input permissions.
#[cfg(feature = "shot")]
mod drive {
    use std::time::Duration;

    use gpui_kit::*;
    use wai_browser::PAINTS;

    pub fn run(window: AnyWindowHandle, steps: String, cx: &mut App) {
        cx.spawn(async move |cx| {
            while PAINTS.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                cx.background_executor()
                    .timer(Duration::from_millis(10))
                    .await;
            }
            for step in steps.split(';').filter(|s| !s.is_empty()) {
                let (name, arg) = step.split_once(':').unwrap_or((step, ""));
                if name == "wait" {
                    cx.background_executor()
                        .timer(Duration::from_millis(arg.parse().unwrap()))
                        .await;
                    continue;
                }
                let done = window.update(cx, |_, window, cx| apply(name, arg, window, cx));
                eprintln!("step {step}: {done:?}");
                // Let CEF take the input and paint before the next step.
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
            }
        })
        .detach();
    }

    fn pair(arg: &str) -> (f32, f32) {
        let (a, b) = arg.split_once(',').unwrap();
        (a.parse().unwrap(), b.parse().unwrap())
    }

    // ponytail: gpui's Keystroke::parse wants &'static str; a spike step leaks a few bytes.
    fn parse(key: String) -> Result<Keystroke, String> {
        Keystroke::parse(Box::leak(key.into_boxed_str())).map_err(|e| e.to_string())
    }

    fn apply(name: &str, arg: &str, window: &mut Window, cx: &mut App) -> Result<(), String> {
        let m = Modifiers::default();
        match name {
            "shot" => {
                // A window behind others is not drawn (`is_visible`): draw the frame to capture it.
                eprintln!("visible={}", window.is_visible());
                window.draw(cx).clear(cx);
                window
                    .render_to_image()
                    .map_err(|e| e.to_string())?
                    .save(arg)
                    .map_err(|e| e.to_string())?
            }
            "click" => {
                let (x, y) = pair(arg);
                let position = point(px(x), px(y));
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        pressed_button: None,
                        modifiers: m,
                    }),
                    cx,
                );
                let down = MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: m,
                    click_count: 1,
                    first_mouse: false,
                };
                window.dispatch_event(PlatformInput::MouseDown(down), cx);
                let up = MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: m,
                    click_count: 1,
                };
                window.dispatch_event(PlatformInput::MouseUp(up), cx);
            }
            "type" => {
                for c in arg.chars() {
                    let key = match c {
                        ' ' => "space".to_string(),
                        c if c.is_ascii_uppercase() => format!("shift-{}", c.to_ascii_lowercase()),
                        c => c.to_string(),
                    };
                    window.dispatch_keystroke(parse(key)?, cx);
                }
            }
            "key" => {
                window.dispatch_keystroke(parse(arg.to_string())?, cx);
            }
            "scroll" => {
                let (dx, dy) = pair(arg);
                let position = window.bounds().size.center();
                let delta = ScrollDelta::Pixels(point(px(dx), px(dy)));
                let ev = ScrollEvent {
                    position,
                    delta,
                    modifiers: m,
                    touch_phase: TouchPhase::Moved,
                    source: ScrollSource::Pointer,
                };
                window.dispatch_event(PlatformInput::Scroll(ev), cx);
            }
            "resize" => {
                let (w, h) = pair(arg);
                window.resize(size(px(w), px(h)));
            }
            other => return Err(format!("unknown step {other}")),
        }
        Ok(())
    }
}
