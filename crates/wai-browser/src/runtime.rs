use std::cell::RefCell;
use std::net::TcpListener;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use cef::*;

/// Longest gap between two `do_message_loop_work` calls, whatever CEF scheduled.
const MAX_WAIT: Duration = Duration::from_millis(33);

/// CEF running in this process, pumped from GPUI's main thread.
pub struct Runtime {
    pub debug_port: u16,
    cache_dir: PathBuf,
    pump: async_channel::Receiver<i64>,
    driver: Option<gpui_kit::Task<()>>,
    browsers: Browsers,
    _app: App,
}

/// Open browsers; `BrowserView` adds them and removes them in `on_before_close`. Empty once CEF
/// has shut down.
#[derive(Clone, Default)]
pub struct Browsers(pub(crate) Rc<RefCell<Vec<Browser>>>);

#[derive(Clone)]
struct Pump {
    tx: async_channel::Sender<i64>,
}

wrap_browser_process_handler! {
    struct PumpHandler {
        pump: Pump,
    }

    impl BrowserProcessHandler {
        // Called from any thread.
        fn on_schedule_message_pump_work(&self, delay_ms: i64) {
            let _ = self.pump.tx.try_send(delay_ms);
        }
    }
}

wrap_app! {
    struct WaiApp {
        pump: Pump,
    }

    impl App {
        fn on_before_command_line_processing(
            &self,
            _process_type: Option<&CefStringUtf16>,
            command_line: Option<&mut CommandLine>,
        ) {
            if let Some(command_line) = command_line
                && cfg!(target_os = "macos")
            {
                // No Keychain prompt for Chromium's cookie encryption key.
                command_line.append_switch(Some(&"use-mock-keychain".into()));
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(PumpHandler::new(self.pump.clone()))
        }
    }
}

/// Loads the framework from the bundle and makes the app speak Chromium's NSApplication protocols.
#[cfg(target_os = "macos")]
fn load(exe: &std::path::Path) -> Result<Option<PathBuf>, String> {
    use cef::library_loader::LibraryLoader;
    let missing = || format!("Chromium framework not found next to {}", exe.display());
    // LibraryLoader::new panics on a missing framework.
    let framework = exe.parent().map(|dir| {
        dir.join("../Frameworks/Chromium Embedded Framework.framework/Chromium Embedded Framework")
    });
    if !framework.is_some_and(|f| f.exists()) {
        return Err(missing());
    }
    let loader = LibraryLoader::new(exe, false);
    if !loader.load() {
        return Err(missing());
    }
    // Never unloaded: a view may drop its `Browser` after shutdown, and that release runs
    // framework code.
    std::mem::forget(loader);
    crate::mac_app::install_app_protocol()?;
    // CEF finds the helper apps beside the framework by name.
    Ok(None)
}

/// Checks that libcef.dll and the helper sit beside the exe: wai delay-loads libcef.dll
/// (crates/wai/build.rs), so its first call loads it from there. Returns the helper's path.
#[cfg(target_os = "windows")]
fn load(exe: &std::path::Path) -> Result<Option<PathBuf>, String> {
    let dir = exe.parent().ok_or("wai has no folder")?;
    for file in ["libcef.dll", "wai-browser-helper.exe"] {
        if !dir.join(file).exists() {
            return Err(format!(
                "Chromium framework not found next to {} ({file})",
                exe.display()
            ));
        }
    }
    Ok(Some(dir.join("wai-browser-helper.exe")))
}

/// Loads CEF and initializes it, on GPUI's main thread.
pub fn start() -> Result<Runtime, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let helper = load(&exe)?;
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let (tx, pump) = async_channel::unbounded();
    let mut app = WaiApp::new(Pump { tx });
    let debug_port = free_port();
    // Chromium's process singleton lives in the cache dir: one per wai process.
    let cache_dir = std::env::temp_dir().join(format!("wai-browser-{}", std::process::id()));
    let settings = Settings {
        windowless_rendering_enabled: 1,
        external_message_pump: 1,
        // ponytail: renderers run unsandboxed on Windows; its sandbox needs CEF's bootstrap.exe
        // hosting wai's code in a DLL. Add that when the page grows past dev servers and docs.
        no_sandbox: cfg!(target_os = "windows").into(),
        browser_subprocess_path: helper
            .map(|h| h.to_string_lossy().as_ref().into())
            .unwrap_or_default(),
        remote_debugging_port: debug_port.into(),
        root_cache_path: cache_dir.to_string_lossy().as_ref().into(),
        ..Default::default()
    };
    let args = args::Args::new();
    if initialize(
        Some(args.as_main_args()),
        Some(&settings),
        Some(&mut app),
        std::ptr::null_mut(),
    ) != 1
    {
        return Err("CEF failed to initialize".into());
    }
    Ok(Runtime {
        debug_port,
        cache_dir,
        pump,
        driver: None,
        browsers: Browsers::default(),
        _app: app,
    })
}

impl Runtime {
    pub fn browsers(&self) -> Browsers {
        self.browsers.clone()
    }

    /// Runs CEF's work on GPUI's main thread when CEF asks for it, and at least every `MAX_WAIT`.
    pub fn drive(&mut self, cx: &mut gpui_kit::App) {
        let pump = self.pump.clone();
        self.driver = Some(cx.spawn(async move |cx| {
            let mut next = Instant::now();
            loop {
                let timer = cx
                    .background_executor()
                    .timer(next.saturating_duration_since(Instant::now()));
                let scheduled = smol::future::or(
                    async {
                        timer.await;
                        None
                    },
                    async {
                        match pump.recv().await {
                            Ok(delay) => Some(delay),
                            Err(_) => std::future::pending().await,
                        }
                    },
                )
                .await;
                match scheduled {
                    Some(delay) => {
                        next = Instant::now() + Duration::from_millis(delay.max(0) as u64)
                    }
                    None => {
                        do_message_loop_work();
                        next = Instant::now() + MAX_WAIT;
                    }
                }
            }
        }));
    }

    /// Closes every browser, lets CEF finish closing them (at most 2 s) and shuts CEF down.
    pub fn shutdown(mut self) {
        self.driver = None;
        let open: Vec<Browser> = self.browsers.0.borrow().clone();
        for browser in open {
            if let Some(host) = browser.host() {
                host.close_browser(1);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while !self.browsers.0.borrow().is_empty() && Instant::now() < deadline {
            do_message_loop_work();
            std::thread::sleep(Duration::from_millis(10));
        }
        cef::shutdown();
        // A view dropped from now on must not call into CEF.
        self.browsers.0.borrow_mut().clear();
        let _ = std::fs::remove_dir_all(&self.cache_dir);
    }
}

// ponytail: the port is free when checked, CEF binds it a moment later; a clash leaves CEF
// without a debug port (logged). Pass the listener's fd if that ever happens.
fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|addr| addr.port())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_port_is_usable() {
        let port = free_port();
        assert!(port >= 1024);
        TcpListener::bind(("127.0.0.1", port)).unwrap();
    }

    #[test]
    fn start_without_framework_is_an_error() {
        // The test binary has no framework beside it.
        let err = start().err().expect("no framework");
        assert!(err.contains("framework not found"), "{err}");
    }
}
