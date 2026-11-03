#!/usr/bin/env bash
# W-012 acceptance gate: Kokoro low-latency TTS, segmentation, cache, real WAV.
#
# Prerequisites:
#   - sherpa-onnx shared libraries (SHERPA_ONNX_LIB_DIR or the Python wheel path)
#   - Kokoro fp32 model directory (WRONE_TTS_TEST_MODEL or the imported default)
# Missing prerequisites are reported as NOT_RUN; the offline assertions still run.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN=stable
export CARGO_NET_OFFLINE=true

echo "== default feature: segmentation, cache, mock TTS =="
cargo test -p wrone-tts --offline
cargo clippy -p wrone-tts --all-targets --offline -- -D warnings

echo "== playback stop budget (<200 ms, real pw-play child) =="
if command -v pw-play >/dev/null 2>&1; then
  STOP_OUT="$(cargo run -q -p wrone-audio --example playback_stop --offline 2>&1)"
  echo "$STOP_OUT"
  STOP_MS="$(grep -oE 'playback_stop_ms: [0-9]+' <<<"$STOP_OUT" | grep -oE '[0-9]+')"
  [[ -n "$STOP_MS" ]]
  [[ "$STOP_MS" -le 200 ]]
else
  echo "NOT_RUN: pw-play is unavailable; playback stop not measured"
fi

LIB_DIR="${SHERPA_ONNX_LIB_DIR:-$HOME/.local/lib/python3.14/site-packages/sherpa_onnx/lib}"
if [[ ! -d "$LIB_DIR" ]]; then
  echo "NOT_RUN: sherpa-onnx shared libraries missing ($LIB_DIR)"
  echo "W-012 PASS (offline assertions only)"
  exit 0
fi
export SHERPA_ONNX_LIB_DIR="$LIB_DIR"

echo "== sherpa feature: real adapter compiles and unit tests pass =="
cargo test -p wrone-tts --features sherpa --offline
cargo clippy -p wrone-tts --all-targets --features sherpa --offline -- -D warnings
cargo clippy -p wrone-cli --all-targets --features sherpa --offline -- -D warnings
cargo build -q -p wrone-cli --features sherpa --offline

MODEL="${WRONE_TTS_TEST_MODEL:-/home/user/AndroidStudioProjects/naoacrtoc/models/tts/kokoro-multi-lang-v1_1}"
if [[ ! -f "$MODEL/model.onnx" ]]; then
  echo "NOT_RUN: Kokoro model missing ($MODEL)"
  echo "W-012 PASS (offline assertions only)"
  exit 0
fi

TMP="$(mktemp -d /tmp/opencode/wrone-w012.XXXXXX)"
cleanup() {
  rm -rf "$TMP"
}
trap cleanup EXIT
# Keep model/cache/config state isolated, but leave XDG_RUNTIME_DIR alone so
# pw-play can reach the session PipeWire daemon.
export XDG_CACHE_HOME="$TMP/cache"
export XDG_DATA_HOME="$TMP/data"
export XDG_CONFIG_HOME="$TMP/config"

BIN="$ROOT/target/debug/wrone"

echo "== model fingerprint matches framework/models.toml =="
python3 - "$MODEL" <<'PY'
import hashlib
import pathlib
import sys
import tomllib

model_dir = pathlib.Path(sys.argv[1])
manifest = tomllib.loads(pathlib.Path("framework/models.toml").read_text())
profile = next(p for p in manifest["profiles"] if p["id"] == "tts-kokoro-multi-lang-v1-1-fp32")
assert profile["license"] == "Apache-2.0"
for entry in profile["files"]:
    path = model_dir / entry["path"]
    with path.open("rb") as handle:
        digest = hashlib.file_digest(handle, "sha256").hexdigest()
    size = path.stat().st_size
    assert digest == entry["sha256"], f"{path}: {digest} != {entry['sha256']}"
    assert size == entry["size"], f"{path}: {size} != {entry['size']}"
    print(f"sha256 ok: {entry['path']} ({size} bytes)")
license_file = model_dir / "LICENSE"
assert license_file.is_file()
assert "Apache License" in license_file.read_text()
print("license: Apache-2.0")
PY

