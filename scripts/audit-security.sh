#!/usr/bin/env bash
# W-020 隐私与安全审计：静态扫描 + 运行时权限 + 脱敏日志。
#
# 用法：
#   bash scripts/audit-security.sh
#   WRONE_AUDIT_OUT=/path/to/dir bash scripts/audit-security.sh
#
# 脚本只检查本机可验证的事实；未执行的检查明确输出 NOT_RUN，绝不记为 PASS。
set -uo pipefail
umask 077

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
export CARGO_TERM_COLOR=never

OUT="${WRONE_AUDIT_OUT:-$ROOT/framework/evidence/W-020/audit-latest}"
if [[ -z "$OUT" || "$OUT" == "/" ]]; then
  echo "refusing unsafe WRONE_AUDIT_OUT: '$OUT'" >&2
  exit 2
fi
rm -rf "$OUT"
mkdir -p "$OUT"

DPID=""
RUNTIME_ROOT=""
cleanup() {
  if [[ -n "$DPID" ]] && kill -0 "$DPID" 2>/dev/null; then
    kill "$DPID" 2>/dev/null || true
    for _ in $(seq 1 50); do
      kill -0 "$DPID" 2>/dev/null || break
      sleep 0.1
    done
    kill -9 "$DPID" 2>/dev/null || true
    wait "$DPID" 2>/dev/null || true
  fi
  if [[ -n "$RUNTIME_ROOT" && -d "$RUNTIME_ROOT" ]]; then
    rm -rf "$RUNTIME_ROOT"
  fi
}
trap cleanup EXIT

PASS=0
FAIL=0
NOT_RUN=0

say() { printf '%s\n' "$*"; }
ok() { PASS=$((PASS + 1)); printf 'PASS    %s\n' "$*"; }
bad() { FAIL=$((FAIL + 1)); printf 'FAIL    %s\n' "$*"; }
skip() { NOT_RUN=$((NOT_RUN + 1)); printf 'NOT_RUN %s\n' "$*"; }

section() {
  printf '\n-- %s --\n' "$1"
}

section "environment"
say "root: $ROOT"
say "date: $(date -Is)"
say "out:  $OUT"
say "toolchain: $RUSTUP_TOOLCHAIN"
say "cargo offline: $CARGO_NET_OFFLINE"

# ---------------------------------------------------------------------------
# 1. Static scan: production Rust only.
#
# Test modules are excluded: they intentionally create `#!/bin/sh` fixtures and
# feed non-loopback URLs to validators. Rustfmt puts `#[cfg(test)]` at the top
# of the test module, so truncating at that marker is exact for this tree.
# ---------------------------------------------------------------------------
section "static scan (production Rust)"
if python3 - <<'PY' | tee "$OUT/static-scan.txt"
import re
import sys
from pathlib import Path

patterns = {
    "shell_exec": re.compile(
        r'Command::new\s*\(\s*"(?:[^"]*/)?(?:sh|bash)"\s*\)'
        r'|(?<![\w])(?:sh|bash)\s+-c(?![\w])'
    ),
    "bind_any": re.compile(r"0\.0\.0\.0"),
    "cloud_endpoint": re.compile(
        r"api\.openai\.com|googleapis\.com|api\.anthropic\.com"
        r"|openai\.azure\.com|amazonaws\.com|huggingface\.co|api\.cohere\.ai"
    ),
}
url_re = re.compile(r"https?://([^/\"'`\s]+)")

files = sorted(Path("crates").glob("*/src/**/*.rs"))
files = [path for path in files if path.is_file()]
violations = []
scanned = 0

for path in files:
    text = path.read_text(encoding="utf-8", errors="replace")
    production = []
    for number, line in enumerate(text.splitlines(), 1):
        if "#[cfg(test)]" in line:
            break
        production.append((number, line))
    scanned += 1
    for number, line in production:
        for name, pattern in patterns.items():
            if pattern.search(line):
                violations.append((name, str(path), number, line.strip()))
        for match in url_re.finditer(line):
            host = match.group(1).lower()
            if host.startswith("127.") or host in {"localhost", "[::1]", "::1"}:
                continue
            violations.append(("non_loopback_url", str(path), number, line.strip()))

print(f"scanned_files={scanned}")
for name, path, number, line in violations:
    print(f"VIOLATION {name} {path}:{number}: {line}")
