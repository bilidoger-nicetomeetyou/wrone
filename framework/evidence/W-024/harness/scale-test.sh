#!/usr/bin/env bash
set -euo pipefail
export XDG_RUNTIME_DIR=/run/user/1000
export LIBGL_ALWAYS_SOFTWARE=1
mkdir -p /tmp/w024/scale
cp /tmp/w024/a11y/config.toml /tmp/w024/scale/config.toml
chmod 600 /tmp/w024/scale/config.toml

dbus-run-session -- bash -c '
  set -u
  gnome-shell --headless --virtual-monitor 1280x800 --wayland-display=wayland-wrone --no-x11 >/tmp/w024/scale/gnome-shell.log 2>&1 &
  shell_pid=$!
  for i in $(seq 1 100); do [ -S "$XDG_RUNTIME_DIR/wayland-wrone" ] && break; sleep 0.2; done
  export WAYLAND_DISPLAY=wayland-wrone
  run_mode() {
    mode="$1"
    shift
    env "$@" W024_MODE="$mode" /usr/bin/wrone-settings --config /tmp/w024/scale/config.toml >/tmp/w024/scale/settings-$mode.log 2>&1 &
    spid=$!
    sleep 4
    env W024_MODE="$mode" timeout 40 python3 /tmp/w024-scale-probe.py >"/tmp/w024/scale/$mode.log" 2>&1 || echo "probe rc=$?" >>"/tmp/w024/scale/$mode.log"
    kill -9 $spid 2>/dev/null || true
    sleep 1
  }
  run_mode normal
  run_mode dark GTK_THEME=Adwaita:dark
  run_mode scale200 GDK_SCALE=2
  run_mode dark200 GTK_THEME=Adwaita:dark GDK_SCALE=2
  kill -9 $shell_pid 2>/dev/null || true
'
for mode in normal dark scale200 dark200; do
  echo "== $mode =="
  cat "/tmp/w024/scale/$mode.log"
done
