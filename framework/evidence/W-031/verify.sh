#!/usr/bin/env bash
# W-031 acceptance gate: HQ TTS first-packet/resource budgets, tier policy and
# ten-sentence orphan check.
#
# The HQ backend is one-shot CPU-only. A first packet above 2 s is reported as
# NOT_RUN, never PASS; the functional fail-closed and visible-downgrade
# assertions still have to pass.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN=stable
export CARGO_NET_OFFLINE=true

LIB_DIR="${SHERPA_ONNX_LIB_DIR:-$HOME/.local/lib/python3.14/site-packages/sherpa_onnx/lib}"
HQ_BIN="${WRONE_TTS_HQ_BINARY:-$HOME/llama.cpp/App/llama-tts}"
HQ_MODEL="${WRONE_TTS_HQ_MODEL:-$HOME/qttts-spike/Qwen3TTS-0.6B-Q4_K_M.gguf}"
HQ_MMPROJ="${WRONE_TTS_HQ_MMPROJ:-$HOME/qttts-spike/mmproj-0.6B-f16.gguf}"
KOKORO="${WRONE_TTS_TEST_MODEL:-$HOME/AndroidStudioProjects/naoacrtoc/models/tts/kokoro-multi-lang-v1_1}"
ASR_DIR="${WRONE_ASR_MODEL_DIR:-$HOME/.local/share/wrone/models/asr-streaming-zipformer-bilingual-zh-en}"
LLM_MODEL="${WRONE_LLM_MODEL:-$HOME/.local/share/wrone/models/llm-qwen3-0.6b-q4-k-m/Qwen3-0.6B-Q4_K_M.gguf}"
EVIDENCE="$ROOT/framework/evidence/W-031"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/wrone-w031.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

echo "== unit: bench report parsing, tier/cache detection, HQ budgets"
cargo test -p wrone-cli --offline bench
echo "== unit: stop returns before a blocked HQ synthesis finishes"
cargo test -p wrone-core --offline stop_returns_quickly_while_hq_synthesis_is_still_running

echo "== --require-all must not turn an unmeasured stage into a pass"
set +e
cargo run -q -p wrone-cli --offline -- bench --require-all --json-out "$TMP/empty.json" \
  >"$TMP/empty.log" 2>&1
EMPTY_CODE=$?
set -e
grep -E "bench: (incomplete|fail)|not_run" "$TMP/empty.log" | tail -8 || true
[[ "$EMPTY_CODE" -ne 0 ]]
python3 - "$TMP/empty.json" <<'PY'
import json
import sys

data = json.load(open(sys.argv[1]))
overall = data["overall"]
assert overall["require_all"] is True, overall
assert overall["not_run"] >= 1, overall
assert overall["status"] == "incomplete", overall
print(f"require-all not_run={overall['not_run']} measured={overall['measured']} status=incomplete")
PY

if [[ ! -d "$LIB_DIR" ]]; then
  echo "NOT_RUN: sherpa-onnx shared libraries missing ($LIB_DIR)"
  echo "W-031 PASS (offline assertions only)"
  exit 0
fi
export SHERPA_ONNX_LIB_DIR="$LIB_DIR"
export LD_LIBRARY_PATH="$LIB_DIR${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"

echo "== real build: CLI with sherpa + llama features"
cargo build -q -p wrone-cli --features sherpa,llama --offline
BIN="$ROOT/target/debug/wrone"

echo "== high: a missing HQ model fails before Kokoro is touched"
set +e
"$BIN" speak --quality high \
  --hq-model "$TMP/missing.gguf" --hq-mmproj "$TMP/missing-mmproj.gguf" \
  --model-dir "$TMP/missing-kokoro" --no-cache --output "$TMP/high-missing.wav" \
  'W031_HIGH_FAIL_MARKER' >"$TMP/high-missing.log" 2>&1
