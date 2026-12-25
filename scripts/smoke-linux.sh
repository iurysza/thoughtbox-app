#!/usr/bin/env bash
# Proves the Linux app opens a window: starts it on a virtual X11 display with a software
# Vulkan driver and waits for the window and the control socket.
# Needs xvfb, x11-utils and mesa-vulkan-drivers.
#   ./scripts/smoke-linux.sh [bin-dir]
set -euo pipefail

BIN_DIR="$(cd "${1:-$(dirname "${BASH_SOURCE[0]}")/../target/debug}" && pwd)"
if [ -z "${TBX_SMOKE_INNER:-}" ]; then
  TBX_SMOKE_INNER=1 exec xvfb-run -a -s "-screen 0 1280x900x24" "${BASH_SOURCE[0]}" "$BIN_DIR"
fi

HOME="$(mktemp -d)"
export HOME THOUGHTBOX_KEYCHAIN=off THOUGHTBOX_SILENT=1
unset WAYLAND_DISPLAY XDG_DATA_HOME XDG_CONFIG_HOME
"$BIN_DIR/thoughtbox-app" >"$HOME/app.log" 2>&1 &
APP=$!
trap 'kill "$APP" 2>/dev/null || true; rm -rf "$HOME"' EXIT

for _ in $(seq 60); do
  if ! kill -0 "$APP" 2>/dev/null; then
    echo "error: thoughtbox-app exited early" >&2
    cat "$HOME/app.log" >&2
    exit 1
  fi
  if xwininfo -root -tree | grep -q '"Thoughtbox"' && "$BIN_DIR/thoughtbox" windows --json; then
    sleep 3 # long enough for the first frames to fail if they are going to
    kill -0 "$APP" || { cat "$HOME/app.log" >&2; exit 1; }
    echo "==> Thoughtbox opened a window"
    exit 0
  fi
  sleep 1
done
echo "error: no Thoughtbox window after 60 s" >&2
cat "$HOME/app.log" >&2
exit 1
