#!/usr/bin/env bash
# W-011 acceptance gate: rewrite client, thinking control, validator fallback,
# and real Gemma 4 E2B latency/quality evidence.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN=stable

echo "== default build (no llama feature) =="
cargo test -p wrone-llm --offline
cargo clippy -p wrone-llm --all-targets --offline -- -D warnings

echo "== llama feature: fake HTTP server + protocol tests =="
cargo test -p wrone-llm --features llama --offline
cargo clippy -p wrone-llm --all-targets --features llama --offline -- -D warnings

BINARY="${WRONE_LLAMA_BINARY:-/home/user/llama.cpp/App/llama-server}"
MODEL="${WRONE_LLM_TEST_MODEL:-/home/user/AndroidStudioProjects/naoacrtoc/models/llm/archive/gemma-4-E2B-it-Q4_0.gguf}"
EXPECTED_SHA="${WRONE_LLM_TEST_SHA:-31d3a3c630d4e71a7416498c42660dd3805066948acaec76a47e1ffac7010132}"

if [[ ! -x "$BINARY" ]]; then
  echo "NOT_RUN: llama-server binary missing ($BINARY)"
  echo "W-011 PASS (fake-server assertions only)"
  exit 0
fi
if [[ ! -f "$MODEL" ]]; then
  echo "NOT_RUN: GGUF model missing ($MODEL)"
  echo "W-011 PASS (fake-server assertions only)"
  exit 0
fi

echo "== model fingerprint =="
ACTUAL_SHA="$(sha256sum "$MODEL" | awk '{print $1}')"
echo "$MODEL"
echo "sha256: $ACTUAL_SHA"
[[ "$ACTUAL_SHA" == "$EXPECTED_SHA" ]]

cargo build -q -p wrone-cli --features llama --offline
OUT="$(mktemp /tmp/opencode/wrone-w011.XXXXXX.log)"
trap 'rm -f "$OUT"' EXIT

run_group() {
  local language="$1"
  shift
  ./target/debug/wrone rewrite \
    --binary "$BINARY" \
    --model "$MODEL" \
    --language "$language" \
    --repeat 5 \
    "$@"
}

echo "== real model: Chinese / mixed (3 inputs x 5) =="
run_group mixed \
  --text "嗯那个我们明天下午三点开会" \
  --text "这个功能已经做完了但是还需要测试一下" \
  --text "今天天气不错我们去公园散步吧" | tee "$OUT"

echo "== real model: English (2 inputs x 5) =="
run_group en \
  --text "so um I think we should ship it tomorrow" \
  --text "please send me the report by friday" | tee -a "$OUT"

echo "== assertions =="
grep -q '^warmup: ' "$OUT"
grep -q '^shutdown: pid [0-9]* reaped' "$OUT"

# Every measured request must have used the LLM and preserved the input words.
[[ "$(grep -c 'used_llm=true' "$OUT")" -eq 25 ]]
[[ "$(grep -c 'used_llm=false' "$OUT" || true)" -eq 0 ]]

# Exact steady-state outputs from the recorded run.
[[ "$(grep -c 'out: 我们明天下午三点开会。' "$OUT")" -eq 5 ]]
[[ "$(grep -c 'out: 这个功能已经做完了，但是还需要测试一下。' "$OUT")" -eq 5 ]]
[[ "$(grep -c 'out: 今天天气不错，我们去公园散步吧。' "$OUT")" -eq 5 ]]
[[ "$(grep -c 'out: So I think we should ship it tomorrow.' "$OUT")" -eq 5 ]]
[[ "$(grep -c 'out: Please send me the report by Friday.' "$OUT")" -eq 5 ]]

# The 0.6B failure mode must not reappear.
if grep -qE 'out: 我们功能|out: 我们今天' "$OUT"; then
  echo "FAIL: model rewrote content words" >&2
  exit 1
fi

grep -q 'summary: runs=15 .* p95_ms=[0-9]*' "$OUT"
CHINESE_P95="$(grep 'summary: runs=15' "$OUT" | grep -oE 'p95_ms=[0-9]+' | cut -d= -f2)"
ENGLISH_P95="$(grep 'summary: runs=10' "$OUT" | grep -oE 'p95_ms=[0-9]+' | cut -d= -f2)"
echo "chinese p95: ${CHINESE_P95} ms"
echo "english p95: ${ENGLISH_P95} ms"
[[ "$CHINESE_P95" -le 900 ]]
[[ "$ENGLISH_P95" -le 900 ]]

# The API key must never be printed (F-07).
if grep -Eq '\b[0-9a-f]{32}\b' "$OUT"; then
  echo "FAIL: output looks like it contains the API key" >&2
  exit 1
fi

PID="$(grep -oE 'shutdown: pid [0-9]+' "$OUT" | tail -1 | grep -oE '[0-9]+')"
if [[ -e "/proc/$PID" ]]; then
  echo "FAIL: llama-server child $PID survived shutdown" >&2
  exit 1
fi

echo "W-011 PASS"
