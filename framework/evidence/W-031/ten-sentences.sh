#!/usr/bin/env bash
# W-031: synthesize ten distinct HQ sentences and prove no child survives.
#
# Each iteration uses --no-cache so a cached WAV can never hide a cold start.
# The log records indices and timings only; the text is never written (F-03).
set -uo pipefail
umask 077

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

BIN="${WRONE_BIN:-$ROOT/target/debug/wrone}"
HQ_BIN="${WRONE_TTS_HQ_BINARY:-$HOME/llama.cpp/App/llama-tts}"
HQ_MODEL="${WRONE_TTS_HQ_MODEL:-$HOME/qttts-spike/Qwen3TTS-0.6B-Q4_K_M.gguf}"
HQ_MMPROJ="${WRONE_TTS_HQ_MMPROJ:-$HOME/qttts-spike/mmproj-0.6B-f16.gguf}"
OUT="${1:-$ROOT/framework/evidence/W-031/ten-sentences.txt}"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/wrone-hq-ten.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

: >"$OUT"

TEXTS=(
  "你好世界"
  "离线输入测试"
  "今天下午三点开会"
  "offline speech test"
  "the quick brown fox"
  "语音合成延迟"
  "local first packet"
  "请打开设置窗口"
  "quality tier high"
  "谢谢使用"
)

failures=0
total_ms=0
for index in "${!TEXTS[@]}"; do
  number=$((index + 1))
  output="$WORK/sentence-$number.wav"
  log="$WORK/sentence-$number.log"
  started="$(date +%s%N)"
  "$BIN" speak "${TEXTS[$index]}" \
    --quality high \
    --no-cache \
    --output "$output" \
    --hq-binary "$HQ_BIN" \
    --hq-model "$HQ_MODEL" \
    --hq-mmproj "$HQ_MMPROJ" \
    >"$log" 2>&1
  code=$?
  elapsed_ms=$(( ($(date +%s%N) - started) / 1000000 ))
  total_ms=$((total_ms + elapsed_ms))
  first="$(sed -n 's/^first_packet_ms: //p' "$log" | tail -1)"
  rss="$(sed -n 's/^peak_rss_kb: //p' "$log" | tail -1)"
  orphans="$(pgrep -x llama-tts 2>/dev/null | tr '\n' ',' || true)"
  wav_bytes=0
  [[ -f "$output" ]] && wav_bytes="$(stat -c %s "$output")"
  if [[ "$code" -ne 0 || -z "$first" || "$wav_bytes" -lt 1000 || -n "$orphans" ]]; then
    failures=$((failures + 1))
  fi
  printf 'sentence=%d exit=%d first_packet_ms=%s peak_rss_kb=%s wav_bytes=%s orphans=%s\n' \
    "$number" "$code" "${first:-none}" "${rss:-none}" "$wav_bytes" "${orphans:-none}" \
    >>"$OUT"
done

printf 'sentences=10 failures=%d total_ms=%d\n' "$failures" "$total_ms" >>"$OUT"
if [[ "$failures" -ne 0 ]]; then
  echo "FAIL: $failures of 10 HQ sentences failed or left a child" >&2
  exit 1
fi
echo "PASS: 10 HQ sentences, no llama-tts child survived ($OUT)"
