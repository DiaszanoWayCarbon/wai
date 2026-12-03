//! S0 spike: one CEF page inside a GPUI window. Run it from its bundle (`scripts/cef-dev.sh bundle`).
//! `wai-browser-spike [url]`; stderr shows the debug port, first paint and paints per second.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use gpui_kit::*;
use wai_browser::{BrowserView, PAINTS};

actions!(spike, [Quit]);

fn main() {
    let launched = Instant::now();
    let loader = cef::library_loader::LibraryLoader::new(&std::env::current_exe().unwrap(), false);
    assert!(loader.load(), "CEF framework not found in the bundle");
    wai_browser::install_app_protocol().expect("GPUIApplication speaks CEF");
    let url = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with('-'))
        .unwrap_or_else(|| "https://example.com".into());

    gpui_kit::application().run(move |cx| {
        let mut runtime = wai_browser::start().expect("CEF starts");
        eprintln!("debug_port={}", runtime.debug_port);
        runtime.drive(cx);
        let runtime = Rc::new(RefCell::new(Some(runtime)));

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

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1200.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        let _window = gpui_kit::open_window(options, cx, |window, cx| {
            let view =
                cx.new(|cx| BrowserView::new(runtime.borrow().as_ref().unwrap(), &url, window, cx));
            window.focus(&view.read(cx).focus_handle(), cx);
            view
        })
        .expect("window opens");
        #[cfg(feature = "shot")]
        if let Ok(steps) = std::env::var("SPIKE_STEPS") {
            drive::run(_window.0, steps, cx);
        }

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
    drop(loader);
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
