#!/usr/bin/env bash
set -euo pipefail
export LIBGL_ALWAYS_SOFTWARE=1
original=$(gsettings get org.gnome.shell enabled-extensions)
gsettings set org.gnome.shell enabled-extensions "['ubuntu-appindicators@ubuntu.com']"

rm -rf /tmp/w024/runtime
mkdir -p /tmp/w024/runtime
chmod 700 /tmp/w024/runtime

dbus-run-session -- bash -c '
  set -u
  export XDG_RUNTIME_DIR=/run/user/1000
  export WAYLAND_DISPLAY=wayland-wrone
  export WRONE_SOCKET=/tmp/w024/runtime/wrone/daemon.sock
  gnome-shell --headless --virtual-monitor 1280x800 --wayland-display=wayland-wrone --no-x11 >/tmp/w024/shell-menu.log 2>&1 &
  spid=$!
  for i in $(seq 1 100); do [ -S "/run/user/1000/wayland-wrone" ] && break; sleep 0.2; done
  sleep 3
  XDG_RUNTIME_DIR=/tmp/w024/runtime /usr/bin/wrone daemon --mock --foreground --config /home/ubuntu/.config/wrone/config.toml >/tmp/w024/shell-menu-daemon.log 2>&1 &
  dpid=$!
  for i in $(seq 1 100); do [ -S "$WRONE_SOCKET" ] && break; sleep 0.2; done
  /usr/bin/wrone-tray --socket "$WRONE_SOCKET" --config /home/ubuntu/.config/wrone/config.toml >/tmp/w024/shell-menu-tray.log 2>&1 &
  tpid=$!
  sleep 4
  timeout 40 python3 /tmp/w024-shell-menu-probe.py >/tmp/w024/shell-menu-probe.log 2>&1 || echo "python rc=$?" >>/tmp/w024/shell-menu-probe.log
  kill $tpid 2>/dev/null || true
  kill $dpid 2>/dev/null || true
  kill $spid 2>/dev/null || true
  wait $tpid 2>/dev/null || true
  wait $dpid 2>/dev/null || true
  wait $spid 2>/dev/null || true
'
gsettings set org.gnome.shell enabled-extensions "$original"
echo "== probe =="
cat /tmp/w024/shell-menu-probe.log
echo "== tray =="
tail -5 /tmp/w024/shell-menu-tray.log
