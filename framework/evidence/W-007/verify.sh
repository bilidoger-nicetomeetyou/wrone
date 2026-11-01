#!/usr/bin/env bash
# W-007 acceptance gate: streaming zipformer ASR (feature-gated, real model).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN=stable

LIB_DIR="${SHERPA_ONNX_LIB_DIR:-$(ls -d "$HOME"/.local/lib/python3*/site-packages/sherpa_onnx/lib 2>/dev/null | tail -1 || true)}"
if [[ -z "$LIB_DIR" || ! -f "$LIB_DIR/libsherpa-onnx-c-api.so" ]]; then
  echo "NOT_RUN: sherpa-onnx native libraries not found"
  exit 0
fi
export SHERPA_ONNX_LIB_DIR="$LIB_DIR"

echo "== default build must not link sherpa =="
cargo tree -p wrone-asr --offline | tee /tmp/opencode/wrone-asr-tree.txt
if grep -q "sherpa-onnx" /tmp/opencode/wrone-asr-tree.txt; then
  echo "FAIL: sherpa-onnx is a default dependency" >&2
  exit 1
fi
cargo test -p wrone-asr --offline

echo "== sherpa feature build =="
cargo test -p wrone-asr --features sherpa --offline

MODEL_DIR="${WRONE_ASR_TEST_DIR:-/home/user/AndroidStudioProjects/naoacrtoc/models/asr/streaming-zipformer-bilingual-zh-en-2023-02-20}"
FINAL_DIR="${WRONE_ASR_FINAL_DIR:-/home/user/AndroidStudioProjects/naoacrtoc/models/asr/sensevoice}"
if [[ ! -d "$MODEL_DIR" ]]; then
  echo "NOT_RUN: streaming model dir missing ($MODEL_DIR)"
  exit 0
fi

echo "== real model: unit + fixture test =="
export WRONE_ASR_TEST_DIR="$MODEL_DIR"
export WRONE_ASR_FINAL_DIR="$FINAL_DIR"
cargo test -p wrone-asr --features sherpa --offline --test sherpa_real -- --nocapture

echo "== model manifest cross-check (F-05) =="
python3 scripts/verify-models.py asr-streaming-zipformer-bilingual-zh-en "$MODEL_DIR"

echo "== CLI: SHA-256, partial count, RTF, peak RSS =="
cargo build -q -p wrone-cli --features sherpa --offline
OUT="$(./target/debug/wrone transcribe \
  --wav "$MODEL_DIR/test_wavs/0.wav" \
  --model-dir "$MODEL_DIR" \
  --final-dir "$FINAL_DIR" 2>&1)"
echo "$OUT"
grep -Eq 'sha256:  [0-9a-f]{12}' <<<"$OUT"
grep -q 'streaming: "昨天是' <<<"$OUT"
grep -Eq 'audio [0-9]+ ms, partials [1-9][0-9]*, decode [0-9]+ ms, rtf 0\.[0-9]+' <<<"$OUT"
grep -Eq 'peak_rss_kb: [1-9][0-9]+' <<<"$OUT"

echo "W-007 PASS"
