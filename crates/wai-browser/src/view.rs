use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use cef::*;
use gpui_kit::{
    App, Bounds, Context, CursorStyle, EventEmitter, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit,
    ParentElement, Pixels, Point, Render, RenderImage, ScrollEvent, Size, Styled, StyledImage,
    Window, canvas, div, img, point, px, size,
};
use image::{Frame as ImageFrame, RgbaImage};

use crate::keys::{Edit, edit_command, flag, key_events, modifier_flags};
use crate::runtime::Browsers;

/// Frames painted by every view since launch (the spike prints the rate).
pub static PAINTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What the page did, for the address bar and its buttons.
#[derive(Debug, Clone, PartialEq)]
pub enum BrowserEvent {
    /// The main frame's URL changed.
    Address(String),
    Nav {
        loading: bool,
        back: bool,
        forward: bool,
    },
    /// A JavaScript dialog opened (`Some`), or went without the user: the agent answered it over
    /// CDP, or the page dropped it (`None`). The user answers with `BrowserView::answer_dialog`.
    Dialog(Option<JsDialog>),
}

/// A page's `alert`, `confirm`, `prompt` or leave-page question, waiting for an answer.
#[derive(Debug, Clone, PartialEq)]
pub struct JsDialog {
    pub kind: JsDialogKind,
    pub message: String,
    /// What `prompt` offers as the answer.
    pub default_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JsDialogKind {
    Alert,
    Confirm,
    Prompt,
    /// `beforeunload`: leave, or reload, the page.
    Leave {
        reload: bool,
    },
}

/// What CEF's callbacks (on the main thread, inside `do_message_loop_work`) share with the view.
struct Shared {
    /// Last laid-out bounds, logical px.
    bounds: Cell<Bounds<Pixels>>,
    scale: Cell<f32>,
    frame: Slot,
    /// Frames replaced before the window could drop them from its atlas.
    stale: RefCell<Vec<Arc<RenderImage>>>,
    cursor: Cell<CursorStyle>,
    /// An open `<select>` popup: where CEF put it (logical px) and its last frame.
    popup_rect: RefCell<Option<Rect>>,
    popup_frame: Slot,
    /// Emitted by the view's task: callbacks run outside any entity update.
    events: RefCell<Vec<BrowserEvent>>,
    /// The page's CDP target id, once CEF answered `Target.getTargetInfo`.
    target: RefCell<Option<String>>,
    /// The open JavaScript dialog's answer.
    dialog: RefCell<Option<JsdialogCallback>>,
    /// Coalesced "repaint or emit": capacity 1, extra sends are dropped.
    wake: async_channel::Sender<()>,
}

/// A frame CEF painted, and whether the window drew it (then it sits in the window's atlas).
#[derive(Default)]
struct Slot {
    image: RefCell<Option<Arc<RenderImage>>>,
    drawn: Cell<bool>,
}

impl Slot {
    /// Replaces the frame; returns the old one only if the window drew it, for `drop_image`. An
    /// undrawn one (a hidden page keeps painting) is just freed, so nothing piles up.
    fn set(&self, image: Option<Arc<RenderImage>>) -> Option<Arc<RenderImage>> {
        let old = self.image.replace(image);
        old.filter(|_| self.drawn.replace(false))
    }

    /// The frame to draw now.
    fn draw(&self) -> Option<Arc<RenderImage>> {
        let image = self.image.borrow().clone();
        self.drawn.set(image.is_some());
        image
    }
}

impl Shared {
    fn push(&self, event: BrowserEvent) {
        self.events.borrow_mut().push(event);
        let _ = self.wake.try_send(());
    }

    /// Holds the page until the user or the agent answers. Returns CEF's "handled".
    fn ask(
        &self,
        dialog: JsDialog,
        callback: Option<&mut JsdialogCallback>,
    ) -> ::std::os::raw::c_int {
        let Some(callback) = callback else { return 0 };
        self.dialog.replace(Some(callback.clone()));
        self.push(BrowserEvent::Dialog(Some(dialog)));
        1
    }
}

// CEF's own dialog on macOS is an NSAlert sheet whose delegate CEF frees when CDP answers
// (`Page.handleJavaScriptDialog`, what Playwright's `handle_dialog` sends) while the sheet stays up:
// a click on it then crashes wai. So wai answers every dialog itself, drawn in the page's pane.
wrap_jsdialog_handler! {
    struct Dialogs { shared: Rc<Shared> }

    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            _origin_url: Option<&CefString>,
            dialog_type: JsdialogType,
            message_text: Option<&CefString>,
            default_prompt_text: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            _suppress_message: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            let kind = match dialog_type {
                t if t == JsdialogType::CONFIRM => JsDialogKind::Confirm,
                t if t == JsdialogType::PROMPT => JsDialogKind::Prompt,
                _ => JsDialogKind::Alert,
            };
            let text = |s: Option<&CefString>| s.map(|s| s.to_string()).unwrap_or_default();
            let dialog = JsDialog { kind, message: text(message_text), default_text: text(default_prompt_text) };
            self.shared.ask(dialog, callback)
        }

        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _message_text: Option<&CefString>,
            is_reload: ::std::os::raw::c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> ::std::os::raw::c_int {
            // CEF's text ("Is it OK to leave/reload this page?") is its own, not the page's.
            let kind = JsDialogKind::Leave { reload: is_reload != 0 };
            self.shared.ask(JsDialog { kind, message: String::new(), default_text: String::new() }, callback)
        }

