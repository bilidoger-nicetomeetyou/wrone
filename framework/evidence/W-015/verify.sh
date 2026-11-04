#!/usr/bin/env bash
# W-015 acceptance gate: daemon wiring, lifecycle, real-engine E2E, signals.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN=stable
export CARGO_NET_OFFLINE=true
export RUST_LOG=info

BIN="$ROOT/target/debug/wrone"
WORK="${WRONE_E2E_DIR:-/tmp/opencode/w015-verify}"
export XDG_CONFIG_HOME="$WORK/cfg"
export XDG_DATA_HOME="$WORK/data"
export XDG_CACHE_HOME="$WORK/cache"
export XDG_RUNTIME_DIR="$WORK/run"
CFG="$XDG_CONFIG_HOME/wrone/config.toml"
SOCK="$XDG_RUNTIME_DIR/wrone/daemon.sock"
PIDFILE="$XDG_RUNTIME_DIR/wrone/daemon.pid"
DAEMON_PID=""
FAKE_CAPTURE="$ROOT/framework/evidence/W-015/fake_pw_record.py"

rm -rf "$WORK"
mkdir -p "$XDG_CONFIG_HOME/wrone" "$XDG_RUNTIME_DIR" "$XDG_CACHE_HOME"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

cleanup() {
  if [[ -n "$DAEMON_PID" ]] && kill -0 "$DAEMON_PID" 2>/dev/null; then
    kill -TERM "$DAEMON_PID" 2>/dev/null || true
    for _ in $(seq 1 50); do
      kill -0 "$DAEMON_PID" 2>/dev/null || break
      sleep 0.05
    done
    kill -KILL "$DAEMON_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

wait_socket() {
  local pid="$1"
  for _ in $(seq 1 600); do
    [[ -S "$SOCK" ]] && return 0
    kill -0 "$pid" 2>/dev/null || return 1
    sleep 0.1
  done
  return 1
}

wait_gone() {
  local pid="$1"
  for _ in $(seq 1 100); do
    kill -0 "$pid" 2>/dev/null || return 0
    sleep 0.05
  done
  return 1
}

assert_clean_runtime() {
  [[ ! -e "$SOCK" ]] || fail "socket still exists: $SOCK"
  [[ ! -e "$PIDFILE" ]] || fail "pid file still exists: $PIDFILE"
}

echo "== format and clippy =="
cargo fmt --all -- --check
cargo clippy -p wrone-core -p wrone-cli -p wrone-audio --all-targets --offline -- -D warnings

echo "== core lifecycle tests =="
cargo test -p wrone-core --offline
cargo test -p wrone-audio --offline
cargo test -p wrone-cli --offline

echo "== systemd unit =="
if command -v systemd-analyze >/dev/null 2>&1; then
  systemd-analyze --user verify packaging/wrone-daemon.service
else
  echo "NOT_RUN: systemd-analyze is unavailable"
fi

echo "== mock daemon: build =="
cargo build -p wrone-cli --offline

echo "== mock daemon: foreground lifecycle =="
"$BIN" daemon --foreground --mock --no-hotkeys >"$WORK/mock.log" 2>&1 &
DAEMON_PID=$!
wait_socket "$DAEMON_PID" || {
  tail -30 "$WORK/mock.log"
  fail "mock daemon did not bind $SOCK"
}
python3 framework/evidence/W-015/smoke_mock.py "$SOCK" --timeout 10
wait "$DAEMON_PID" || fail "mock daemon exited non-zero"
DAEMON_PID=""
assert_clean_runtime

echo "== mock daemon: background CLI + status + SIGTERM =="
"$BIN" daemon --mock --no-hotkeys >"$WORK/mock-bg.log" 2>&1
grep -q "daemon started in the background" "$WORK/mock-bg.log"
STATUS="$("$BIN" status)"
echo "$STATUS"
grep -q '^pid: ' <<<"$STATUS"
grep -q 'state: Idle' <<<"$STATUS"
[[ "$(stat -c '%a' "$XDG_RUNTIME_DIR/wrone")" == "700" ]] || fail "runtime dir is not 0700"
[[ "$(stat -c '%a' "$SOCK")" == "600" ]] || fail "socket is not 0600"
[[ "$(stat -c '%a' "$PIDFILE")" == "600" ]] || fail "pid file is not 0600"
BG_PID="$(cat "$PIDFILE")"
START=$(date +%s%N)
kill -TERM "$BG_PID"
wait_gone "$BG_PID" || fail "background daemon ignored SIGTERM"
ELAPSED_MS=$(( ($(date +%s%N) - START) / 1000000 ))
echo "sigterm_exit_ms=$ELAPSED_MS"
(( ELAPSED_MS < 2000 )) || fail "SIGTERM took ${ELAPSED_MS}ms (budget 2000ms)"
assert_clean_runtime

echo "== real engines: build =="
LIB_DIR="${SHERPA_ONNX_LIB_DIR:-$(ls -d "$HOME"/.local/lib/python3*/site-packages/sherpa_onnx/lib 2>/dev/null | tail -1 || true)}"
ASR_DIR="${WRONE_ASR_MODEL_DIR:-/home/user/AndroidStudioProjects/naoacrtoc/models/asr/streaming-zipformer-bilingual-zh-en-2023-02-20}"
FINAL_DIR="${WRONE_ASR_FINAL_DIR:-/home/user/AndroidStudioProjects/naoacrtoc/models/asr/sensevoice}"
TTS_DIR="${WRONE_TTS_MODEL_DIR:-/home/user/AndroidStudioProjects/naoacrtoc/models/tts/kokoro-multi-lang-v1_1}"
LLAMA_SERVER="${WRONE_LLAMA_SERVER:-/home/user/llama.cpp/App/llama-server}"
LLM_MODEL="${WRONE_LLM_MODEL:-/home/user/AndroidStudioProjects/naoacrtoc/models/llm/archive/gemma-4-E2B-it-Q4_0.gguf}"
WAV="${WRONE_E2E_WAV:-$ASR_DIR/test_wavs/0.wav}"

if [[ -z "$LIB_DIR" || ! -f "$LIB_DIR/libsherpa-onnx-c-api.so" ]]; then
  echo "NOT_RUN: sherpa-onnx native libraries not found"
elif [[ ! -d "$ASR_DIR" || ! -d "$FINAL_DIR" || ! -d "$TTS_DIR" ]]; then
  echo "NOT_RUN: real ASR/TTS models not imported"
elif [[ ! -x "$LLAMA_SERVER" || ! -f "$LLM_MODEL" || ! -f "$WAV" ]]; then
  echo "NOT_RUN: llama-server / LLM model / test WAV not found"
else
  export SHERPA_ONNX_LIB_DIR="$LIB_DIR"
  cargo build -p wrone-cli --features sherpa,llama --offline

  echo "== real engines: config =="
  sed -e "s|@CAPTURE@|$FAKE_CAPTURE|" \
      -e "s|@LLAMA_SERVER@|$LLAMA_SERVER|" \
      -e "s|@LLM_MODEL@|$LLM_MODEL|" \
      framework/evidence/W-015/config.real.toml.in >"$CFG"
  cat "$CFG"

  echo "== real engines: missing models fail before binding the socket =="
  MISSING_RUNTIME="$WORK/run-missing"
  mkdir -p "$MISSING_RUNTIME"
  set +e
  XDG_RUNTIME_DIR="$MISSING_RUNTIME" \
    WRONE_ASR_MODEL_DIR="$WORK/does-not-exist" \
    "$BIN" daemon --foreground --no-hotkeys --config "$CFG" >"$WORK/missing.log" 2>&1
  MISSING_CODE=$?
  set -e
  echo "missing_model_exit=$MISSING_CODE"
  cat "$WORK/missing.log"
  (( MISSING_CODE != 0 )) || fail "daemon started without ASR models"
  grep -qi "WRONE_ASR_MODEL_DIR\|model" "$WORK/missing.log" || fail "missing-model error is not explicit"
  [[ ! -S "$MISSING_RUNTIME/wrone/daemon.sock" ]] || fail "missing-model daemon bound a socket"

  echo "== real engines: start =="
  WRONE_ASR_MODEL_DIR="$ASR_DIR" \
  WRONE_ASR_FINAL_DIR="$FINAL_DIR" \
  WRONE_TTS_MODEL_DIR="$TTS_DIR" \
  WRONE_FAKE_WAV="$WAV" \
    "$BIN" daemon --foreground --no-hotkeys --config "$CFG" >"$WORK/real.log" 2>&1 &
  DAEMON_PID=$!
  REAL_START=$(date +%s%N)
  wait_socket "$DAEMON_PID" || {
    tail -40 "$WORK/real.log"
    fail "real daemon did not bind $SOCK"
  }
  echo "real_socket_ready_ms=$(( ($(date +%s%N) - REAL_START) / 1000000 ))"
  # tracing's ANSI colouring splits `pid=` from its value; strip it first.
  sed -E 's/\x1b\[[0-9;]*m//g' "$WORK/real.log" >"$WORK/real.plain.log"
  grep -q "llama-server ready" "$WORK/real.plain.log" || fail "llama-server did not become ready"
  LLAMA_PID="$(sed -n 's/.*llama-server ready.*pid=\([0-9][0-9]*\).*/\1/p' "$WORK/real.plain.log" | tail -1)"
  [[ -n "$LLAMA_PID" ]] || fail "cannot parse the llama-server pid from the log"
  echo "llama_server_pid=$LLAMA_PID"

  echo "== real engines: 10 s WAV -> streaming -> SenseVoice -> LLM -> FinalText =="
  python3 framework/evidence/W-015/smoke_mock.py "$SOCK" \
    --timeout 90 --hold 9.9 --expect 星期三 --keep-running \
    | tee "$WORK/real-smoke.log"
  grep -q 'used_llm=True' "$WORK/real-smoke.log" || fail "LLM stage did not run"
  grep -q "second-pass" "$WORK/real.plain.log" || echo "note: second-pass log line absent (final text still asserted)"
  if grep -qF '昨天是' "$WORK/real.plain.log"; then
    fail "daemon log leaked the transcript (F-03)"
  fi
  if pgrep -f "$FAKE_CAPTURE" >/dev/null 2>&1; then
    fail "pw-record stand-in survived StopDictation"
  fi

  echo "== real engines: SIGTERM / orphans / residual files =="
  START=$(date +%s%N)
  kill -TERM "$DAEMON_PID"
  wait_gone "$DAEMON_PID" || fail "real daemon ignored SIGTERM"
  ELAPSED_MS=$(( ($(date +%s%N) - START) / 1000000 ))
  echo "real_sigterm_exit_ms=$ELAPSED_MS"
  (( ELAPSED_MS < 2000 )) || fail "real SIGTERM took ${ELAPSED_MS}ms (budget 2000ms)"
  DAEMON_PID=""
  if kill -0 "$LLAMA_PID" 2>/dev/null; then
    fail "llama-server orphan $LLAMA_PID survived daemon shutdown"
  fi
  assert_clean_runtime
  # Refresh the colour-free copy so shutdown/warmup lines are included.
  sed -E 's/\x1b\[[0-9;]*m//g' "$WORK/real.log" >"$WORK/real.plain.log"
  grep -E "streaming ASR model loaded|second-pass ASR model loaded|llama-server ready|warmup finished|shutdown signal received|daemon stopped" \
    "$WORK/real.plain.log" | tail -10

  echo "== restart after real shutdown has no stale socket/pid =="
  "$BIN" daemon --foreground --mock --no-hotkeys >"$WORK/restart.log" 2>&1 &
  DAEMON_PID=$!
  wait_socket "$DAEMON_PID" || {
    tail -30 "$WORK/restart.log"
    fail "restart could not bind a fresh socket"
  }
  "$BIN" status | grep -q 'state: Idle'
  kill -TERM "$DAEMON_PID"
  wait_gone "$DAEMON_PID" || fail "restart daemon ignored SIGTERM"
  DAEMON_PID=""
  assert_clean_runtime
fi

echo "W-015 PASS"
