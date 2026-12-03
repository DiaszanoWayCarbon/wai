use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use cef::*;
use gpui_kit::{
    App, Bounds, Context, CursorStyle, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement, Pixels,
    Point, Render, RenderImage, ScrollEvent, Size, Styled, StyledImage, Window, canvas, div, img,
    point, px, size,
};
use image::{Frame as ImageFrame, RgbaImage};

use crate::keys::{Edit, edit_command, key_events, modifier_flags};
use crate::runtime::Runtime;

/// Frames painted by every view since launch (the spike prints the rate).
pub static PAINTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What CEF's callbacks (on the main thread, inside `do_message_loop_work`) share with the view.
struct Shared {
    /// Last laid-out bounds, logical px.
    bounds: Cell<Bounds<Pixels>>,
    scale: Cell<f32>,
    frame: RefCell<Option<Arc<RenderImage>>>,
    /// Frames replaced before the window could drop them from its atlas.
    stale: RefCell<Vec<Arc<RenderImage>>>,
    cursor: Cell<CursorStyle>,
    /// An open `<select>` popup: where CEF put it (logical px) and its last frame.
    popup_rect: RefCell<Option<Rect>>,
    popup_frame: RefCell<Option<Arc<RenderImage>>>,
    /// Coalesced "a frame arrived": capacity 1, extra sends are dropped.
    painted: async_channel::Sender<()>,
}

wrap_render_handler! {
    struct Paint { shared: Rc<Shared> }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                let size = self.shared.bounds.get().size;
                // CEF wants a non-empty rect, even before the first layout.
                rect.width = (f32::from(size.width) as i32).max(1);
                rect.height = (f32::from(size.height) as i32).max(1);
            }
        }

        fn screen_info(&self, _browser: Option<&mut Browser>, info: Option<&mut ScreenInfo>) -> ::std::os::raw::c_int {
            let Some(info) = info else { return 0 };
            info.device_scale_factor = self.shared.scale.get();
            1
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: ::std::os::raw::c_int,
            height: ::std::os::raw::c_int,
        ) {
            if buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            // SAFETY: CEF hands a BGRA buffer of width * height pixels, valid for this call.
            let bgra = unsafe { std::slice::from_raw_parts(buffer, width as usize * height as usize * 4) };
            // gpui's RenderImage holds BGRA in an RgbaImage, as CEF paints it.
            let Some(image) = RgbaImage::from_raw(width as u32, height as u32, bgra.to_vec()) else { return };
            let frame = Arc::new(RenderImage::new(vec![ImageFrame::new(image)]));
            let slot = if type_ == PaintElementType::POPUP {
                &self.shared.popup_frame
            } else {
                &self.shared.frame
            };
            if let Some(old) = slot.replace(Some(frame)) {
                self.shared.stale.borrow_mut().push(old);
            }
            PAINTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let _ = self.shared.painted.try_send(());
        }

        fn on_popup_show(&self, _browser: Option<&mut Browser>, show: ::std::os::raw::c_int) {
            if show == 0 {
                self.shared.popup_rect.replace(None);
                if let Some(old) = self.shared.popup_frame.replace(None) {
                    self.shared.stale.borrow_mut().push(old);
                }
                let _ = self.shared.painted.try_send(());
            }
        }

        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            self.shared.popup_rect.replace(rect.cloned());
        }
    }
}

wrap_display_handler! {
    struct Display { shared: Rc<Shared> }

    impl DisplayHandler {
        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: *mut u8,
            type_: CursorType,
            _custom_cursor_info: Option<&CursorInfo>,
        ) -> ::std::os::raw::c_int {
            self.shared.cursor.set(cursor_style(type_));
            let _ = self.shared.painted.try_send(());
            1
        }
    }
}

