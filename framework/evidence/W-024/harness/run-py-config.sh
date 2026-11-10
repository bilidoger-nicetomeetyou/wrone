#!/usr/bin/env bash
set -euo pipefail
pyfile="${1:?usage: w024-run-py-config.sh PYFILE OUTFILE CONFIG}"
outfile="${2:?}"
config="${3:?}"
export XDG_RUNTIME_DIR=/run/user/1000
export LIBGL_ALWAYS_SOFTWARE=1
mkdir -p /tmp/w024

dbus-run-session -- bash -c "
  set -u
  gnome-shell --headless --virtual-monitor 1280x800 --wayland-display=wayland-wrone --no-x11 >/tmp/w024/gnome-shell-py.log 2>&1 &
  shell_pid=\$!
  for i in \$(seq 1 100); do [ -S \"\$XDG_RUNTIME_DIR/wayland-wrone\" ] && break; sleep 0.2; done
  export WAYLAND_DISPLAY=wayland-wrone
  /usr/bin/wrone-settings --config \"$config\" >/tmp/w024/settings-py.log 2>&1 &
  settings_pid=\$!
  sleep 4
  timeout 60 python3 \"$pyfile\" >\"$outfile\" 2>&1 || echo \"python rc=\$?\" >>\"$outfile\"
  kill \$settings_pid 2>/dev/null || true
  wait \$settings_pid 2>/dev/null || true
  kill \$shell_pid 2>/dev/null || true
  wait \$shell_pid 2>/dev/null || true
"
