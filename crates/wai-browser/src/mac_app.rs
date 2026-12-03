use std::sync::atomic::{AtomicBool, Ordering};

use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Bool, Imp, Sel};
use objc2::{class, ffi, msg_send, sel};

// A registered class takes no new ivars; NSApp is a singleton, so a static holds its flag.
static HANDLING_SEND_EVENT: AtomicBool = AtomicBool::new(false);

extern "C-unwind" fn is_handling_send_event(_: &AnyObject, _: Sel) -> Bool {
    Bool::new(HANDLING_SEND_EVENT.load(Ordering::Relaxed))
}

extern "C-unwind" fn set_handling_send_event(_: &AnyObject, _: Sel, value: Bool) {
    HANDLING_SEND_EVENT.store(value.as_bool(), Ordering::Relaxed);
}

extern "C-unwind" fn send_event(this: &AnyObject, _: Sel, event: *mut AnyObject) {
    let was = HANDLING_SEND_EVENT.swap(true, Ordering::Relaxed);
    unsafe {
        let _: () = msg_send![super(this, class!(NSApplication)), sendEvent: event];
    }
    HANDLING_SEND_EVENT.store(was, Ordering::Relaxed);
}

/// Makes gpui-fast's `GPUIApplication` conform to the NSApplication protocols Chromium checks. Call after the
/// CEF framework is loaded (it defines the protocols) and before CEF initializes; the running app
/// picks the methods up. Idempotent.
pub(crate) fn install_app_protocol() -> Result<(), String> {
    let class = AnyClass::get(c"GPUIApplication").ok_or("GPUIApplication is not registered")?;
    let mut protocols = Vec::new();
    // ponytail: CEF's header also declares CefAppProtocol, but libcef never checks it (the
    // framework does not even contain its name), so only the two Chromium checks are added.
    for name in [c"CrAppProtocol", c"CrAppControlProtocol"] {
        protocols.push(AnyProtocol::get(name).ok_or_else(|| format!("{name:?} is not loaded"))?);
    }
    let class = class as *const AnyClass as *mut AnyClass;
    let methods: [(Sel, Imp, &std::ffi::CStr); 3] = unsafe {
        [
            (
                sel!(isHandlingSendEvent),
                std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel) -> Bool, Imp>(
                    is_handling_send_event,
                ),
                c"B@:",
            ),
            (
                sel!(setHandlingSendEvent:),
                std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, Bool), Imp>(
                    set_handling_send_event,
                ),
                c"v@:B",
            ),
            (
                sel!(sendEvent:),
                std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject), Imp>(
                    send_event,
                ),
                c"v@:@",
            ),
        ]
    };
    unsafe {
        // Both return NO when the method or protocol is already there, which is what makes a
        // second call a no-op.
        for (sel, imp, types) in methods {
            ffi::class_addMethod(class, sel, imp, types.as_ptr());
        }
        for protocol in protocols {
            ffi::class_addProtocol(class, protocol);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::runtime::{AnyClass, AnyProtocol};
    use objc2::sel;

    fn load_from_cef_path() -> Option<()> {
        let dir = std::env::var_os("CEF_PATH")?;
        let lib = std::path::Path::new(&dir)
            .join("Chromium Embedded Framework.framework/Chromium Embedded Framework");
        let lib = std::ffi::CString::new(lib.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(cef::load_library(Some(unsafe { &*lib.as_ptr() })), 1);
        Some(())
    }

    #[test]
    fn gpui_application_speaks_cef() {
        // Keeps gpui-fast-macos linked, so its #[ctor] registers GPUIApplication.
        std::hint::black_box(gpui_kit::application as fn() -> _);
        let Some(()) = load_from_cef_path() else {
            return eprintln!("SKIPPED: CEF_PATH not set");
        };
        install_app_protocol().unwrap();
        install_app_protocol().unwrap();
        let class = AnyClass::get(c"GPUIApplication").unwrap();
        assert!(class.responds_to(sel!(isHandlingSendEvent)));
        assert!(class.responds_to(sel!(setHandlingSendEvent:)));
        for name in [c"CrAppProtocol", c"CrAppControlProtocol"] {
            assert!(
                class.conforms_to(AnyProtocol::get(name).unwrap()),
                "{name:?}"
            );
        }
    }
}