        // After an answer, also the agent's over CDP, and when the page drops its dialog.
        fn on_reset_dialog_state(&self, _browser: Option<&mut Browser>) {
            if self.shared.dialog.take().is_some() {
                self.shared.push(BrowserEvent::Dialog(None));
            }
        }
    }
}

wrap_render_handler! {
    struct Paint { shared: Rc<Shared> }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                (rect.width, rect.height) = view_size(self.shared.bounds.get().size);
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
            if let Some(old) = slot.set(Some(frame)) {
                self.shared.stale.borrow_mut().push(old);
            }
            PAINTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let _ = self.shared.wake.try_send(());
        }

        fn on_popup_show(&self, _browser: Option<&mut Browser>, show: ::std::os::raw::c_int) {
            if show == 0 {
                self.shared.popup_rect.replace(None);
                if let Some(old) = self.shared.popup_frame.set(None) {
                    self.shared.stale.borrow_mut().push(old);
                }
                let _ = self.shared.wake.try_send(());
            }
        }

        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            self.shared.popup_rect.replace(rect.cloned());
        }
    }
}

/// The native cursor handle CEF passes to `on_cursor_change`, unused: the cursor type is enough.
#[cfg(target_os = "macos")]
type CursorHandle = *mut u8;
#[cfg(target_os = "windows")]
type CursorHandle = *mut sys::HICON__;

wrap_display_handler! {
    struct Display { shared: Rc<Shared> }

    impl DisplayHandler {
        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: CursorHandle,
            type_: CursorType,
            _custom_cursor_info: Option<&CursorInfo>,
        ) -> ::std::os::raw::c_int {
            self.shared.cursor.set(cursor_style(type_));
            let _ = self.shared.wake.try_send(());
            1
        }

        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if frame.is_some_and(|f| f.is_main() == 1) {
                self.shared.push(BrowserEvent::Address(url.map(|u| u.to_string()).unwrap_or_default()));
            }
        }
    }
}

wrap_load_handler! {
    struct Load { shared: Rc<Shared> }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: ::std::os::raw::c_int,
            can_go_back: ::std::os::raw::c_int,
            can_go_forward: ::std::os::raw::c_int,
        ) {
            self.shared.push(BrowserEvent::Nav {
                loading: is_loading != 0,
                back: can_go_back != 0,
                forward: can_go_forward != 0,
            });
        }
    }
}

/// The page's size in logical px. Before its first layout (a hidden pane, an occluded window)
/// a page is a desktop window's size, so an agent can use it; CEF never gets an empty rect.
fn view_size(laid_out: Size<Pixels>) -> (i32, i32) {
    if laid_out.width <= px(0.) || laid_out.height <= px(0.) {
        return (1280, 800);
    }
    let side = |p: Pixels| (f32::from(p) as i32).max(1);
    (side(laid_out.width), side(laid_out.height))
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

/// `execute_dev_tools_method` id of the target probe.
const TARGET_PROBE: i32 = 1;

/// The page's own target id, from `Target.getTargetInfo` sent over in-process DevTools.
fn target_of(result: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(result).ok()?;
    Some(value["targetInfo"]["targetId"].as_str()?.to_string())
}

wrap_dev_tools_message_observer! {
    struct TargetProbe { shared: Rc<Shared> }

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            message_id: ::std::os::raw::c_int,
            success: ::std::os::raw::c_int,
            result: Option<&[u8]>,
        ) {
            if message_id == TARGET_PROBE && success == 1 {
                *self.shared.target.borrow_mut() = result.and_then(target_of);
            }
        }
    }
}

wrap_client! {
    struct ViewClient {
        paint: RenderHandler,
        life: LifeSpanHandler,
        display: DisplayHandler,
        load: LoadHandler,
        dialogs: JsdialogHandler,
    }

    impl Client {
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.load.clone())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }

        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.paint.clone())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life.clone())
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(self.dialogs.clone())
        }
    }
}

/// A CEF browser rendered off screen into a GPUI element.
pub struct BrowserView {
    browser: Browser,
    browsers: Browsers,
    shared: Rc<Shared>,
    focus: FocusHandle,
    _probe: Option<Registration>,
    _repaint: gpui_kit::Task<()>,
}

