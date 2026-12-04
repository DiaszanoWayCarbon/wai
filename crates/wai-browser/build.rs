//! Windows: the helper declares Windows 10 support in its manifest, as CEF's own helpers do;
//! without it Windows reports itself to Chromium as 8. wai.exe gets one from GPUI.
//! libcef.dll is delay-loaded, as in wai: the tests never call into it, so they run where it isn't
//! (a cached CI build skips cef-dll-sys's copy of it), and the helper loads it beside itself.
fn main() {
    let var = |name| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") == "windows"
        && var("CARGO_CFG_TARGET_ENV") == "msvc"
        && std::env::var_os("CARGO_FEATURE_CEF").is_some()
    {
        let manifest = format!(
            "{}/src/bin/wai-browser-helper.manifest",
            var("CARGO_MANIFEST_DIR")
        );
        println!("cargo:rerun-if-changed={manifest}");
        println!("cargo:rustc-link-arg=/DELAYLOAD:libcef.dll");
        println!("cargo:rustc-link-arg-bin=wai-browser-helper=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=wai-browser-helper=/MANIFESTINPUT:{manifest}");
    }
}