echo "== missing model fails explicitly (F-02: no system TTS fallback) =="
set +e
MISSING_OUT="$("$BIN" speak --model-dir "$TMP/missing-model" --output "$TMP/missing.wav" "测试" 2>&1)"
MISSING_CODE=$?
set -e
echo "$MISSING_OUT"
[[ "$MISSING_CODE" -ne 0 ]]
grep -q "model is missing" <<<"$MISSING_OUT"
[[ ! -e "$TMP/missing.wav" ]]

echo "== real synthesis: 4 texts x 3 rounds =="
run_speak() {
  local name="$1"
  local text="$2"
  shift 2
  "$BIN" speak \
    --model-dir "$MODEL" \
    --output "$TMP/$name.wav" \
    "$@" "$text" 2>/dev/null
}

assert_timing() {
  local name="$1"
  local output="$2"
  echo "--- $name"
  echo "$output"
  local first
  first="$(grep -oE 'first_segment_ms: [0-9]+' <<<"$output" | grep -oE '[0-9]+')"
  local rss
  rss="$(grep -oE 'peak_rss_kb: [0-9]+' <<<"$output" | grep -oE '[0-9]+')"
  [[ -n "$first" && -n "$rss" ]]
  [[ "$first" -le 800 ]]
  [[ "$rss" -le 1200000 ]]
}

for round in 1 2 3; do
  assert_timing "zh-$round" "$(run_speak "zh-$round" '你好，世界。' --no-cache)"
  assert_timing "zh-long-$round" \
    "$(run_speak "zh-long-$round" '这是一个比较长的句子，用来测试首包时间是否能够满足要求。' --no-cache)"
  assert_timing "mixed-$round" \
    "$(run_speak "mixed-$round" '中英文混合 test 一下，看看首包延迟。' --no-cache)"
  assert_timing "en-$round" \
    "$(run_speak "en-$round" 'Hello, this is a longer sentence to test the first audio packet latency.' --no-cache)"
done

echo "== WAV format: 24 kHz mono s16, non-empty =="
python3 - "$TMP" <<'PY'
import pathlib
import sys
import wave

root = pathlib.Path(sys.argv[1])
wavs = sorted(root.glob("*.wav"))
assert len(wavs) == 12, [p.name for p in wavs]
for path in wavs:
    with wave.open(str(path)) as f:
        assert f.getnchannels() == 1, (path, f.getnchannels())
        assert f.getsampwidth() == 2, (path, f.getsampwidth())
        assert f.getframerate() == 24_000, (path, f.getframerate())
        frames = f.getnframes()
        assert frames > 0, path
        duration_ms = frames * 1000 / f.getframerate()
    print(f"wav ok: {path.name} {duration_ms:.0f} ms")
PY

echo "== WAV is playable (pw-play, muted) =="
if command -v pw-play >/dev/null 2>&1; then
  pw-play --volume 0 "$TMP/zh-1.wav"
else
  echo "NOT_RUN: pw-play is unavailable"
fi

echo "== cache: hit on repeat, miss on voice/speed change =="
CACHE_TEXT='缓存命中测试文本。'
FIRST="$(run_speak cache-first "$CACHE_TEXT")"
echo "$FIRST"
grep -q '^cache:    miss' <<<"$FIRST"
SECOND="$(run_speak cache-second "$CACHE_TEXT")"
echo "$SECOND"
grep -q '^cache:    hit' <<<"$SECOND"
# A cache hit must not report synthesis timings.
if grep -q '^first_segment_ms:' <<<"$SECOND"; then
  echo "FAIL: cache hit reported synthesis timings" >&2
  exit 1
fi
VOICE="$(run_speak cache-voice "$CACHE_TEXT" --voice 0)"
echo "$VOICE"
grep -q '^cache:    miss' <<<"$VOICE"
SPEED="$(run_speak cache-speed "$CACHE_TEXT" --speed 1.2)"
echo "$SPEED"
grep -q '^cache:    miss' <<<"$SPEED"
CACHE_FILES="$(find "$XDG_CACHE_HOME/wrone/tts/kokoro" -type f -name '*.wav' | wc -l)"
[[ "$CACHE_FILES" -ge 3 ]]
echo "cache files: $CACHE_FILES"

echo "W-012 PASS"
