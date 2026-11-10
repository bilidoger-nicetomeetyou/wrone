#!/usr/bin/env bash
set -euo pipefail
export XDG_RUNTIME_DIR=/run/user/1000
export LIBGL_ALWAYS_SOFTWARE=1
mkdir -p /tmp/w024/smoke
dbus-run-session -- bash -c '
  set -u
  gnome-shell --headless --virtual-monitor 1280x800 --wayland-display=wayland-wrone --no-x11 >/tmp/w024/smoke/gnome-shell.log 2>&1 &
  spid=$!
  for i in $(seq 1 100); do [ -S "$XDG_RUNTIME_DIR/wayland-wrone" ] && break; sleep 0.2; done
  export WAYLAND_DISPLAY=wayland-wrone
  timeout 30 /usr/bin/wrone-settings --smoke-test >/tmp/w024/smoke/smoke.log 2>&1 || echo "smoke rc=$?" >>/tmp/w024/smoke/smoke.log
  kill -9 $spid 2>/dev/null || true
'
cat /tmp/w024/smoke/smoke.log
