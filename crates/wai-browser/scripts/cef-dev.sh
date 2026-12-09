#!/bin/sh
# Development helpers for the embedded Chromium. `release` runs on macOS and on Windows (Git Bash);
# the rest is macOS only.
#   cef-dev.sh fetch   install the CEF distribution at $CEF_PATH (default ~/.local/share/cef)
#   cef-dev.sh env     print the exports a CEF build needs
#   cef-dev.sh bundle [spike|wai]
#                      build target/debug/wai-browser-spike.app (default), or target/debug/wai.app
#                      (wai with the `browser` feature), with the framework and helpers
#   cef-dev.sh release write the framework and the release helpers to target/release/cef, where
#                      `cargo packager --release` picks them up (crates/wai/Cargo.toml). Windows: the
#                      runtime files and wai-browser-helper.exe, for the installer to put beside wai.exe
set -eu
cd "$(dirname "$0")/../../.."
export PATH="$HOME/.cargo/bin:$PATH"
CEF_PATH="${CEF_PATH:-$HOME/.local/share/cef}"
VERSION=158.1.0

print_env() {
  echo "export CEF_PATH=\"$CEF_PATH\""
  echo "export DYLD_FALLBACK_LIBRARY_PATH=\"$CEF_PATH:$CEF_PATH/Chromium Embedded Framework.framework/Libraries\""
}

# plist <app> <executable> <identifier> [extra keys]
plist() {
  cat > "$1/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>$2</string>
<key>CFBundleIdentifier</key><string>$3</string>
<key>CFBundleName</key><string>$2</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.0.1</string>
<key>CFBundleVersion</key><string>0.0.1</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
${4:-}
</dict></plist>
PLIST
}

fetch() {
  if [ ! -f "$CEF_PATH/archive.json" ]; then
    command -v export-cef-dir >/dev/null || cargo install "export-cef-dir@=$VERSION" --locked
    export-cef-dir --force "$CEF_PATH"
  fi
}

# helpers <helper binary> <Frameworks dir> <app name> <bundle id>: the framework and the five helper
# apps CEF looks for beside it ("<app name> Helper (GPU).app" and so on).
helpers() {
  rsync -a --delete "$CEF_PATH/Chromium Embedded Framework.framework" "$2/"
  for kind in "" " (GPU)" " (Renderer)" " (Plugin)" " (Alerts)"; do
    helper="$3 Helper$kind"
    dir="$2/$helper.app"
    mkdir -p "$dir/Contents/MacOS"
    cp "$1" "$dir/Contents/MacOS/$helper"
    plist "$dir" "$helper" "$4" "<key>LSUIElement</key><true/>"
  done
}

bundle() {
  bin="${CARGO_TARGET_DIR:-target}/debug"
  case "${1:-spike}" in
    spike)
      name=wai-browser-spike
      id=dev.wai.browser-spike
      CEF_PATH="$CEF_PATH" cargo build -p wai-browser --features "cef ${SPIKE_FEATURES:-}" --bin "$name" --bin wai-browser-helper
      ;;
    wai)
      name=wai
      id=dev.wai.browser
      CEF_PATH="$CEF_PATH" cargo build -p wai --features browser
      CEF_PATH="$CEF_PATH" cargo build -p wai-browser --features cef --bin wai-browser-helper
      ;;
    *) echo "usage: $0 bundle [spike|wai]" >&2; exit 2 ;;
  esac
  app="$bin/$name.app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"
  cp "$bin/$name" "$app/Contents/MacOS/$name"
  plist "$app" "$name" "$id"
  helpers "$bin/wai-browser-helper" "$app/Contents/Frameworks" "$name" "$id.helper"
  echo "$app"
}

release() {
  fetch
  CEF_PATH="$CEF_PATH" cargo build --release -p wai-browser --features cef --bin wai-browser-helper
  out="${CARGO_TARGET_DIR:-target}/release/cef"
  mkdir -p "$out"
  case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*)
      cp "$CEF_PATH"/*.dll "$CEF_PATH"/*.pak "$CEF_PATH"/*.dat "$CEF_PATH"/*.bin "$CEF_PATH"/vk_swiftshader_icd.json "$out/"
      cp -r "$CEF_PATH/locales" "$out/"
      cp "${CARGO_TARGET_DIR:-target}/release/wai-browser-helper.exe" "$out/"
      echo "$out"
      return
      ;;
  esac
  helpers "${CARGO_TARGET_DIR:-target}/release/wai-browser-helper" "$out" wai app.wai.ide.helper
  echo "$out"
}

case "${1:-}" in
  fetch) fetch; print_env ;;
  env) print_env ;;
  bundle) bundle "${2:-}" ;;
  release) release ;;
  *) echo "usage: $0 fetch|env|bundle [spike|wai]|release" >&2; exit 2 ;;
esac
