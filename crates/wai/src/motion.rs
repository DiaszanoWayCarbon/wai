//! Motion: how long state transitions take, and whether the user asked for none.

use std::time::Duration;

/// A state change fading in: a selection, a row.
pub(crate) const FADE: Duration = Duration::from_millis(180);

/// macOS "Reduce motion" (System Settings, Accessibility, Display). When it is on, transitions
/// are skipped; a spinner still turns, it says the app is busy. Other platforms: off.
#[cfg(target_os = "macos")]
pub(crate) fn reduced() -> bool {
    use std::ffi::{c_char, c_void};

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }
    // AppKit is already linked by gpui; this only names the class.
    unsafe {
        let class = objc_getClass(c"NSWorkspace".as_ptr());
        if class.is_null() {
            return false;
        }
        let send: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let workspace = send(class, sel_registerName(c"sharedWorkspace".as_ptr()));
        if workspace.is_null() {
            return false;
        }
        let ask: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i8 =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let selector = sel_registerName(c"accessibilityDisplayShouldReduceMotion".as_ptr());
        ask(workspace, selector) != 0
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn reduced() -> bool {
    false
}