/// The GPUI cursor nearest to CEF's; the ones GPUI lacks are the arrow.
fn cursor_style(t: CursorType) -> CursorStyle {
    let table = [
        (CursorType::HAND, CursorStyle::PointingHand),
        (CursorType::IBEAM, CursorStyle::IBeam),
        (
            CursorType::VERTICALTEXT,
            CursorStyle::IBeamCursorForVerticalLayout,
        ),
        (CursorType::CROSS, CursorStyle::Crosshair),
        (CursorType::EASTRESIZE, CursorStyle::ResizeRight),
        (CursorType::WESTRESIZE, CursorStyle::ResizeLeft),
        (CursorType::NORTHRESIZE, CursorStyle::ResizeUp),
        (CursorType::SOUTHRESIZE, CursorStyle::ResizeDown),
        (CursorType::EASTWESTRESIZE, CursorStyle::ResizeLeftRight),
        (CursorType::NORTHSOUTHRESIZE, CursorStyle::ResizeUpDown),
        (
            CursorType::NORTHEASTRESIZE,
            CursorStyle::ResizeUpRightDownLeft,
        ),
        (
            CursorType::SOUTHWESTRESIZE,
            CursorStyle::ResizeUpRightDownLeft,
        ),
        (
            CursorType::NORTHEASTSOUTHWESTRESIZE,
            CursorStyle::ResizeUpRightDownLeft,
        ),
        (
            CursorType::NORTHWESTRESIZE,
            CursorStyle::ResizeUpLeftDownRight,
        ),
        (
            CursorType::SOUTHEASTRESIZE,
            CursorStyle::ResizeUpLeftDownRight,
        ),
        (
            CursorType::NORTHWESTSOUTHEASTRESIZE,
            CursorStyle::ResizeUpLeftDownRight,
        ),
        (CursorType::COLUMNRESIZE, CursorStyle::ResizeColumn),
        (CursorType::ROWRESIZE, CursorStyle::ResizeRow),
        (CursorType::GRAB, CursorStyle::OpenHand),
        (CursorType::GRABBING, CursorStyle::ClosedHand),
        (CursorType::NOTALLOWED, CursorStyle::OperationNotAllowed),
        (CursorType::NODROP, CursorStyle::OperationNotAllowed),
        (CursorType::ALIAS, CursorStyle::DragLink),
        (CursorType::COPY, CursorStyle::DragCopy),
        (CursorType::CONTEXTMENU, CursorStyle::ContextualMenu),
    ];
    (table.into_iter())
        .find(|(cef, _)| cef.get_raw() == t.get_raw())
        .map_or(CursorStyle::Arrow, |(_, style)| style)
}

/// Where a popup draws, in logical px from the view's origin: CEF may place it past the view's
/// edge (a `<select>` near the bottom), where nothing would show it.
fn popup_bounds(rect: &Rect, view: Size<Pixels>) -> Bounds<Pixels> {
    let (vw, vh) = (f32::from(view.width), f32::from(view.height));
    let (w, h) = ((rect.width as f32).min(vw), (rect.height as f32).min(vh));
    let x = (rect.x as f32).min(vw - w).max(0.);
    let y = (rect.y as f32).min(vh - h).max(0.);
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

wrap_life_span_handler! {
    struct Life { browsers: Rc<RefCell<Vec<Browser>>> }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: ::std::os::raw::c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            _user_gesture: ::std::os::raw::c_int,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            // One page per session: a popup or target=_blank opens here instead.
            if let Some(main) = browser.and_then(|b| b.main_frame()) {
                main.load_url(target_url);
            }
            1
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if let Some(gone) = browser {
                let id = gone.identifier();
                self.browsers.borrow_mut().retain(|b| b.identifier() != id);
            }
        }
    }
}

wrap_client! {
    struct ViewClient { paint: RenderHandler, life: LifeSpanHandler, display: DisplayHandler }

    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }

        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.paint.clone())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life.clone())
        }
    }
}

/// A CEF browser rendered off screen into a GPUI element.
pub struct BrowserView {
    browser: Browser,
    shared: Rc<Shared>,
    focus: FocusHandle,
    _repaint: gpui_kit::Task<()>,
}

