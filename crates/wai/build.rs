//! `WAI_BUILD`: the short hash of the commit wai is built from; empty outside a git checkout or
//! without `git`. The top bar shows it beside the version, so each build can be told apart.
//! No `--dirty`: release.yml edits Cargo.toml before building when it signs.
//!
//! `cfg(browser)`: the embedded Chromium is in this build (the `browser` feature, on macOS or
//! Windows).

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    out.status.success().then_some(text)
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(browser)");
    let var = |name| std::env::var(name).unwrap_or_default();
    let os = var("CARGO_CFG_TARGET_OS");
    if std::env::var_os("CARGO_FEATURE_BROWSER").is_some()
        && matches!(os.as_str(), "macos" | "windows")
    {
        println!("cargo:rustc-cfg=browser");
        // libcef.dll loads on the first page, not at launch: wai starts without it, and the
        // browser then says it is missing (wai-browser's runtime checks for it first).
        if os == "windows" && var("CARGO_CFG_TARGET_ENV") == "msvc" {
            println!("cargo:rustc-link-arg=/DELAYLOAD:libcef.dll");
        }
    }
    let build = git(&["describe", "--always", "--exclude=*"]).unwrap_or_default();
    println!("cargo:rustc-env=WAI_BUILD={build}");
    // A checkout writes HEAD; a commit, the index (a worktree's own). Nothing else reruns this;
    // outside a checkout, cargo's default (any file of the crate) stands.
    for file in ["HEAD", "index"] {
        if let Some(path) = git(&["rev-parse", "--git-path", file]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}
