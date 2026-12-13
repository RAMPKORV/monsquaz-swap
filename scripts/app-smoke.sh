#!/usr/bin/env bash
# Installed-app smoke: drive the built Tauri app (not the demo, not mocks)
# with tauri-driver and WebKitWebDriver on a virtual display, from empty data
# folders. The steps are in scripts/app-smoke.mjs: first launch guidance, no
# opaque id, every view, the sidebar after a scroll, the native dialogs, the
# success-toast lifetime, an existing event on the setup page, and a restart.
#
# Linux only; scripts/app-smoke.ps1 runs the same steps on Windows.
# Requirements:
#   - the app binary: pnpm tauri build --debug --no-bundle
#   - apt: webkit2gtk-driver xvfb xdotool dbus-x11
#   - tauri-driver: cargo install tauri-driver --version "$TAURI_DRIVER_VERSION" --locked
#
# Usage: scripts/app-smoke.sh [app-binary]
set -euo pipefail
cd "$(dirname "$0")/.."

TAURI_DRIVER_VERSION="2.1.0"
APP="$(realpath "${1:-target/debug/monsquaz-swap}")"
OUT="$PWD/target/app-smoke"

for tool in cargo curl tauri-driver WebKitWebDriver xvfb-run xdotool dbus-run-session node; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "$tool is required. See the header of scripts/app-smoke.sh." >&2
    exit 1
  fi
done
if ! cargo install --list 2>/dev/null | grep -q "^tauri-driver v$TAURI_DRIVER_VERSION:"; then
  echo "tauri-driver $TAURI_DRIVER_VERSION is required:" >&2
  echo "  cargo install tauri-driver --version $TAURI_DRIVER_VERSION --locked" >&2
  exit 1
fi
if [ ! -x "$APP" ]; then
  echo "The app binary $APP does not exist. Run: pnpm tauri build --debug --no-bundle" >&2
  exit 1
fi

# The app resolves openmpt123 next to its binary first (D-091). Stage the
# sidecar for this smoke, as the installer does. A missing copy is also a
# valid run: the smoke then asserts the reported degradation.
SIDECAR="$(dirname "$APP")/openmpt123"
if [ ! -x "$SIDECAR" ]; then
  TARGET_TRIPLE="$(rustc -vV | awk '/^host:/ {print $2}')"
  BUILT="src-tauri/binaries/openmpt123-$TARGET_TRIPLE"
  if [ -x "$BUILT" ]; then
    cp "$BUILT" "$SIDECAR"
  elif command -v openmpt123 >/dev/null 2>&1; then
    cp "$(command -v openmpt123)" "$SIDECAR"
  fi
fi
if [ -x "$SIDECAR" ]; then
  export MSW_SMOKE_SIDECAR=1
else
  export MSW_SMOKE_SIDECAR=0
fi

# A true first launch: empty data, config, cache, and no stored bot token.
rm -rf "$OUT"
mkdir -p "$OUT"/{data,config,cache,state}
export XDG_DATA_HOME="$OUT/data" XDG_CONFIG_HOME="$OUT/config"
export XDG_CACHE_HOME="$OUT/cache" XDG_STATE_HOME="$OUT/state"
export WEBKIT_DISABLE_COMPOSITING_MODE=1
# The smoke binary must not add a sign-in item on the machine that runs it.
export MSW_NO_AUTOSTART=1
unset WAYLAND_DISPLAY

xvfb-run -a -s "-screen 0 1280x800x24" dbus-run-session -- bash -c '
  tauri-driver >"$0/driver.log" 2>&1 &
  driver=$!
  trap "kill $driver 2>/dev/null || true" EXIT
  for _ in $(seq 50); do
    curl -fs http://127.0.0.1:4444/status >/dev/null 2>&1 && break
    sleep 0.2
  done
  timeout 300 node scripts/app-smoke.mjs "$1" "$0/screens"
' "$OUT" "$APP"
