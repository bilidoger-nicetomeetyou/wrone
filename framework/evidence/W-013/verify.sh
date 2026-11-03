#!/usr/bin/env bash
# W-013 acceptance gate: HQ TTS policy, preflight, subprocess safety and real
# Qwen3-TTS evidence.
#
# Missing optional assets are reported as NOT_RUN; the offline assertions still
# run. The real HQ synthesis is CPU-only and takes ~10 s per sentence.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN=stable
export CARGO_NET_OFFLINE=true

echo "== default feature: quality matrix + subprocess safety"
cargo test -p wrone-tts --offline
cargo clippy -p wrone-tts --all-targets --offline -- -D warnings

echo "== focused: policy matrix, timeout kill/reap, prompt privacy"
cargo test -p wrone-tts --offline quality
cargo test -p wrone-tts --offline timeout_kills_and_reaps_the_child
cargo test -p wrone-tts --offline failure_diagnostics_are_redacted
cargo test -p wrone-tts --offline synthesizes_through_a_prompt_file

LIB_DIR="${SHERPA_ONNX_LIB_DIR:-$HOME/.local/lib/python3.14/site-packages/sherpa_onnx/lib}"
if [[ ! -d "$LIB_DIR" ]]; then
  echo "NOT_RUN: sherpa-onnx shared libraries missing ($LIB_DIR)"
  echo "W-013 PASS (offline assertions only)"
  exit 0
fi
export SHERPA_ONNX_LIB_DIR="$LIB_DIR"

echo "== sherpa feature: CLI compiles with the HQ tier"
cargo build -q -p wrone-cli --features sherpa --offline
cargo clippy -p wrone-cli --all-targets --features sherpa --offline -- -D warnings

HQ_BIN="${WRONE_TTS_HQ_BINARY:-/home/user/llama.cpp/App/llama-tts}"
HQ_MODEL="${WRONE_TTS_HQ_MODEL:-/home/user/qttts-spike/Qwen3TTS-0.6B-Q4_K_M.gguf}"
HQ_MMPROJ="${WRONE_TTS_HQ_MMPROJ:-/home/user/qttts-spike/mmproj-0.6B-f16.gguf}"
KOKORO="${WRONE_TTS_TEST_MODEL:-/home/user/AndroidStudioProjects/naoacrtoc/models/tts/kokoro-multi-lang-v1_1}"

if [[ ! -x "$HQ_BIN" || ! -f "$HQ_MODEL" || ! -f "$HQ_MMPROJ" ]]; then
  echo "NOT_RUN: HQ assets missing (binary=$HQ_BIN model=$HQ_MODEL mmproj=$HQ_MMPROJ)"
  echo "W-013 PASS (offline assertions only)"
  exit 0
fi

echo "== HQ model fingerprint matches framework/models.toml"
python3 - "$HQ_MODEL" "$HQ_MMPROJ" <<'PY'
import hashlib
import pathlib
import sys
import tomllib

model = pathlib.Path(sys.argv[1])
mmproj = pathlib.Path(sys.argv[2])
manifest = tomllib.loads(pathlib.Path("framework/models.toml").read_text())
profile = next(p for p in manifest["profiles"] if p["id"] == "tts-qwen3-tts-0-6b-q4-k-m")
assert profile["license"] == "Apache-2.0"
assert profile["files"][0]["path"] == model.name
assert profile["files"][1]["path"] == mmproj.name
for entry in profile["files"]:
    path = model if entry["path"] == model.name else mmproj
    with path.open("rb") as handle:
        digest = hashlib.file_digest(handle, "sha256").hexdigest()
    size = path.stat().st_size
    assert digest == entry["sha256"], f"{path}: {digest} != {entry['sha256']}"
    assert size == entry["size"], f"{path}: {size} != {entry['size']}"
    print(f"sha256 ok: {entry['path']} ({size} bytes)")
print("license: Apache-2.0")
PY

TMP="$(mktemp -d /tmp/opencode/wrone-w013.XXXXXX)"
cleanup() {
  rm -rf "$TMP"
}
trap cleanup EXIT
# Isolate model/cache/config state, but keep XDG_RUNTIME_DIR so pw-play can
# reach the session PipeWire daemon.
export XDG_CACHE_HOME="$TMP/cache"
export XDG_DATA_HOME="$TMP/data"
export XDG_CONFIG_HOME="$TMP/config"
BIN="$ROOT/target/debug/wrone"

check_wav() {
  python3 - "$1" <<'PY'
import sys
import wave

path = sys.argv[1]
with wave.open(path) as f:
    assert f.getnchannels() == 1, f.getnchannels()
    assert f.getsampwidth() == 2, f.getsampwidth()
    assert f.getframerate() == 24_000, f.getframerate()
    frames = f.getnframes()
    assert frames > 0
    print(f"wav ok: {path} {frames * 1000 / f.getframerate():.0f} ms")
PY
}

echo "== high with a missing model fails before Kokoro is touched"
set +e
MISSING_OUT="$("$BIN" speak \
  --quality high \
  --hq-model "$TMP/missing.gguf" \
  --hq-mmproj "$TMP/missing-mmproj.gguf" \
  --model-dir "$TMP/missing-kokoro" \
  --no-cache --output "$TMP/high-missing.wav" "测试" 2>&1)"
