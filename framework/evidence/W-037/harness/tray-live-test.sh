#!/usr/bin/env bash
# W-037 end-to-end check against the real mock daemon (run in wrone-vm).
#
# 1. Tray "Read latest transcript" before any dictation -> ipc error and a
#    visible notify-send message.
# 2. Complete a mock dictation, then the same tray item -> daemon accepts and
#    speaks the committed transcript.
# 3. "Stop speaking" -> accepted, no failure notification.
set -euo pipefail
HARNESS="$(cd "$(dirname "$0")" && pwd)"
ROOT="/tmp/w037/live"
rm -rf "$ROOT"
mkdir -p "$ROOT/runtime" "$ROOT/bin"
chmod 700 "$ROOT/runtime"

cat >"$ROOT/bin/notify-send" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >>/tmp/w037/live/notify.log
EOF
chmod +x "$ROOT/bin/notify-send"

dbus-run-session -- bash -c '
  set -u
  export XDG_RUNTIME_DIR=/tmp/w037/live/runtime
  export WRONE_SOCKET="$XDG_RUNTIME_DIR/wrone/daemon.sock"
  export PATH="/tmp/w037/live/bin:$PATH"
  mkdir -p "$(dirname "$WRONE_SOCKET")"
  chmod 700 "$(dirname "$WRONE_SOCKET")"

  /usr/bin/wrone daemon --mock --foreground \
    --config /home/ubuntu/.config/wrone/config.toml >/tmp/w037/live/daemon.log 2>&1 &
  dpid=$!
  for _ in $(seq 1 100); do [ -S "$WRONE_SOCKET" ] && break; sleep 0.1; done

  RUST_LOG=wrone_ui=info /usr/bin/wrone-tray \
    --socket "$WRONE_SOCKET" --config /home/ubuntu/.config/wrone/config.toml \
    >/tmp/w037/live/tray.log 2>&1 &
  tpid=$!
  for _ in $(seq 1 100); do
    gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
      --method org.freedesktop.DBus.ListNames 2>/dev/null | grep -q StatusNotifierItem && break
    sleep 0.1
  done
  sleep 1

  echo "== before transcript =="
  timeout 20 python3 /tmp/w037/harness/tray-actions.py 1 >/tmp/w037/live/pre.log 2>&1 || true
  cat /tmp/w037/live/pre.log
  echo "notify_before=$(cat /tmp/w037/live/notify.log 2>/dev/null | wc -l)"

  echo "== mock dictation =="
  python3 /tmp/w037/harness/wrone_ipc.py start --socket "$WRONE_SOCKET" >/tmp/w037/live/start.log 2>&1
  sleep 0.5
  python3 /tmp/w037/harness/wrone_ipc.py stop --socket "$WRONE_SOCKET" --wait-final >/tmp/w037/live/stop.log 2>&1
  grep -E "response|final_text" /tmp/w037/live/stop.log || true

  echo "== after transcript =="
  timeout 30 python3 /tmp/w037/harness/tray-actions.py 1 2 4 >/tmp/w037/live/post.log 2>&1 || true
  cat /tmp/w037/live/post.log
  echo "notify_after=$(cat /tmp/w037/live/notify.log 2>/dev/null | wc -l)"

  kill $tpid $dpid 2>/dev/null || true
  wait 2>/dev/null || true
' 2>&1 | grep -v "xdg-desktop-portal-WARNING" || true

sed -i -r 's/\x1B\[[0-9;]*[mK]//g' "$ROOT/tray.log" 2>/dev/null || true

echo "== notifications =="
cat "$ROOT/notify.log" 2>/dev/null || true
echo "== tray log =="
grep -E "tray action|tray quit" "$ROOT/tray.log" 2>/dev/null || true
echo "== daemon log tail =="
grep -E "speak|speaking|idle|error" "$ROOT/daemon.log" 2>/dev/null | tail -8 || true