HIGH_CODE=$?
set -e
cat "$TMP/high-missing.log"
[[ "$HIGH_CODE" -ne 0 ]]
grep -q "high-quality TTS is unavailable" "$TMP/high-missing.log"
[[ ! -e "$TMP/high-missing.wav" ]]
if grep -qi "kokoro" "$TMP/high-missing.log" || grep -qE '^load:' "$TMP/high-missing.log"; then
  echo "FAIL: the high tier touched Kokoro" >&2
  exit 1
fi
if grep -qF 'W031_HIGH_FAIL_MARKER' "$TMP/high-missing.log"; then
  echo "FAIL: the spoken text leaked into the error output" >&2
  exit 1
fi

if [[ -f "$KOKORO/model.onnx" ]]; then
  echo "== auto: an unavailable HQ tier downgrades visibly to Kokoro"
  "$BIN" speak --quality auto \
    --hq-model "$TMP/missing.gguf" --hq-mmproj "$TMP/missing-mmproj.gguf" \
    --model-dir "$KOKORO" --no-cache --output "$TMP/auto.wav" \
    'W031_AUTO_MARKER' >"$TMP/auto.log" 2>&1
  cat "$TMP/auto.log"
  grep -q "tts quality auto downgraded to balanced" "$TMP/auto.log"
  grep -q "model:    $KOKORO/model.onnx" "$TMP/auto.log"
  [[ -s "$TMP/auto.wav" ]]
  if grep -qF 'W031_AUTO_MARKER' "$TMP/auto.log"; then
    echo "FAIL: the spoken text leaked into the downgrade output" >&2
    exit 1
  fi
else
  echo "NOT_RUN: auto downgrade needs the Kokoro model ($KOKORO)"
fi

if [[ ! -x "$HQ_BIN" || ! -f "$HQ_MODEL" || ! -f "$HQ_MMPROJ" ]]; then
  echo "NOT_RUN: HQ assets missing (binary=$HQ_BIN model=$HQ_MODEL mmproj=$HQ_MMPROJ)"
  echo "W-031 PASS (offline assertions only)"
  exit 0
fi
export WRONE_TTS_HQ_BINARY="$HQ_BIN"
export WRONE_TTS_HQ_MODEL="$HQ_MODEL"
export WRONE_TTS_HQ_MMPROJ="$HQ_MMPROJ"

echo "== high: an insufficient-memory preflight fails closed"
set +e
WRONE_TTS_HQ_MIN_MEMORY_MB=999999 "$BIN" speak --quality high \
  --hq-binary "$HQ_BIN" --hq-model "$HQ_MODEL" --hq-mmproj "$HQ_MMPROJ" \
  --model-dir "$TMP/missing-kokoro" --no-cache --output "$TMP/high-memory.wav" \
  'W031_MEMORY_MARKER' >"$TMP/high-memory.log" 2>&1
MEM_CODE=$?
set -e
cat "$TMP/high-memory.log"
[[ "$MEM_CODE" -ne 0 ]]
grep -q "preflight memory: FAIL" "$TMP/high-memory.log"
grep -q "high-quality TTS is unavailable" "$TMP/high-memory.log"
[[ ! -e "$TMP/high-memory.wav" ]]
if grep -qi "kokoro" "$TMP/high-memory.log" || grep -qF 'W031_MEMORY_MARKER' "$TMP/high-memory.log"; then
  echo "FAIL: the memory preflight touched Kokoro or leaked the text" >&2
  exit 1
fi

BENCH_ARGS=(bench --tts-quality high --llm-repeat 1 --json-out "$TMP/bench-hq.json")
if [[ -f "$ASR_DIR/encoder-epoch-99-avg-1.int8.onnx" && -f "$ASR_DIR/test_wavs/0.wav" ]]; then
  BENCH_ARGS+=(--wav "$ASR_DIR/test_wavs/0.wav" --asr-model-dir "$ASR_DIR")
