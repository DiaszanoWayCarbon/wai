#!/bin/sh
# Development helpers for the CEF spike (macOS arm64).
#   cef-dev.sh fetch   install the CEF distribution at $CEF_PATH (default ~/.local/share/cef)
#   cef-dev.sh env     print the exports a CEF build needs
#   cef-dev.sh bundle  build target/debug/wai-browser-spike.app with the framework and helpers
set -eu
export PATH="$HOME/.cargo/bin:$PATH"
CEF_PATH="${CEF_PATH:-$HOME/.local/share/cef}"
VERSION=158.0.0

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

bundle() {
  name=wai-browser-spike
  id=dev.wai.browser-spike
  bin="${CARGO_TARGET_DIR:-target}/debug"
  app="$bin/$name.app"
  CEF_PATH="$CEF_PATH" cargo build -p wai-browser --features "cef ${SPIKE_FEATURES:-}" --bin "$name" --bin wai-browser-helper
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"
  cp "$bin/$name" "$app/Contents/MacOS/$name"
  plist "$app" "$name" "$id"
  rsync -a --delete "$CEF_PATH/Chromium Embedded Framework.framework" "$app/Contents/Frameworks/"
  for kind in "" " (GPU)" " (Renderer)" " (Plugin)" " (Alerts)"; do
    helper="$name Helper$kind"
    dir="$app/Contents/Frameworks/$helper.app"
    mkdir -p "$dir/Contents/MacOS"
    cp "$bin/wai-browser-helper" "$dir/Contents/MacOS/$helper"
    plist "$dir" "$helper" "$id.helper" "<key>LSUIElement</key><true/>"
  done
  echo "$app"
}

case "${1:-}" in
  fetch)
    command -v export-cef-dir >/dev/null || cargo install "export-cef-dir@=$VERSION" --locked
    [ -f "$CEF_PATH/archive.json" ] || export-cef-dir --force "$CEF_PATH"
    print_env
    ;;
  env) print_env ;;
  bundle) bundle ;;
  *) echo "usage: $0 fetch|env|bundle" >&2; exit 2 ;;
esac
