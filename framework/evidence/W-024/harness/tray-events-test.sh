#!/usr/bin/env bash
set -euo pipefail
rm -rf /tmp/w024/tray-events
mkdir -p /tmp/w024/tray-events
export LIBGL_ALWAYS_SOFTWARE=1

dbus-run-session -- bash -c '
  set -u
  export XDG_RUNTIME_DIR=/run/user/1000
  export WAYLAND_DISPLAY=wayland-wrone
  export WRONE_SOCKET=/tmp/w024/runtime-tray-events/wrone/daemon.sock
  rm -rf /tmp/w024/runtime-tray-events
  mkdir -p /tmp/w024/runtime-tray-events
  chmod 700 /tmp/w024/runtime-tray-events
  gnome-shell --headless --virtual-monitor 1280x800 --wayland-display=wayland-wrone --no-x11 >/tmp/w024/tray-events/gnome-shell.log 2>&1 &
  spid=$!
  for i in $(seq 1 100); do [ -S "/run/user/1000/wayland-wrone" ] && break; sleep 0.2; done
  sleep 3
  XDG_RUNTIME_DIR=/tmp/w024/runtime-tray-events /usr/bin/wrone daemon --mock --foreground --config /tmp/w024/a11y/config.toml >/tmp/w024/tray-events/daemon.log 2>&1 &
  dpid=$!
  for i in $(seq 1 100); do [ -S "$WRONE_SOCKET" ] && break; sleep 0.2; done
  /usr/bin/wrone-tray --socket "$WRONE_SOCKET" --config /tmp/w024/a11y/config.toml >/tmp/w024/tray-events/tray.log 2>&1 &
  tpid=$!
  sleep 3
  timeout 30 python3 /tmp/w024-tray-events.py >/tmp/w024/tray-events/events.log 2>&1 || echo "events rc=$?" >>/tmp/w024/tray-events/events.log
  pgrep -af "^/usr/bin/wrone-settings --config" >/tmp/w024/tray-events/settings-ps.log 2>&1 || true
  settings_pid=$(pgrep -f "^/usr/bin/wrone-settings --config" | head -1 || true)
  sleep 1
  timeout 30 python3 /tmp/w024-tray-quit.py >/tmp/w024/tray-events/quit.log 2>&1 || echo "quit rc=$?" >>/tmp/w024/tray-events/quit.log
  sleep 2
  if kill -0 $tpid 2>/dev/null; then
    echo "tray_alive_after_quit=yes" >/tmp/w024/tray-events/tray-exit.log
  else
    echo "tray_alive_after_quit=no" >/tmp/w024/tray-events/tray-exit.log
  fi
  [ -n "${settings_pid:-}" ] && kill -9 "$settings_pid" 2>/dev/null || true
  kill -9 $tpid $dpid $spid 2>/dev/null || true
'
echo "== events =="
cat /tmp/w024/tray-events/events.log
echo "== settings process =="
cat /tmp/w024/tray-events/settings-ps.log
echo "== quit =="
cat /tmp/w024/tray-events/quit.log
echo "== tray exit =="
cat /tmp/w024/tray-events/tray-exit.log
echo "== tray log =="
cat /tmp/w024/tray-events/tray.log
echo "== daemon log =="
tail -15 /tmp/w024/tray-events/daemon.log
