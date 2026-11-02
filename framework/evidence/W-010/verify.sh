#!/usr/bin/env bash
# W-010 acceptance gate: llama-server lifecycle, loopback binding, health, reaping.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN=stable

echo "== default build (no llama feature) =="
cargo test -p wrone-llm --offline
cargo clippy -p wrone-llm --all-targets --offline -- -D warnings

echo "== llama feature: fake server lifecycle =="
cargo test -p wrone-llm --features llama --offline
cargo clippy -p wrone-llm --all-targets --features llama --offline -- -D warnings

BINARY="${WRONE_LLAMA_BINARY:-/home/user/llama.cpp/App/llama-server}"
MODEL="${WRONE_LLM_TEST_MODEL:-/home/user/AndroidStudioProjects/naoacrtoc/models/llm/archive/Qwen3-0.6B-Q4_K_M.gguf}"

if [[ ! -x "$BINARY" ]]; then
  echo "NOT_RUN: llama-server binary missing ($BINARY)"
  echo "W-010 PASS (fake-server assertions only)"
  exit 0
fi
if [[ ! -f "$MODEL" ]]; then
  echo "NOT_RUN: GGUF model missing ($MODEL)"
  echo "W-010 PASS (fake-server assertions only)"
  exit 0
fi

echo "== real llama-server: PID, random port, health, shutdown =="
cargo build -q -p wrone-cli --features llama --offline
OUT="$(mktemp /tmp/opencode/wrone-w010.XXXXXX.log)"
trap 'rm -f "$OUT"' EXIT

./target/debug/wrone llama-smoke \
  --binary "$BINARY" \
  --model "$MODEL" \
  --seconds 3 >"$OUT" 2>&1 &
CLI_PID=$!

PORT=""
for _ in $(seq 1 60); do
  PORT="$(grep -oE '^port: +[0-9]+' "$OUT" 2>/dev/null | grep -oE '[0-9]+' || true)"
  [[ -n "$PORT" ]] && break
  sleep 0.25
done
if [[ -z "$PORT" ]]; then
  echo "FAIL: llama-smoke did not report a port" >&2
  cat "$OUT" >&2
  kill "$CLI_PID" 2>/dev/null || true
  exit 1
fi

echo "port under test: $PORT"
LISTEN="$(ss -ltnH "sport = :$PORT" || true)"
echo "$LISTEN"
grep -q "127.0.0.1:$PORT" <<<"$LISTEN"
if grep -qE "0\.0\.0\.0:$PORT|\[::\]:$PORT" <<<"$LISTEN"; then
  echo "FAIL: llama-server is not loopback-only (F-07)" >&2
  exit 1
fi

echo "health JSON:"
curl -sS "http://127.0.0.1:$PORT/health"
echo

wait "$CLI_PID"
cat "$OUT"

grep -q "^health:     Ready" "$OUT"
grep -q "^api_key_len: 32" "$OUT"
grep -q "^shutdown:   pid .* reaped" "$OUT"
# The API key must never be printed (F-07).
if grep -Eq '\b[0-9a-f]{32}\b' "$OUT"; then
  echo "FAIL: output looks like it contains the API key" >&2
  exit 1
fi

PID="$(grep -oE '^pid: +[0-9]+' "$OUT" | grep -oE '[0-9]+')"
if [[ -e "/proc/$PID" ]]; then
  echo "FAIL: llama-server child $PID survived shutdown" >&2
  exit 1
fi

echo "W-010 PASS"
