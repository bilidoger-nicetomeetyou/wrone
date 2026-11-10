#!/usr/bin/env bash
set -euo pipefail
rm -rf /tmp/w024/states
mkdir -p /tmp/w024/states
chmod 700 /tmp/w024/states
export WRONE_SOCKET=/tmp/w024/states/daemon.sock

dbus-run-session -- bash -c '
  set -u
  python3 /tmp/w024-fake-daemon.py >/tmp/w024/states/fake-daemon.log 2>&1 &
  fpid=$!
  for i in $(seq 1 50); do [ -S "$WRONE_SOCKET" ] && break; sleep 0.1; done
  /usr/bin/wrone-tray --socket "$WRONE_SOCKET" --config /tmp/w024/a11y/config.toml >/tmp/w024/states/tray.log 2>&1 &
  tpid=$!
  sleep 1
  timeout 20 python3 /tmp/w024-tray-states.py >/tmp/w024/states/states.log 2>&1 || echo "states rc=$?" >>/tmp/w024/states/states.log
  kill -9 $tpid $fpid 2>/dev/null || true
'
echo "== states =="
cat /tmp/w024/states/states.log
echo "== tray log =="
cat /tmp/w024/states/tray.log
echo "== fake daemon log =="
cat /tmp/w024/states/fake-daemon.log
