#!/usr/bin/env bash
# W-017 acceptance gate: StatusNotifierItem + DBusMenu tray.
#
# The unit/integration suite runs against a private dbus-daemon. The live
# section additionally registers the real tray icon on the user's session bus
# and drives it with the mock daemon; it is skipped (NOT_RUN) when no
# org.kde.StatusNotifierWatcher is present.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN=stable
export CARGO_NET_OFFLINE=true

BIN="$ROOT/target/debug/wrone"
TRAY="$ROOT/target/debug/wrone-tray"
WORK="${WRONE_W017_DIR:-/tmp/opencode/w017-verify}"
RUNTIME="$WORK/runtime"
SOCKET="$RUNTIME/wrone/daemon.sock"
TRAY_LOG="$WORK/tray.log"
DAEMON_LOG="$WORK/daemon.log"

rm -rf "$WORK"
mkdir -p "$RUNTIME" "$WORK/config" "$WORK/data" "$WORK/cache"
export XDG_RUNTIME_DIR="$RUNTIME"
export XDG_CONFIG_HOME="$WORK/config"
export XDG_DATA_HOME="$WORK/data"
export XDG_CACHE_HOME="$WORK/cache"
# Keep the real HOME/CARGO_HOME/RUSTUP_HOME for the offline cargo cache.
unset WRONE_MODELS_DIR WRONE_MODELS_MANIFEST

DAEMON_PID=""
TRAY_PID=""
SERVICE=""

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

