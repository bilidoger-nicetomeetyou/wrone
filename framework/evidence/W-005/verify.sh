#!/usr/bin/env bash
# W-005 acceptance gate: real IBus private bus + fake daemon signal chain.
#
# The fake daemon replaces the real daemon so the gate is deterministic and
# never records audio. It emits PartialText/FinalText and the gate asserts the
# engine mirrors them as UpdatePreeditText/CommitText/HidePreeditText signals.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

ADDR="${IBUS_ADDRESS:-$(grep -h '^IBUS_ADDRESS=' "$HOME"/.config/ibus/bus/* 2>/dev/null | tail -1 | cut -d= -f2- || true)}"
if [[ -z "$ADDR" ]]; then
  echo "NOT_RUN: no IBus private bus address; start ibus-daemon first"
  exit 0
fi
export IBUS_ADDRESS="$ADDR"

echo "IBUS_ADDRESS=$ADDR"

echo "== unit tests and lints =="
RUSTUP_TOOLCHAIN=stable cargo test -p wrone-ime --offline
RUSTUP_TOOLCHAIN=stable cargo clippy -p wrone-ime --all-targets --offline -- -D warnings

if timeout 3 gdbus call --address "$ADDR" --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
  --method org.freedesktop.DBus.GetNameOwner org.freedesktop.IBus.wrone >/dev/null 2>&1; then
  echo "FAIL: org.freedesktop.IBus.wrone is already owned; stop the installed engine first" >&2
  exit 1
fi

BIN="$ROOT/target/debug/wrone-ibus"
RUSTUP_TOOLCHAIN=stable cargo build -p wrone-ime --bin wrone-ibus --offline

TMP="$(mktemp -d /tmp/opencode/wrone-w005.XXXXXX)"
ENGINE_PID=""
MONITOR_PID=""
cleanup() {
  [[ -n "$MONITOR_PID" ]] && kill "$MONITOR_PID" 2>/dev/null || true
  [[ -n "$ENGINE_PID" ]] && kill "$ENGINE_PID" 2>/dev/null || true
  rm -rf "$TMP"
}
trap cleanup EXIT

echo "== export engine objects on the real IBus private bus =="
WRONE_NO_NOTIFY=1 "$BIN" --no-ipc >"$TMP/engine-noipc.log" 2>&1 &
ENGINE_PID=$!
sleep 0.8
gdbus introspect --address "$ADDR" --dest org.freedesktop.IBus.wrone \
  --object-path /org/freedesktop/IBus/Engine/wrone >"$TMP/introspect.txt" 2>&1
grep -q "interface org.freedesktop.IBus.Engine" "$TMP/introspect.txt"
for method in ProcessKeyEvent FocusIn FocusOut Reset Enable Disable SetSurroundingText; do
  grep -q "$method" "$TMP/introspect.txt" || {
    echo "missing engine method: $method" >&2
    exit 1
  }
done
factory_path="$(gdbus call --address "$ADDR" --dest org.freedesktop.IBus.wrone \
  --object-path /org/freedesktop/IBus/Factory \
  --method org.freedesktop.IBus.Factory.CreateEngine wrone)"
[[ "$factory_path" == *"/org/freedesktop/IBus/Engine/wrone"* ]]
key_true="$(gdbus call --address "$ADDR" --dest org.freedesktop.IBus.wrone \
  --object-path /org/freedesktop/IBus/Engine/wrone \
  --method org.freedesktop.IBus.Engine.ProcessKeyEvent 32 65 12)"
[[ "$key_true" == "(true,)" ]]
key_false="$(gdbus call --address "$ADDR" --dest org.freedesktop.IBus.wrone \
  --object-path /org/freedesktop/IBus/Engine/wrone \
  --method org.freedesktop.IBus.Engine.ProcessKeyEvent 32 65 0)"
[[ "$key_false" == "(false,)" ]]
kill "$ENGINE_PID" 2>/dev/null || true
wait "$ENGINE_PID" 2>/dev/null || true
ENGINE_PID=""
echo "introspect + CreateEngine + ProcessKeyEvent: PASS"

