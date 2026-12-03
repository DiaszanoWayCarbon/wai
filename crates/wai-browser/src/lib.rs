#[cfg(all(target_os = "macos", feature = "cef"))]
mod mac_app;
#[cfg(all(target_os = "macos", feature = "cef"))]
pub use mac_app::install_app_protocol;
