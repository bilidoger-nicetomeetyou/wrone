#!/usr/bin/env bash
# W-037 tray failure-path test (run in wrone-vm).
#
# Verifies that:
#  - the tray menu requests `last_transcript`, not the removed selection item;
#  - a daemon rejection produces a visible notify-send message;
#  - a successful action does not produce a failure notification.
#
# notify-send is absent in the VM, so a recording stub stands in for the
# notification daemon. The stub proves the tray invoked it with the expected
# content; it does not claim the real desktop rendered a bubble.
set -euo pipefail
HARNESS="$(cd "$(dirname "$0")" && pwd)"
ROOT="/tmp/w037/work"
export XDG_RUNTIME_DIR=/run/user/1000
export LIBGL_ALWAYS_SOFTWARE=1
rm -rf "$ROOT"
mkdir -p "$ROOT/runtime" "$ROOT/bin"
chmod 700 "$ROOT/runtime"

cat >"$ROOT/bin/notify-send" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >>/tmp/w037/work/notify.log
EOF
chmod +x "$ROOT/bin/notify-send"

export WRONE_SOCKET="$ROOT/runtime/wrone/daemon.sock"
export HARNESS ROOT
mkdir -p "$(dirname "$WRONE_SOCKET")"
chmod 700 "$(dirname "$WRONE_SOCKET")"

python3 "$HARNESS/fake-tray-daemon.py" >"$ROOT/daemon.log" 2>&1 &
dpid=$!
for _ in $(seq 1 100); do [ -S "$WRONE_SOCKET" ] && break; sleep 0.1; done

dbus-run-session -- bash -c '
  set -u
  export XDG_RUNTIME_DIR=/run/user/1000
  PATH="$ROOT/bin:$PATH" RUST_LOG=debug /usr/bin/wrone-tray \
    --socket "$WRONE_SOCKET" --config /home/ubuntu/.config/wrone/config.toml \
    >"$ROOT/tray.log" 2>&1 &
  tpid=$!
  for _ in $(seq 1 100); do
    gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
      --method org.freedesktop.DBus.ListNames 2>/dev/null | grep -q StatusNotifierItem && break
    sleep 0.1
  done
  sleep 1
  timeout 20 python3 "$HARNESS/tray-actions.py" >"$ROOT/actions.log" 2>&1 || echo "actions rc=$?" >>"$ROOT/actions.log"
  kill $tpid 2>/dev/null || true
' 2>&1 | grep -v "xdg-desktop-portal-WARNING" || true

kill $dpid 2>/dev/null || true
wait 2>/dev/null || true

sed -i -r 's/\x1B\[[0-9;]*[mK]//g' "$ROOT/tray.log" 2>/dev/null || true

echo "== actions =="
cat "$ROOT/actions.log" 2>/dev/null || true
echo "== notifications =="
cat "$ROOT/notify.log" 2>/dev/null || true
echo "== tray log =="
grep -E "tray action|tray quit|registered" "$ROOT/tray.log" 2>/dev/null || cat "$ROOT/tray.log" 2>/dev/null || true
