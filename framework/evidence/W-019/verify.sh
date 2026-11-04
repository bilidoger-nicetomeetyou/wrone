#!/usr/bin/env bash
# W-019 gate: repeatable verify-all, card logs with exit codes, bench JSON
# contract, CI YAML syntax and real-model performance budgets.
#
# Real-model measurements are skipped explicitly (NOT_RUN) when the models or
# llama-server are absent. Missing data is never reported as PASS (F-10).
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"

EVIDENCE="framework/evidence/W-019"
mkdir -p "$EVIDENCE"
STAMP="$(date +%Y%m%d-%H%M%S)"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/wrone-w019.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

FAIL=0
NOT_RUN=0
BIN="$ROOT/target/debug/wrone"

fail() {
  echo "FAIL: $*"
  FAIL=$((FAIL + 1))
}

not_run() {
  echo "NOT_RUN: $*"
  NOT_RUN=$((NOT_RUN + 1))
}

need() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "missing required command: $1" >&2
    exit 2
  fi
}

need cargo
need jq
need python3

echo "== format =="
cargo fmt --all -- --check || fail "cargo fmt"

echo "== build (default features) =="
cargo build -p wrone-cli --offline || fail "default build"

echo "== bench JSON contract (mock build) =="
"$BIN" bench --json-out "$WORK/bench-mock.json" >"$WORK/bench-mock.out" 2>"$WORK/bench-mock.err" \
  || fail "bench (mock) did not exit 0 without --require-all"
jq . "$WORK/bench-mock.json" >/dev/null || fail "bench JSON is not parseable by jq"
jq -e '.schema == "wrone.bench.v1"' "$WORK/bench-mock.json" >/dev/null || fail "bench schema"
jq -e '.budgets | has("asr_rtf") and has("asr_second_pass_ms") and has("llm_p95_ms") and has("tts_first_packet_ms") and has("stop_latency_ms") and has("peak_rss_mb") and has("peak_vram_mb")' \
  "$WORK/bench-mock.json" >/dev/null || fail "bench budgets are incomplete"
jq -e '[.metrics[] | has("status") and has("source") and has("budget") and has("actual") and has("unit") and has("pass") and has("detail")] | all' \
  "$WORK/bench-mock.json" >/dev/null || fail "bench metric fields are incomplete"
jq -e '[.metrics[] | select(.status == "not_run" and .pass != null)] | length == 0' \
  "$WORK/bench-mock.json" >/dev/null || fail "a not_run metric claims pass"
jq -e '.overall.status == "incomplete" and .overall.budgets_met == true' \
  "$WORK/bench-mock.json" >/dev/null || fail "mock bench overall status"
cp "$WORK/bench-mock.json" "$EVIDENCE/bench-mock.json"
if "$BIN" bench --require-all >"$WORK/bench-require-all.out" 2>&1; then
  fail "--require-all accepted an incomplete bench report"
else
  echo "PASS: --require-all exits non-zero when metrics are not_run"
fi
if [[ -s "$WORK/bench-mock.err" ]]; then
  echo "--- bench stderr ---"
  sed -n '1,20p' "$WORK/bench-mock.err"
fi

echo "== bench JSON contract (real models) =="
LIB_DIR="${SHERPA_ONNX_LIB_DIR:-$(ls -d "$HOME"/.local/lib/python3*/site-packages/sherpa_onnx/lib 2>/dev/null | tail -1 || true)}"
ASR_DIR="${WRONE_ASR_MODEL_DIR:-/home/user/AndroidStudioProjects/naoacrtoc/models/asr/streaming-zipformer-bilingual-zh-en-2023-02-20}"
FINAL_DIR="${WRONE_ASR_FINAL_DIR:-/home/user/AndroidStudioProjects/naoacrtoc/models/asr/sensevoice}"
TTS_DIR="${WRONE_TTS_MODEL_DIR:-/home/user/AndroidStudioProjects/naoacrtoc/models/tts/kokoro-multi-lang-v1_1}"
LLM_MODEL="${WRONE_LLM_MODEL:-/home/user/AndroidStudioProjects/naoacrtoc/models/llm/archive/Qwen3-0.6B-Q4_K_M.gguf}"
LLAMA_SERVER="${WRONE_LLAMA_SERVER:-/home/user/llama.cpp/App/llama-server}"
WAV="${WRONE_E2E_WAV:-$ASR_DIR/test_wavs/0.wav}"