print(f"violations={len(violations)}")
sys.exit(1 if violations else 0)
PY
then
  ok "no shell execution, wildcard bind, cloud endpoint or non-loopback URL in production Rust"
else
  bad "static scan found production violations (see $OUT/static-scan.txt)"
fi

section "network client scope"
if grep -RIn "reqwest" crates/*/src --include='*.rs' \
  | grep -v '^crates/wrone-llm/' >"$OUT/network-clients.txt"; then
  bad "reqwest is used outside wrone-llm"
  cat "$OUT/network-clients.txt"
else
  printf 'reqwest references only in crates/wrone-llm/src\n' >"$OUT/network-clients.txt"
  ok "only wrone-llm owns an HTTP client (loopback rewrite sidecar)"
fi

section "model assets"
TRACKED_MODELS="$(git ls-files -- '*.onnx' '*.gguf' '*.safetensors' '*.pt' '*.bin' 2>/dev/null)"
printf '%s\n' "$TRACKED_MODELS" >"$OUT/tracked-models.txt"
if [[ -z "$TRACKED_MODELS" ]]; then
  ok "no model artifacts tracked by git (F-05)"
else
  bad "model artifacts are tracked by git (F-05)"
  printf '%s\n' "$TRACKED_MODELS"
fi

# ---------------------------------------------------------------------------
# 2. Unit tests for the security contracts.
# ---------------------------------------------------------------------------
section "security tests"
TEST_LOG="$OUT/security-tests.log"
if cargo test -p wrone-foundation -p wrone-core -p wrone-tts security \
  -- --nocapture >"$TEST_LOG" 2>&1 \
  && cargo test -p wrone-llm --features llama security \
    -- --nocapture >>"$TEST_LOG" 2>&1; then
  cat "$TEST_LOG"
  SECURITY_OK=0
  for name in \
    security_rejects_non_loopback_llama_server \
    security_rejects_non_loopback_host \
    security_rejects_non_loopback_urls \
    security_socket_permissions_are_private \
    security_log_redaction_does_not_leak_content \
    security_cache_files_are_private \
    security_debug_output_redacts_the_api_key \
    security_failure_diagnostics_are_redacted; do
    if grep -Fq "$name ... ok" "$TEST_LOG"; then
      SECURITY_OK=$((SECURITY_OK + 1))
    else
      bad "missing passed test: $name"
    fi
  done
  if [[ "$SECURITY_OK" -ge 8 ]]; then
    ok "security tests passed ($SECURITY_OK/8 named assertions)"
  fi
else
  cat "$TEST_LOG"
  bad "security test command failed"
fi

section "LLM output validation and fallback"
VALIDATE_LOG="$OUT/llm-validation-tests.log"
: >"$VALIDATE_LOG"
if cargo test -p wrone-llm --features llama validate \
  -- --nocapture >>"$VALIDATE_LOG" 2>&1 \
  && grep -Eq 'test result: ok\. [1-9][0-9]* passed' "$VALIDATE_LOG"; then
  cat "$VALIDATE_LOG"
  ok "sanitize_output validator tests passed"
else
  cat "$VALIDATE_LOG"
  bad "sanitize_output validator tests failed or selected nothing"
fi
FALLBACK_LOG="$OUT/llm-fallback-tests.log"
if cargo test -p wrone-llm --features llama rejected_output_falls_back_to_raw_text \
  -- --nocapture >"$FALLBACK_LOG" 2>&1; then
  cat "$FALLBACK_LOG"
  if grep -Fq "rejected_output_falls_back_to_raw_text ... ok" "$FALLBACK_LOG"; then
    ok "rejected LLM output falls back to the raw transcript"
  else
    bad "fallback test did not run"
  fi
else
  cat "$FALLBACK_LOG"
  bad "fallback test failed"
fi

# ---------------------------------------------------------------------------
# 3. Runtime audit in an isolated XDG tree.
# ---------------------------------------------------------------------------
section "runtime setup"
if cargo build -p wrone-cli --quiet >"$OUT/build.log" 2>&1; then
  ok "workspace CLI builds for the runtime audit"
else
  cat "$OUT/build.log"
  bad "cannot build the CLI"
fi

BIN="$ROOT/target/debug/wrone"
if [[ ! -x "$BIN" ]]; then
  skip "runtime checks (binary missing at $BIN)"
else
  # Unix socket paths are limited to SUN_LEN (108 bytes on Linux). The
  # evidence directory path is too long, so runtime state lives in a short
  # private temp tree and only the logs remain in the evidence directory.
  mkdir -p /tmp/opencode
  if ! RUNTIME_ROOT="$(mktemp -d /tmp/opencode/wrone-audit-XXXXXX)"; then
    bad "cannot create an isolated runtime directory"
    exit 1
  fi
  RUNTIME="$RUNTIME_ROOT"
  mkdir -p "$RUNTIME/home" "$RUNTIME/run" "$RUNTIME/config" "$RUNTIME/data" "$RUNTIME/cache"
  chmod 700 "$RUNTIME" "$RUNTIME/home" "$RUNTIME/run" "$RUNTIME/config" "$RUNTIME/data" "$RUNTIME/cache"
  say "isolated runtime: $RUNTIME"

  ENV=(env
    "HOME=$RUNTIME/home"
    "XDG_RUNTIME_DIR=$RUNTIME/run"
    "XDG_CONFIG_HOME=$RUNTIME/config"
    "XDG_DATA_HOME=$RUNTIME/data"
    "XDG_CACHE_HOME=$RUNTIME/cache"
    "PATH=$PATH")

  AUDIT_KEY="wrone-audit-key-9f3c2b7e-do-not-log"
  CONFIG_PATH="$("${ENV[@]}" "$BIN" config-path 2>"$OUT/config-path.err")"
  say "config path: $CONFIG_PATH"

  section "secret redaction"
  if "${ENV[@]}" "$BIN" config set llm.api_key "$AUDIT_KEY" >"$OUT/config-set.log" 2>&1; then
    REDACTED="$("${ENV[@]}" "$BIN" config get llm.api_key 2>&1)"
    say "config get llm.api_key -> $REDACTED"
    if [[ "$REDACTED" == "<redacted>" ]]; then
      ok "config get redacts llm.api_key"
    else
      bad "config get did not redact llm.api_key"
    fi
    LIST_OUT="$("${ENV[@]}" "$BIN" config list 2>&1)"
    if printf '%s\n' "$LIST_OUT" | grep -Fq "$AUDIT_KEY"; then
      bad "config list leaked llm.api_key"
    else
      ok "config list does not contain the key"
    fi
    if [[ -f "$CONFIG_PATH" ]]; then
      CONFIG_MODE="$(stat -c '%a' "$CONFIG_PATH")"
      say "config file mode: $CONFIG_MODE"
      if [[ "$CONFIG_MODE" == "600" ]]; then
        ok "config file is 0600"
      else
        bad "config file mode is $CONFIG_MODE (expected 600)"
      fi
    else
      bad "config file was not created at $CONFIG_PATH"
    fi
  else
    cat "$OUT/config-set.log"
    bad "cannot write the audit config"
  fi

  section "daemon socket permissions"
  DAEMON_LOG="$OUT/daemon.log"
  DAEMON_ENV=("${ENV[@]}" "WRONE_LOG=debug")
  "${DAEMON_ENV[@]}" "$BIN" daemon --mock --no-hotkeys --foreground \
    >"$DAEMON_LOG" 2>&1 &
  DPID=$!

  SOCKET="$RUNTIME/run/wrone/daemon.sock"
  for _ in $(seq 1 100); do
    [[ -S "$SOCKET" ]] && break
    if ! kill -0 "$DPID" 2>/dev/null; then
      break
    fi
    sleep 0.1
  done

  if [[ -S "$SOCKET" ]]; then
    RUNTIME_DIR="$(dirname "$SOCKET")"
    RUNTIME_MODE="$(stat -c '%a' "$RUNTIME_DIR")"
    SOCKET_MODE="$(stat -c '%a' "$SOCKET")"
    PID_MODE="$(stat -c '%a' "$RUNTIME_DIR/daemon.pid" 2>/dev/null || echo missing)"
    say "runtime dir: $RUNTIME_DIR mode=$RUNTIME_MODE"
    say "socket:      $SOCKET mode=$SOCKET_MODE"
    say "pid file:    mode=$PID_MODE"
    if [[ "$RUNTIME_MODE" == "700" ]]; then
      ok "runtime directory is 0700"
    else
      bad "runtime directory mode is $RUNTIME_MODE (expected 700)"
    fi
    if [[ "$SOCKET_MODE" == "600" ]]; then
      ok "IPC socket is 0600"
    else
      bad "IPC socket mode is $SOCKET_MODE (expected 600)"
    fi
    if [[ "$PID_MODE" == "600" ]]; then
      ok "pid file is 0600"
    else
      bad "pid file mode is $PID_MODE (expected 600)"
    fi

    section "dictation log redaction"
    if python3 - "$SOCKET" >"$OUT/ipc-client.log" 2>&1 <<'PY'
import json
import socket
import sys
import time
import uuid

socket_path = sys.argv[1]
stream = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
stream.settimeout(10)
stream.connect(socket_path)
buffer = b""


def send(request):
    request_id = str(uuid.uuid4())
    envelope = {
        "version": 1,
        "packet": {"kind": "request", "id": request_id, "request": request},
    }
    stream.sendall((json.dumps(envelope) + "\n").encode())
    return request_id


def read_envelope():
    global buffer
    while b"\n" not in buffer:
        chunk = stream.recv(65536)
        if not chunk:
            raise RuntimeError("daemon closed the socket")
        buffer += chunk
    line, _, buffer = buffer.partition(b"\n")
    return json.loads(line)


def note_event(event):
    kind = event.get("type", "unknown")
    if kind == "final_text":
        print(f"event final_text used_llm={event.get('used_llm')}")
    else:
        print(f"event {kind}")


def wait_response(request_id):
    while True:
        packet = read_envelope()["packet"]
        if packet["kind"] == "event":
            note_event(packet["event"])
            continue
        if packet["kind"] == "response" and packet["id"] == request_id:
            response = packet["response"]
            if response["type"] == "error":
                raise RuntimeError(f"request failed: {response.get('code')}")
            return


def wait_final(deadline):
    while time.monotonic() < deadline:
        packet = read_envelope()["packet"]
        if packet["kind"] == "event":
            note_event(packet["event"])
            if packet["event"].get("type") == "final_text":
                return
    raise TimeoutError("no final_text event")


wait_response(send({"type": "hello", "client": "w020-audit"}))
wait_response(send({"type": "start_dictation", "mode": "toggle"}))
time.sleep(0.3)
wait_response(send({"type": "stop_dictation"}))
wait_final(time.monotonic() + 10)
wait_response(send({"type": "shutdown"}))
stream.close()
PY
    then
      cat "$OUT/ipc-client.log"
      ok "mock dictation reached final_text over the IPC socket"
    else
      cat "$OUT/ipc-client.log"
      bad "mock dictation failed over the IPC socket"
    fi

    if grep -Fq "DEBUG" "$DAEMON_LOG" && grep -Fq "daemon starting" "$DAEMON_LOG"; then
      ok "WRONE_LOG=debug enabled debug output (daemon starting)"
    else
      bad "debug logging was not enabled"
    fi

    SECRETS=(
      "你好世界"
      "你好，世界。"
      "你好"
      "$AUDIT_KEY"
    )
    LABELS=(
      "streaming mock transcript"
      "rewritten mock transcript"
      "partial mock transcript"
      "audit API key"
    )
    for index in "${!SECRETS[@]}"; do
      if grep -Fq -- "${SECRETS[$index]}" "$DAEMON_LOG"; then
        bad "daemon log contains the ${LABELS[$index]}"
      else
        ok "daemon log does not contain the ${LABELS[$index]}"
      fi
    done

    # Shut the daemon down and reap it before the script exits.
    if kill -0 "$DPID" 2>/dev/null; then
      for _ in $(seq 1 50); do
        kill -0 "$DPID" 2>/dev/null || break
        sleep 0.1
      done
    fi
    if kill -0 "$DPID" 2>/dev/null; then
      bad "daemon did not exit after Shutdown"
      kill "$DPID" 2>/dev/null || true
    else
      ok "daemon shut down cleanly"
    fi
    wait "$DPID" 2>/dev/null || true
  else
    tail -n 40 "$DAEMON_LOG" 2>/dev/null || true
    bad "daemon socket was not created at $SOCKET"
  fi
fi

section "summary"
printf 'PASS=%d FAIL=%d NOT_RUN=%d\n' "$PASS" "$FAIL" "$NOT_RUN"
printf 'artifacts: %s\n' "$OUT"
[[ "$FAIL" -eq 0 ]] || exit 1
exit 0