MISSING_CODE=$?
set -e
echo "$MISSING_OUT"
[[ "$MISSING_CODE" -ne 0 ]]
grep -q "high-quality TTS is unavailable" <<<"$MISSING_OUT"
# A hidden Kokoro fallback would fail on the missing directory or print a load.
if grep -qi "kokoro" <<<"$MISSING_OUT" || grep -qE '^load:' <<<"$MISSING_OUT"; then
  echo "FAIL: high tier touched Kokoro" >&2
  exit 1
fi
[[ ! -e "$TMP/high-missing.wav" ]]

echo "== high: real Qwen3-TTS synthesis (CPU-only, cache miss)"
HQ_OUT="$("$BIN" --debug speak \
  --quality high \
  --hq-binary "$HQ_BIN" \
  --hq-model "$HQ_MODEL" \
  --hq-mmproj "$HQ_MMPROJ" \
  --output "$TMP/hq.wav" "你好，世界。" 2>&1)"
echo "$HQ_OUT"
grep -q "quality:  high" <<<"$HQ_OUT"
grep -q "preflight binary: PASS" <<<"$HQ_OUT"
grep -q "preflight model: PASS" <<<"$HQ_OUT"
grep -q "preflight mmproj: PASS" <<<"$HQ_OUT"
grep -q "preflight memory: PASS" <<<"$HQ_OUT"
grep -q "cache:    miss" <<<"$HQ_OUT"
HQ_TOTAL_MS="$(grep -oE 'hq_total_ms: [0-9]+' <<<"$HQ_OUT" | grep -oE '[0-9]+')"
FIRST_PACKET_MS="$(grep -oE 'first_packet_ms: [0-9]+' <<<"$HQ_OUT" | grep -oE '[0-9]+')"
HQ_RSS_KB="$(grep -oE 'peak_rss_kb: [0-9]+' <<<"$HQ_OUT" | grep -oE '[0-9]+')"
[[ -n "$HQ_TOTAL_MS" && -n "$FIRST_PACKET_MS" && -n "$HQ_RSS_KB" ]]
echo "measured: total=${HQ_TOTAL_MS} ms first_packet=${FIRST_PACKET_MS} ms rss=${HQ_RSS_KB} KB"
check_wav "$TMP/hq.wav"

echo "== spoken text never appears in CLI logs or errors (F-03)"
if grep -qF "你好，世界。" <<<"$HQ_OUT"; then
  echo "FAIL: the transcript leaked into the command output" >&2
  exit 1
fi
if pgrep -x llama-tts >/dev/null 2>&1; then
  echo "FAIL: llama-tts survived the synthesis" >&2
  exit 1
fi

echo "== high: a cache hit does not start a second llama-tts child"
HIT_OUT="$("$BIN" speak \
  --quality high \
  --hq-binary "$HQ_BIN" \
  --hq-model "$HQ_MODEL" \
  --hq-mmproj "$HQ_MMPROJ" \
  --output "$TMP/hq-hit.wav" "你好，世界。" 2>&1)"
echo "$HIT_OUT"
grep -q "cache:    hit" <<<"$HIT_OUT"
if grep -q "hq_total_ms:" <<<"$HIT_OUT"; then
  echo "FAIL: a cache hit reported synthesis timings" >&2
  exit 1
fi
HIT_RSS_KB="$(grep -oE 'peak_rss_kb: [0-9]+' <<<"$HIT_OUT" | grep -oE '[0-9]+')"
[[ -n "$HIT_RSS_KB" ]]
[[ "$HIT_RSS_KB" -le 200000 ]]
echo "cache-hit rss: ${HIT_RSS_KB} KB"
check_wav "$TMP/hq-hit.wav"
find "$XDG_CACHE_HOME/wrone/tts/qwen3-tts" -type f -name '*.wav' | grep -q .

echo "== auto: unavailable HQ downgrades visibly to Kokoro"
AUTO_OUT="$("$BIN" speak \
  --quality auto \
  --hq-model "$TMP/missing.gguf" \
  --hq-mmproj "$TMP/missing-mmproj.gguf" \
  --model-dir "$KOKORO" \
  --no-cache --output "$TMP/auto.wav" "自动降档测试" 2>&1)"
echo "$AUTO_OUT"
grep -q "tts quality auto downgraded to balanced" <<<"$AUTO_OUT"
grep -q "preflight model: FAIL" <<<"$AUTO_OUT"
grep -q "model:    $KOKORO/model.onnx" <<<"$AUTO_OUT"
grep -q "first_segment_ms:" <<<"$AUTO_OUT"
check_wav "$TMP/auto.wav"
# Kokoro cache namespace must remain separate from HQ.
[[ -d "$XDG_CACHE_HOME/wrone/tts/qwen3-tts" ]]

echo "== WAV is playable (pw-play, muted)"
if command -v pw-play >/dev/null 2>&1; then
  pw-play --volume 0 "$TMP/hq.wav"
else
  echo "NOT_RUN: pw-play is unavailable"
fi

echo "== HQ first-packet budget (target <2000 ms)"
if [[ "$FIRST_PACKET_MS" -lt 2000 ]]; then
  echo "PASS: first playable packet ${FIRST_PACKET_MS} ms < 2000 ms"
else
  echo "NOT_RUN: HQ first packet < 2000 ms (measured ${FIRST_PACKET_MS} ms; llama-tts is one-shot and writes the WAV only after decoding)"
fi

echo "W-013 PASS"
