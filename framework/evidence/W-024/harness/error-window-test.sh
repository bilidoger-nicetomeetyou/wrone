#!/usr/bin/env bash
set -euo pipefail
export XDG_RUNTIME_DIR=/run/user/1000
export LIBGL_ALWAYS_SOFTWARE=1
mkdir -p /tmp/w024/error-window
cp /tmp/w024/a11y/config.toml /tmp/w024/error-window/config.toml
chmod 600 /tmp/w024/error-window/config.toml
sed -i 's/^sample_rate = .*/sample_rate = 100/' /tmp/w024/error-window/config.toml

dbus-run-session -- bash -c '
  set -u
  gnome-shell --headless --virtual-monitor 1280x800 --wayland-display=wayland-wrone --no-x11 >/tmp/w024/error-window/gnome-shell.log 2>&1 &
  shell_pid=$!
  for i in $(seq 1 100); do [ -S "$XDG_RUNTIME_DIR/wayland-wrone" ] && break; sleep 0.2; done
  export WAYLAND_DISPLAY=wayland-wrone
  /usr/bin/wrone-settings --config /tmp/w024/error-window/config.toml >/tmp/w024/error-window/settings.log 2>&1 &
  settings_pid=$!
  sleep 4
  timeout 40 python3 /tmp/w024-error-window.py >/tmp/w024/error-window/probe.log 2>&1 || echo "probe rc=$?" >>/tmp/w024/error-window/probe.log
  sleep 1
  if kill -0 $settings_pid 2>/dev/null; then
    echo "settings_alive_after_close=yes" >>/tmp/w024/error-window/probe.log
    kill -9 $settings_pid 2>/dev/null || true
  else
    echo "settings_alive_after_close=no" >>/tmp/w024/error-window/probe.log
  fi
  kill -9 $shell_pid 2>/dev/null || true
'
cat /tmp/w024/error-window/probe.log
echo "== settings log =="
cat /tmp/w024/error-window/settings.log
