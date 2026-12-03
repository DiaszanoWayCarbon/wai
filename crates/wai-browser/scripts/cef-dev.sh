#!/bin/sh
# Development helpers for the CEF spike (macOS arm64).
#   cef-dev.sh fetch   install the CEF distribution at $CEF_PATH (default ~/.local/share/cef)
#   cef-dev.sh env     print the exports a CEF build needs
set -eu
export PATH="$HOME/.cargo/bin:$PATH"
CEF_PATH="${CEF_PATH:-$HOME/.local/share/cef}"
VERSION=158.0.0

print_env() {
  echo "export CEF_PATH=\"$CEF_PATH\""
  echo "export DYLD_FALLBACK_LIBRARY_PATH=\"$CEF_PATH:$CEF_PATH/Chromium Embedded Framework.framework/Libraries\""
}

case "${1:-}" in
  fetch)
    command -v export-cef-dir >/dev/null || cargo install "export-cef-dir@=$VERSION" --locked
    [ -f "$CEF_PATH/archive.json" ] || export-cef-dir --force "$CEF_PATH"
    print_env
    ;;
  env) print_env ;;
  *) echo "usage: $0 fetch|env" >&2; exit 2 ;;
esac
