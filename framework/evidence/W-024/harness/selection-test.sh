#!/usr/bin/env bash
set -euo pipefail
rm -rf /tmp/w024/selection
mkdir -p /tmp/w024/selection/runtime
chmod 700 /tmp/w024/selection/runtime
export XDG_RUNTIME_DIR=/tmp/w024/selection/runtime
export WRONE_SOCKET=/tmp/w024/selection/runtime/wrone/daemon.sock

dbus-run-session -- bash -c '
  set -u
  /usr/bin/wrone daemon --mock --foreground --config /tmp/w024/a11y/config.toml >/tmp/w024/selection/daemon.log 2>&1 &
  dpid=$!
  for i in $(seq 1 100); do [ -S "$WRONE_SOCKET" ] && break; sleep 0.2; done
  timeout 20 python3 /tmp/w024-selection-ipc.py >/tmp/w024/selection/client.log 2>&1 || echo "client rc=$?" >>/tmp/w024/selection/client.log
  kill -9 $dpid 2>/dev/null || true
'
cat /tmp/w024/selection/client.log
echo "== daemon =="
cat /tmp/w024/selection/daemon.log
