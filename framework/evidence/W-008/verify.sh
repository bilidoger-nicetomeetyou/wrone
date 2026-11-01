#!/usr/bin/env bash
# W-008 acceptance gate: second pass, fallback, timeout, concurrency.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN=stable

echo "== pipeline: success / failure / timeout / fast tier / concurrency =="
cargo test -p wrone-core --offline second_pass
cargo test -p wrone-core --offline fast_quality_skips_finalizer
cargo test -p wrone-core --offline partials_are_not_blocked_by_the_second_pass

LIB_DIR="${SHERPA_ONNX_LIB_DIR:-$(ls -d "$HOME"/.local/lib/python3*/site-packages/sherpa_onnx/lib 2>/dev/null | tail -1 || true)}"
MODEL_DIR="${WRONE_ASR_TEST_DIR:-/home/user/AndroidStudioProjects/naoacrtoc/models/asr/streaming-zipformer-bilingual-zh-en-2023-02-20}"
FINAL_DIR="${WRONE_ASR_FINAL_DIR:-/home/user/AndroidStudioProjects/naoacrtoc/models/asr/sensevoice}"

if [[ -z "$LIB_DIR" || ! -f "$LIB_DIR/libsherpa-onnx-c-api.so" ]]; then
  echo "NOT_RUN: sherpa-onnx native libraries not found"
  exit 0
fi
if [[ ! -d "$MODEL_DIR" || ! -d "$FINAL_DIR" ]]; then
  echo "NOT_RUN: real ASR models not imported ($MODEL_DIR / $FINAL_DIR)"
  exit 0
fi
export SHERPA_ONNX_LIB_DIR="$LIB_DIR"
export WRONE_ASR_TEST_DIR="$MODEL_DIR"
export WRONE_ASR_FINAL_DIR="$FINAL_DIR"

echo "== real SenseVoice second pass =="
python3 scripts/verify-models.py asr-sensevoice-small-int8 "$FINAL_DIR"
cargo test -p wrone-asr --features sherpa --offline --test sherpa_real sensevoice -- --nocapture

echo "== streaming vs second-pass text on a fixed WAV =="
cargo build -q -p wrone-cli --features sherpa --offline
OUT="$(./target/debug/wrone transcribe \
  --wav "$MODEL_DIR/test_wavs/0.wav" \
  --model-dir "$MODEL_DIR" \
  --final-dir "$FINAL_DIR" 2>&1)"
echo "$OUT"
STREAMING="$(grep '^streaming:' <<<"$OUT")"
SECOND="$(grep '^second-pass:' <<<"$OUT")"
[[ -n "$STREAMING" && -n "$SECOND" ]]
# The second pass adds ITN punctuation and lower-case English.
grep -q '，' <<<"$SECOND"
grep -qi 'monday' <<<"$SECOND"
grep -q '星期三' <<<"$SECOND"
# RTF budget: streaming must run faster than real time on this host (debug build).
grep -Eq 'rtf 0\.[0-9]+' <<<"$STREAMING"

echo "W-008 PASS"