cleanup() {
  if [[ -n "$TRAY_PID" ]]; then
    kill "$TRAY_PID" 2>/dev/null || true
    wait "$TRAY_PID" 2>/dev/null || true
  fi
  if [[ -n "$DAEMON_PID" ]]; then
    kill "$DAEMON_PID" 2>/dev/null || true
    wait "$DAEMON_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

start_daemon() {
  "$BIN" daemon --mock --foreground --no-hotkeys >>"$DAEMON_LOG" 2>&1 &
  DAEMON_PID=$!
  for _ in $(seq 1 200); do
    [[ -S "$SOCKET" ]] && return 0
    kill -0 "$DAEMON_PID" 2>/dev/null || return 1
    sleep 0.05
  done
  return 1
}

wait_icon() {
  local expected="$1"
  for _ in $(seq 1 200); do
    if gdbus call --session --dest "$SERVICE" --object-path /StatusNotifierItem \
      --method org.freedesktop.DBus.Properties.Get \
      org.kde.StatusNotifierItem IconName 2>/dev/null | grep -q "$expected"; then
      return 0
    fi
    sleep 0.05
  done
  return 1
}

wait_status() {
  local expected="$1"
  for _ in $(seq 1 200); do
    if "$BIN" status 2>/dev/null | grep -q "^state: $expected$"; then
      return 0
    fi
    sleep 0.05
  done
  return 1
}

echo "== build =="
cargo build -p wrone-cli -p wrone-ui --bins --offline

echo "== format and clippy =="
cargo fmt --all -- --check
cargo clippy -p wrone-ui --all-targets --offline -- -D warnings

echo "== wrone-ui tests (unit + private-bus integration) =="
cargo test -p wrone-ui --offline 2>&1 | tee "$WORK/ui-tests.log"
grep -q "tray_degrades_without_a_watcher ... ok" "$WORK/ui-tests.log" \
  || fail "the missing-watcher integration test did not run"
grep -q "tray_registers_menu_clicks_and_status_updates ... ok" "$WORK/ui-tests.log" \
  || fail "the D-Bus registration integration test did not run"

echo "== live StatusNotifierWatcher registration =="
if [[ -z "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
  echo "NOT_RUN: live watcher registration (no session bus in this environment)"
else
  WATCHER_ITEMS="$(gdbus call --session --dest org.kde.StatusNotifierWatcher \
    --object-path /StatusNotifierWatcher \
    --method org.freedesktop.DBus.Properties.Get \
    org.kde.StatusNotifierWatcher RegisteredStatusNotifierItems 2>/dev/null || true)"
  if [[ -z "$WATCHER_ITEMS" ]]; then
    echo "NOT_RUN: live watcher registration (org.kde.StatusNotifierWatcher is not present)"
  else
    HOST_REGISTERED="$(gdbus call --session --dest org.kde.StatusNotifierWatcher \
      --object-path /StatusNotifierWatcher \
      --method org.freedesktop.DBus.Properties.Get \
      org.kde.StatusNotifierWatcher IsStatusNotifierHostRegistered 2>/dev/null || true)"
    grep -q "true" <<<"$HOST_REGISTERED" \
      || fail "the watcher has no StatusNotifierHost, so no icon can be displayed"

    start_daemon || fail "the mock daemon did not bind $SOCKET"

    "$TRAY" >"$WORK/tray.out" 2>"$TRAY_LOG" &
    TRAY_PID=$!

    for _ in $(seq 1 200); do
      WATCHER_ITEMS="$(gdbus call --session --dest org.kde.StatusNotifierWatcher \
        --object-path /StatusNotifierWatcher \
        --method org.freedesktop.DBus.Properties.Get \
        org.kde.StatusNotifierWatcher RegisteredStatusNotifierItems 2>/dev/null || true)"
      SERVICE="$(sed -n "s/.*\(org\.kde\.StatusNotifierItem-${TRAY_PID}-[0-9]*\).*/\1/p" \
        <<<"$WATCHER_ITEMS" | head -1)"
      [[ -n "$SERVICE" ]] && break
      kill -0 "$TRAY_PID" 2>/dev/null || fail "wrone-tray exited during registration"
      sleep 0.05
    done
    [[ -n "$SERVICE" ]] || fail "wrone-tray never appeared in RegisteredStatusNotifierItems"
    echo "registered: $SERVICE"

    LAYOUT="$(gdbus call --session --dest "$SERVICE" --object-path /MenuBar \
      --method com.canonical.dbusmenu.GetLayout -- 0 -1 "[]")"
    for label in "Start dictation" "Stop dictation" "Read selection aloud" \
      "Stop speaking" "Settings" "Quit tray"; do
      grep -q "$label" <<<"$LAYOUT" || fail "menu is missing '$label'"
    done
    [[ "$(grep -o "'label'" <<<"$LAYOUT" | wc -l)" -eq 6 ]] \
      || fail "menu does not expose exactly six labelled actions"
    echo "menu: 6 actions + separator"

    wait_icon "audio-input-microphone-symbolic" \
      || fail "initial tray icon is not the idle microphone"
    wait_status "Idle" || fail "daemon is not idle before the menu click"

    gdbus call --session --dest "$SERVICE" --object-path /MenuBar \
      --method com.canonical.dbusmenu.Event -- 1 clicked "<int32 0>" 0 >/dev/null
    wait_status "Listening" || fail "Start dictation menu item did not reach the daemon"
    wait_icon "media-record-symbolic" \
      || fail "tray icon did not follow the Listening state"
    gdbus call --session --dest "$SERVICE" --object-path /StatusNotifierItem \
      --method org.freedesktop.DBus.Properties.Get \
      org.kde.StatusNotifierItem ToolTip | grep -q "'Listening'" \
      || fail "tooltip did not follow the Listening state"
    echo "status: Idle -> Listening via DBusMenu.Event"

    kill "$DAEMON_PID"
    wait "$DAEMON_PID" 2>/dev/null || true
    DAEMON_PID=""
    wait_icon "dialog-error-symbolic" \
      || fail "tray did not switch to the error icon after the daemon stopped"
    gdbus call --session --dest "$SERVICE" --object-path /StatusNotifierItem \
      --method org.freedesktop.DBus.Properties.Get \
      org.kde.StatusNotifierItem Status | grep -q "NeedsAttention" \
      || fail "tray did not mark the daemon outage with NeedsAttention"
    echo "reconnect: daemon stop -> NeedsAttention"

    start_daemon || fail "the mock daemon did not restart"
    wait_icon "audio-input-microphone-symbolic" \
      || fail "tray did not recover after the daemon restart"
    echo "reconnect: daemon restart -> Idle"

    gdbus call --session --dest "$SERVICE" --object-path /MenuBar \
      --method com.canonical.dbusmenu.Event -- 7 clicked "<int32 0>" 0 >/dev/null
    for _ in $(seq 1 200); do
      kill -0 "$TRAY_PID" 2>/dev/null || break
      sleep 0.05
    done
    if kill -0 "$TRAY_PID" 2>/dev/null; then
      fail "Quit tray menu item did not stop wrone-tray"
    fi
    wait "$TRAY_PID" 2>/dev/null || true
    TRAY_PID=""
    echo "menu: Quit tray stopped the process"

    if grep -qi "panicked" "$TRAY_LOG"; then
      fail "tray log contains a panic"
    fi
  fi
fi

echo "== tray screenshot =="
SHOT="$WORK/wrone-tray.png"
if gdbus call --session --dest org.gnome.Shell.Screenshot \
  --object-path /org/gnome/Shell/Screenshot \
  --method org.gnome.Shell.Screenshot.Screenshot true false "$SHOT" \
  >"$WORK/screenshot.out" 2>"$WORK/screenshot.err"; then
  echo "NOT_RUN: tray screenshot saved to $SHOT; top-bar appearance still needs manual inspection"
else
  REASON="$(head -1 "$WORK/screenshot.err" 2>/dev/null || true)"
  echo "NOT_RUN: tray screenshot unavailable ($REASON)"
fi

echo
echo "W-017 functional gate PASS"
