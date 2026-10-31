#!/usr/bin/env bash
# W-002: IPC daemon, private socket permissions, graceful shutdown.
set -euo pipefail

export RUSTUP_TOOLCHAIN=stable
export CARGO_NET_OFFLINE=true

echo "== unit + integration tests =="
cargo test -p wrone-core -p wrone-cli

echo "== build cli =="
cargo build -p wrone-cli

RUNTIME="$(mktemp -d)"
DAEMON_LOG="$RUNTIME/daemon.log"
XDG_RUNTIME_DIR="$RUNTIME" ./target/debug/wrone daemon --no-hotkeys >"$DAEMON_LOG" 2>&1 &
PID=$!
cleanup() {
  kill "$PID" 2>/dev/null || true
  wait "$PID" 2>/dev/null || true
  rm -rf "$RUNTIME"
}
trap cleanup EXIT

SOCKET="$RUNTIME/wrone/daemon.sock"
for _ in $(seq 1 100); do
  [[ -S "$SOCKET" ]] && break
  sleep 0.05
done
[[ -S "$SOCKET" ]] || { echo "socket was not created"; cat "$DAEMON_LOG"; exit 1; }

echo "== status round trip =="
XDG_RUNTIME_DIR="$RUNTIME" ./target/debug/wrone status

echo "== permissions =="
DIR_MODE="$(stat -c '%a' "$RUNTIME/wrone")"
SOCKET_MODE="$(stat -c '%a' "$SOCKET")"
printf 'runtime dir: %s (expect 700)\nsocket:      %s (expect 600)\n' "$DIR_MODE" "$SOCKET_MODE"
[[ "$DIR_MODE" == "700" ]]
[[ "$SOCKET_MODE" == "600" ]]

echo "== graceful shutdown removes socket =="
python3 - "$SOCKET" <<'PY'
import json
import socket
import sys
import uuid

path = sys.argv[1]
client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
client.connect(path)
request = {
    "version": 1,
    "packet": {
        "kind": "request",
        "id": str(uuid.uuid4()),
        "request": {"type": "shutdown"},
    },
}
client.sendall((json.dumps(request) + "\n").encode())
reply = b""
while not reply.endswith(b"\n"):
    chunk = client.recv(4096)
    if not chunk:
        break
    reply += chunk
text = reply.decode().strip()
print(text)
assert '"type":"ok"' in text or '"type": "ok"' in text, text
PY

for _ in $(seq 1 100); do
  [[ ! -e "$SOCKET" ]] && break
  sleep 0.05
done
[[ ! -e "$SOCKET" ]] || { echo "socket still exists after shutdown"; exit 1; }
wait "$PID"
echo "daemon exited and removed its socket"

echo "== daemon log =="
cat "$DAEMON_LOG"