impl BrowserView {
    pub fn new(runtime: &Runtime, url: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (painted, on_paint) = async_channel::bounded(1);
        let shared = Rc::new(Shared {
            bounds: Cell::new(Bounds::default()),
            scale: Cell::new(window.scale_factor()),
            frame: RefCell::new(None),
            stale: RefCell::new(Vec::new()),
            cursor: Cell::new(CursorStyle::Arrow),
            popup_rect: RefCell::new(None),
            popup_frame: RefCell::new(None),
            painted,
        });
        let mut client = ViewClient::new(
            Paint::new(shared.clone()),
            Life::new(runtime.browsers.clone()),
            Display::new(shared.clone()),
        );
        let window_info = WindowInfo {
            windowless_rendering_enabled: 1,
            ..Default::default()
        };
        let settings = BrowserSettings {
            windowless_frame_rate: 60,
            ..Default::default()
        };
        // Empty cache path: an in-memory context, its own cookies and storage.
        let mut context =
            request_context_create_context(Some(&RequestContextSettings::default()), None);
        let browser = browser_host_create_browser_sync(
            Some(&window_info),
            Some(&mut client),
            Some(&url.into()),
            Some(&settings),
            None,
            context.as_mut(),
        )
        .expect("CEF did not create the browser");
        runtime.browsers.borrow_mut().push(browser.clone());
        let _repaint = cx.spawn(async move |this, cx| {
            while on_paint.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        Self {
            browser,
            shared,
            focus: cx.focus_handle(),
            _repaint,
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn host(&self) -> Option<BrowserHost> {
        self.browser.host()
    }

    fn mouse(&self, position: Point<Pixels>, modifiers: u32) -> cef::MouseEvent {
        let local = position - self.shared.bounds.get().origin;
        cef::MouseEvent {
            x: f32::from(local.x) as i32,
            y: f32::from(local.y) as i32,
            modifiers,
        }
    }
}

fn button(button: MouseButton) -> Option<MouseButtonType> {
    match button {
        MouseButton::Left => Some(MouseButtonType::LEFT),
        MouseButton::Middle => Some(MouseButtonType::MIDDLE),
        MouseButton::Right => Some(MouseButtonType::RIGHT),
        _ => None,
    }
}

fn left_held(pressed: Option<MouseButton>) -> u32 {
    if pressed == Some(MouseButton::Left) {
        sys::cef_event_flags_t::CEF_EVENTFLAG_LEFT_MOUSE_BUTTON.0
    } else {
        0
    }
}

impl Render for BrowserView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for old in self.shared.stale.borrow_mut().drain(..) {
            let _ = window.drop_image(old);
        }
        let scale = window.scale_factor();
        if scale != self.shared.scale.replace(scale)
            && let Some(host) = self.host()
        {
            host.notify_screen_info_changed();
            host.was_resized();
        }
        let frame = self.shared.frame.borrow().clone();
        let popup = (self.shared.popup_rect.borrow().as_ref())
            .zip(self.shared.popup_frame.borrow().clone())
            .map(|(rect, f)| (popup_bounds(rect, self.shared.bounds.get().size), f));
        let (shared, browser) = (self.shared.clone(), self.browser.clone());
        div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .child(
                canvas(
                    move |bounds, _: &mut Window, _: &mut App| {
                        let resized = shared.bounds.replace(bounds).size != bounds.size;
                        if resized && let Some(host) = browser.host() {
                            host.was_resized();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .cursor(self.shared.cursor.get())
            .children(frame.map(|f| img(f).absolute().size_full().object_fit(ObjectFit::Fill)))
            .children(popup.map(|(at, f)| {
                img(f)
                    .absolute()
                    .left(at.origin.x)
                    .top(at.origin.y)
                    .w(at.size.width)
                    .h(at.size.height)
                    .object_fit(ObjectFit::Fill)
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, _| {
                let flags = modifier_flags(&ev.modifiers) | left_held(ev.pressed_button);
                if let Some(host) = this.host() {
                    host.send_mouse_move_event(Some(&this.mouse(ev.position, flags)), 0);
                }
            }))
            .on_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                window.focus(&this.focus, cx);
                let (Some(host), Some(b)) = (this.host(), button(ev.button)) else {
                    return;
                };
                host.set_focus(1);
                let flags = modifier_flags(&ev.modifiers) | left_held(Some(ev.button));
                host.send_mouse_click_event(
                    Some(&this.mouse(ev.position, flags)),
                    b,
                    0,
                    ev.click_count as i32,
                );
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            // A drag released outside the view ends too.
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, _| {
                let delta = ev.delta.pixel_delta(px(20.));
                if let Some(host) = this.host() {
                    let at = this.mouse(ev.position, modifier_flags(&ev.modifiers));
                    host.send_mouse_wheel_event(
                        Some(&at),
                        f32::from(delta.x) as i32,
                        f32::from(delta.y) as i32,
                    );
                }
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if let Some(edit) = edit_command(&ev.keystroke) {
                    if let Some(frame) = this.browser.focused_frame() {
                        match edit {
                            Edit::Undo => frame.undo(),
                            Edit::Redo => frame.redo(),
                            Edit::Cut => frame.cut(),
                            Edit::Copy => frame.copy(),
                            Edit::Paste => frame.paste(),
                            Edit::SelectAll => frame.select_all(),
                        }
                    }
                    return cx.stop_propagation();
                }
                let Some(host) = this.host() else { return };
                for event in key_events(&ev.keystroke) {
                    host.send_key_event(Some(&event));
                }
                cx.stop_propagation();
            }))
    }
}

impl BrowserView {
    fn mouse_up(&mut self, ev: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        let (Some(host), Some(b)) = (self.host(), button(ev.button)) else {
            return;
        };
        let at = self.mouse(ev.position, modifier_flags(&ev.modifiers));
        host.send_mouse_click_event(Some(&at), b, 1, ev.click_count as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{CursorStyle, bounds, point, size};

    #[test]
    fn cef_cursors_map_to_gpui() {
        assert_eq!(cursor_style(CursorType::HAND), CursorStyle::PointingHand);
        assert_eq!(cursor_style(CursorType::IBEAM), CursorStyle::IBeam);
        assert_eq!(cursor_style(CursorType::CROSS), CursorStyle::Crosshair);
        assert_eq!(
            cursor_style(CursorType::EASTWESTRESIZE),
            CursorStyle::ResizeLeftRight
        );
        assert_eq!(
            cursor_style(CursorType::NORTHSOUTHRESIZE),
            CursorStyle::ResizeUpDown
        );
        assert_eq!(
            cursor_style(CursorType::COLUMNRESIZE),
            CursorStyle::ResizeColumn
        );
        assert_eq!(cursor_style(CursorType::ROWRESIZE), CursorStyle::ResizeRow);
        assert_eq!(
            cursor_style(CursorType::NOTALLOWED),
            CursorStyle::OperationNotAllowed
        );
        assert_eq!(cursor_style(CursorType::WAIT), CursorStyle::Arrow);
    }

    #[test]
    fn popups_stay_inside_the_view() {
        let view = size(px(400.), px(300.));
        let r = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        assert_eq!(
            popup_bounds(&r(10, 20, 100, 50), view),
            bounds(point(px(10.), px(20.)), size(px(100.), px(50.)))
        );
        // Past the bottom-right corner: moved back in.
        assert_eq!(
            popup_bounds(&r(350, 280, 100, 50), view),
            bounds(point(px(300.), px(250.)), size(px(100.), px(50.)))
        );
        // Negative origin: clamped to 0.
        assert_eq!(
            popup_bounds(&r(-5, -5, 100, 50), view).origin,
            point(px(0.), px(0.))
        );
    }
}