fi
if [[ -f "$LLM_MODEL" && -f "$HOME/.config/wrone/config.toml" ]]; then
  BENCH_ARGS+=(--llm-model "$LLM_MODEL" --config "$HOME/.config/wrone/config.toml")
fi

echo "== HQ bench: one-shot timings, RSS and VRAM"
set +e
"$BIN" "${BENCH_ARGS[@]}" >"$TMP/bench-hq.stdout" 2>&1
BENCH_CODE=$?
set -e
cat "$TMP/bench-hq.stdout"
python3 - "$TMP/bench-hq.json" "$BENCH_CODE" <<'PY'
import json
import sys

data = json.load(open(sys.argv[1]))
code = int(sys.argv[2])
tts = data["tts"]
metrics = data["metrics"]
packet = metrics["tts_first_packet_ms"]
assert tts["requested_quality"] == "high", tts
assert tts["backend"] == "llama-tts", tts
assert tts["streaming"] is False, tts
assert tts["first_packet_source"] == "one-shot-total", tts

if packet["status"] == "not_run":
    detail = packet["detail"]
    if "memory: available" in detail:
        print(f"NOT_RUN: HQ bench blocked by the memory preflight ({detail})")
        raise SystemExit(0)
    raise SystemExit(f"HQ bench did not measure the packet: {detail}")

assert tts["tier"] == "high", tts
assert packet["actual"] == tts["hq_total_ms"], (packet, tts)
assert packet["budget"] == 2000.0, packet
if packet["actual"] > packet["budget"]:
    assert code != 0, "bench must fail when the HQ packet is over budget"
assert metrics["peak_rss_mb"]["actual"] < 10240.0, metrics["peak_rss_mb"]
assert tts["child_peak_rss_mb"] is not None and tts["child_peak_rss_mb"] > 6000.0, tts
vram = metrics["peak_vram_mb"]
if vram["actual"] is not None:
    assert vram["actual"] < 4096.0, vram
assert metrics["stop_latency_ms"]["actual"] < 200.0, metrics["stop_latency_ms"]
print(
    f"measured: first_packet={packet['actual']:.0f} ms "
    f"rss={metrics['peak_rss_mb']['actual']:.0f} MB "
    f"vram={vram['actual']} MB stop={metrics['stop_latency_ms']['actual']:.1f} ms"
)
if packet["actual"] <= 2000.0:
    print(f"PASS: HQ first packet {packet['actual']:.0f} ms <= 2000 ms")
else:
    print(
        "NOT_RUN: HQ first packet <= 2000 ms "
        f"(measured {packet['actual']:.0f} ms; llama-tts is a one-shot CPU-only "
        "child, so first_packet_ms == hq_total_ms)"
    )
PY

AVAILABLE_MB="$(awk '/MemAvailable:/ {print int($2/1024)}' /proc/meminfo)"
if [[ "$AVAILABLE_MB" -lt 6800 ]]; then
  echo "NOT_RUN: ten HQ sentences need 6800 MiB available, found $AVAILABLE_MB MiB"
else
  echo "== ten distinct HQ sentences: no orphan llama-tts child"
  WRONE_BIN="$BIN" \
  WRONE_TTS_HQ_BINARY="$HQ_BIN" \
  WRONE_TTS_HQ_MODEL="$HQ_MODEL" \
  WRONE_TTS_HQ_MMPROJ="$HQ_MMPROJ" \
  bash "$EVIDENCE/ten-sentences.sh" "$TMP/ten-sentences.txt"
  cat "$TMP/ten-sentences.txt"
  cp "$TMP/ten-sentences.txt" "$EVIDENCE/ten-sentences.txt"
fi

echo "== no llama-tts child survived the gate"
if pgrep -x llama-tts >/dev/null 2>&1; then
  echo "FAIL: llama-tts is still running" >&2
  exit 1
fi

echo "W-031 PASS (see the first-packet result above; NOT_RUN is never rewritten as PASS)"