echo "== daemon events become preedit/commit signals =="
SOCK="$TMP/daemon.sock"
python3 - "$SOCK" "$TMP/fake-daemon.log" <<'PY' &
import json, os, socket, sys, time
path, log_path = sys.argv[1], sys.argv[2]
try:
    os.unlink(path)
except FileNotFoundError:
    pass
log = open(log_path, "w", buffering=1)
def send(conn, packet):
    line = json.dumps({"version": 1, "packet": packet}, ensure_ascii=False) + "\n"
    conn.sendall(line.encode())
    log.write("SENT " + line)
def event(conn, name, payload):
    send(conn, {"kind": "event", "event": {"type": name, **payload}})
server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
server.bind(path)
server.listen(1)
log.write(f"listening on {path}\n")
conn, _ = server.accept()
log.write("client connected\n")
buffer = b""
while True:
    chunk = conn.recv(4096)
    if not chunk:
        break
    buffer += chunk
    while b"\n" in buffer:
        line, buffer = buffer.split(b"\n", 1)
        if not line.strip():
            continue
        request = json.loads(line)["packet"]
        log.write("RECV " + line.decode() + "\n")
        if request["kind"] != "request":
            continue
        rid = request["id"]
        kind = request["request"]["type"]
        response = {"type": "ok"}
        if kind == "hello":
            response = {"type": "hello", "server": "fake-wrone", "protocol_version": 1}
        elif kind == "get_state":
            response = {"type": "state", "state": "idle", "playback": "idle"}
        send(conn, {"kind": "response", "id": rid, "response": response})
        if kind == "start_dictation":
            time.sleep(0.2)
            event(conn, "state_changed", {"state": "listening"})
            event(conn, "partial_text", {"text": "你好"})
            time.sleep(0.3)
            event(conn, "state_changed", {"state": "finalizing"})
            event(conn, "state_changed", {"state": "committing"})
            event(conn, "final_text", {"text": "你好，世界。", "used_llm": True})
            event(conn, "state_changed", {"state": "idle"})
            log.write("sequence complete\n")
            conn.close()
            server.close()
            sys.exit(0)
PY
FAKE_PID=$!
sleep 0.3
WRONE_NO_NOTIFY=1 "$BIN" --socket "$SOCK" >"$TMP/engine.log" 2>&1 &
ENGINE_PID=$!
sleep 0.8
gdbus monitor --address "$ADDR" --dest org.freedesktop.IBus.wrone >"$TMP/monitor.log" 2>&1 &
MONITOR_PID=$!
sleep 0.3
gdbus call --address "$ADDR" --dest org.freedesktop.IBus.wrone \
  --object-path /org/freedesktop/IBus/Engine/wrone \
  --method org.freedesktop.IBus.Engine.ProcessKeyEvent 32 65 12 >/dev/null
sleep 1.5
kill "$MONITOR_PID" 2>/dev/null || true
wait "$MONITOR_PID" 2>/dev/null || true
MONITOR_PID=""
wait "$FAKE_PID" 2>/dev/null || true
grep -q '"type":"start_dictation"' "$TMP/fake-daemon.log"
# IBus signals carry a variant holding a serialized IBusText object. Asserting
# the bare string here is what let the 0.2.0 wire-format bug through: gdbus
# monitor flattens the variant, so the old output looked correct while
# ibus-daemon rejected every signal.
grep -Fq "UpdatePreeditText (<<('IBusText', @a{sv} {}, '你好', <('IBusAttrList', @a{sv} {}, @av [])>)>>, uint32 2, true, uint32 0)" "$TMP/monitor.log"
grep -Fq "CommitText (<<('IBusText', @a{sv} {}, '你好，世界。', <('IBusAttrList', @a{sv} {}, @av [])>)>>,)" "$TMP/monitor.log"
grep -Fq "HidePreeditText ()" "$TMP/monitor.log"
cat "$TMP/monitor.log"

echo "W-005 PASS"
