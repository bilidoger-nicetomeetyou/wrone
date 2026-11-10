#!/usr/bin/env bash
set -euo pipefail
export XDG_RUNTIME_DIR=/run/user/1000
export LIBGL_ALWAYS_SOFTWARE=1
rm -rf /tmp/w024/ro /tmp/w024/error
mkdir -p /tmp/w024/ro /tmp/w024/error
cp /home/ubuntu/.config/wrone/config.toml /tmp/w024/ro/config.toml
chmod 600 /tmp/w024/ro/config.toml
sha256sum /tmp/w024/ro/config.toml > /tmp/w024/error/before.sha
cp /tmp/w024/ro/config.toml /tmp/w024/error/before.toml
chmod 500 /tmp/w024/ro

dbus-run-session -- bash -c '
  set -u
  gnome-shell --headless --virtual-monitor 1280x800 --wayland-display=wayland-wrone --no-x11 >/tmp/w024/error/gnome-shell.log 2>&1 &
  shell_pid=$!
  for i in $(seq 1 100); do [ -S "$XDG_RUNTIME_DIR/wayland-wrone" ] && break; sleep 0.2; done
  export WAYLAND_DISPLAY=wayland-wrone
  /usr/bin/wrone-settings --config /tmp/w024/ro/config.toml >/tmp/w024/error/settings.log 2>&1 &
  settings_pid=$!
  sleep 4
  timeout 60 python3 /tmp/w024-atspi-error.py >/tmp/w024/error/interaction.log 2>&1 || echo "python rc=$?" >>/tmp/w024/error/interaction.log
  kill $settings_pid 2>/dev/null || true
  wait $settings_pid 2>/dev/null || true
  kill $shell_pid 2>/dev/null || true
  wait $shell_pid 2>/dev/null || true
'
chmod 700 /tmp/w024/ro
sha256sum /tmp/w024/ro/config.toml > /tmp/w024/error/after.sha
echo "before: $(cat /tmp/w024/error/before.sha)"
echo "after:  $(cat /tmp/w024/error/after.sha)"
cmp -s /tmp/w024/error/before.toml /tmp/w024/ro/config.toml && echo "bytes_unchanged=yes" || echo "bytes_unchanged=no"
ls -l /tmp/w024/ro/config.toml
cat /tmp/w024/error/interaction.log