impl BrowserView {
    pub fn new(browsers: Browsers, url: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (wake, woken) = async_channel::bounded(1);
        let shared = Rc::new(Shared {
            bounds: Cell::new(Bounds::default()),
            scale: Cell::new(window.scale_factor()),
            frame: Slot::default(),
            stale: RefCell::new(Vec::new()),
            cursor: Cell::new(CursorStyle::Arrow),
            popup_rect: RefCell::new(None),
            popup_frame: Slot::default(),
            events: RefCell::new(Vec::new()),
            target: RefCell::new(None),
            dialog: RefCell::new(None),
            wake,
        });
        let mut client = ViewClient::new(
            Paint::new(shared.clone()),
            Life::new(browsers.0.clone()),
            Display::new(shared.clone()),
            Load::new(shared.clone()),
            Dialogs::new(shared.clone()),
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
        browsers.0.borrow_mut().push(browser.clone());
        let _probe = browser.host().and_then(|host| {
            host.add_dev_tools_message_observer(Some(&mut TargetProbe::new(shared.clone())))
        });
        let events = shared.clone();
        let _repaint = cx.spawn(async move |this, cx| {
            while woken.recv().await.is_ok() {
                let emitted = this.update(cx, |_, cx| {
                    for event in events.events.take() {
                        cx.emit(event);
                    }
                    cx.notify();
                });
                if emitted.is_err() {
                    break;
                }
            }
        });
        let view = Self {
            browser,
            browsers,
            shared,
            focus: cx.focus_handle(),
            _probe,
            _repaint,
        };
        view.probe_target();
        view
    }

    /// The page's CDP target id; `None` until CEF answers (asked again on each call till then).
    pub fn target_id(&self) -> Option<String> {
        let known = self.shared.target.borrow().clone();
        if known.is_none() {
            self.probe_target();
        }
        known
    }

    fn probe_target(&self) {
        if let Some(host) = self.host().filter(|_| self.is_open()) {
            host.execute_dev_tools_method(TARGET_PROBE, Some(&"Target.getTargetInfo".into()), None);
        }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn load_url(&self, url: &str) {
        if let Some(main) = self.browser.main_frame() {
            main.load_url(Some(&url.into()));
        }
    }

    pub fn go_back(&self) {
        self.browser.go_back();
    }

    pub fn go_forward(&self) {
        self.browser.go_forward();
    }

    pub fn reload(&self) {
        self.browser.reload();
    }

    /// Answers the open JavaScript dialog: OK (or Leave) and, for `prompt`, its text.
    pub fn answer_dialog(&self, ok: bool, text: Option<&str>) {
        // `cont` runs `on_reset_dialog_state` before it returns, which borrows `dialog` too.
        let callback = self.shared.dialog.take();
        if let Some(callback) = callback {
            callback.cont(ok.into(), text.map(CefString::from).as_ref());
        }
    }

    /// Still open: not closed by CEF, and CEF not shut down.
    fn is_open(&self) -> bool {
        let id = self.browser.identifier();
        self.browsers
            .0
            .borrow()
            .iter()
            .any(|b| b.identifier() == id)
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
        flag(sys::cef_event_flags_t::CEF_EVENTFLAG_LEFT_MOUSE_BUTTON)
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
        let frame = self.shared.frame.draw();
        let popup = (self.shared.popup_rect.borrow().as_ref())
            .zip(self.shared.popup_frame.draw())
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

impl EventEmitter<BrowserEvent> for BrowserView {}

impl Drop for BrowserView {
    fn drop(&mut self) {
        // `on_before_close` drops it from the list; after shutdown the list is empty.
        if self.is_open()
            && let Some(host) = self.host()
        {
            // Released while CEF still runs; an unanswered dialog counts as Cancel.
            self.shared.dialog.take();
            host.close_browser(1);
        }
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
    fn target_id_from_result() {
        let json = br#"{"targetInfo":{"targetId":"T1","type":"page"}}"#;
        assert_eq!(target_of(json).as_deref(), Some("T1"));
        assert_eq!(target_of(b"{}"), None);
        assert_eq!(target_of(b"not json"), None);
    }

    #[test]
    fn only_drawn_frames_wait_for_the_window() {
        let frame = || {
            Some(Arc::new(RenderImage::new(vec![ImageFrame::new(
                RgbaImage::new(1, 1),
            )])))
        };
        let slot = Slot::default();
        assert!(slot.set(frame()).is_none());
        assert!(
            slot.set(frame()).is_none(),
            "a frame never drawn (hidden page) is just freed"
        );
        slot.draw();
        assert!(slot.set(frame()).is_some(), "a drawn frame is in the atlas");
        assert!(slot.set(None).is_none());
    }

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
    fn unlaid_view_has_a_desktop_size() {
        assert_eq!(view_size(Size::default()), (1280, 800));
        assert_eq!(view_size(size(px(640.5), px(480.))), (640, 480));
        assert_eq!(view_size(size(px(0.4), px(300.))), (1, 300));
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