if [[ -z "$LIB_DIR" || ! -f "$LIB_DIR/libsherpa-onnx-c-api.so" ]]; then
  not_run "sherpa-onnx native libraries not found"
elif [[ ! -d "$ASR_DIR" || ! -d "$FINAL_DIR" || ! -d "$TTS_DIR" || ! -f "$LLM_MODEL" ]]; then
  not_run "real ASR/TTS/LLM models not imported"
elif [[ ! -x "$LLAMA_SERVER" || ! -f "$WAV" ]]; then
  not_run "llama-server or test WAV missing"
else
  cat >"$WORK/config.real.toml" <<EOF
[llm]
server_binary = "$LLAMA_SERVER"
timeout_ms = 1500
max_tokens = 256
gpu_layers = 99
ctx_size = 4096
EOF
  echo "== build with real engines =="
  if ! cargo build -p wrone-cli --features sherpa,llama --offline; then
    fail "real-engine build"
  else
    for run in 1 2; do
      echo "-- real bench run $run --"
      if "$BIN" bench \
        --wav "$WAV" \
        --asr-model-dir "$ASR_DIR" \
        --asr-final-dir "$FINAL_DIR" \
        --llm-model "$LLM_MODEL" \
        --tts-model-dir "$TTS_DIR" \
        --config "$WORK/config.real.toml" \
        --json-out "$WORK/bench-real-$run.json" \
        --require-all; then
        echo "PASS: real bench run $run met every budget"
      else
        fail "real bench run $run exceeded a budget or skipped a metric"
      fi
    done
    cp "$WORK/bench-real-1.json" "$EVIDENCE/bench-real.json"
    jq -e '.overall.status == "pass" and .overall.not_run == 0 and .overall.failed == 0' \
      "$EVIDENCE/bench-real.json" >/dev/null || fail "real bench did not report a complete pass"
    echo "--- real bench summary ---"
    jq '{overall, metrics: (.metrics | with_entries(.value |= {actual, budget, unit, pass, detail}))}' \
      "$EVIDENCE/bench-real.json"
  fi
fi

echo "== CI workflow syntax =="
python3 - <<'PY' || fail "ci.yml is not valid YAML"
import yaml
with open(".github/workflows/ci.yml", encoding="utf-8") as handle:
    data = yaml.safe_load(handle)
assert data["jobs"]["gate"]["steps"], "ci gate job has no steps"
PY
grep -q 'bench --json-out' .github/workflows/ci.yml \
  || fail "CI does not smoke-test the bench JSON contract"
grep -q 'cargo test --workspace' .github/workflows/ci.yml \
  || fail "CI does not run the workspace tests"

echo "== repeatable full gate =="
# Negative smoke: a failing command must make verify-all return non-zero.
mkdir -p "$WORK/bin"
printf '#!/bin/sh\nexit 1\n' >"$WORK/bin/cargo"
chmod +x "$WORK/bin/cargo"
if PATH="$WORK/bin:$PATH" bash scripts/verify-all.sh --quick >"$WORK/verify-all-negative.log" 2>&1; then
  fail "verify-all.sh returned 0 while cargo was failing"
else
  echo "PASS: verify-all.sh returns non-zero on a failing gate"
fi
rm -f "$(ls -t framework/evidence/_gates/verify-all-*.log | head -1)"
bash scripts/verify-all.sh || fail "verify-all.sh returned non-zero"
cp "$(ls -t framework/evidence/_gates/verify-all-*.log | head -1)" "$EVIDENCE/verify-all-latest.log"

echo "== card gate log with exit codes =="
bash scripts/verify-card.sh W-001 || fail "verify-card.sh W-001 returned non-zero"
CARD_LOG="$(ls -t framework/evidence/W-001/verify-*.log | head -1)"
grep -q 'PASS([0-9]*ms):' "$CARD_LOG" || fail "verify-card log has no per-command elapsed time"
grep -q 'total_elapsed_ms=' "$CARD_LOG" || fail "verify-card log has no total duration"
grep -Eq '^(PASS|FAIL)\(' "$CARD_LOG" || fail "verify-card log has no command exit status"
cp "$CARD_LOG" "$EVIDENCE/verify-card-W-001-latest.log"

echo "== summary =="
echo "FAIL=$FAIL NOT_RUN=$NOT_RUN"
if [[ "$FAIL" -ne 0 ]]; then
  exit 1
fi
exit 0
