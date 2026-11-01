#!/usr/bin/env bash
# W-006 acceptance gate: capture, VAD, device diagnostics, duration limits.
#
# Real microphone capture runs only when `pw-record` is available; the result
# is summarised in the log and the recorded audio is deleted immediately
# (F-03: no retained audio).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN=stable

echo "== unit + integration tests =="
cargo test -p wrone-audio --offline
cargo clippy -p wrone-audio --all-targets --offline -- -D warnings

echo "== CLI surface =="
cargo run -q -p wrone-cli --offline -- record --help

TMP="$(mktemp -d /tmp/opencode/wrone-w006.XXXXXX)"
cleanup() {
  rm -rf "$TMP"
  # Never leave a capture child behind, even if the gate fails early.
  pkill -f 'pw-record --rate 16000' 2>/dev/null || true
}
trap cleanup EXIT

echo "== unknown device is rejected before capture =="
set +e
OUT="$(cargo run -q -p wrone-cli --offline -- record \
  --wav "$TMP/bogus.wav" --seconds 1 --device definitely-not-a-device 2>&1)"
CODE=$?
set -e
echo "$OUT"
[[ "$CODE" -ne 0 ]]
grep -q "definitely-not-a-device" <<<"$OUT"
[[ ! -e "$TMP/bogus.wav" ]]

if ! command -v pw-record >/dev/null 2>&1; then
  echo "NOT_RUN: pw-record is unavailable on this host"
  echo "W-006 PASS (offline assertions only)"
  exit 0
fi

echo "== real capture produces a 16 kHz mono WAV =="
cargo run -q -p wrone-cli --offline -- record --wav "$TMP/live.wav" --seconds 1
python3 - "$TMP/live.wav" <<'PY'
import sys, wave
path = sys.argv[1]
with wave.open(path) as f:
    assert f.getnchannels() == 1, f.getnchannels()
    assert f.getsampwidth() == 2, f.getsampwidth()
    assert f.getframerate() == 16000, f.getframerate()
    frames = f.getnframes()
    duration_ms = frames * 1000 / f.getframerate()
assert abs(duration_ms - 1000) < 50, duration_ms
print(f"wav: 16 kHz mono s16 frames={frames} duration_ms={duration_ms:.1f}")
PY

echo "== capture child is reaped =="
if pgrep -f 'pw-record --rate 16000' >/dev/null 2>&1; then
  echo "FAIL: pw-record still running" >&2
  exit 1
fi

echo "W-006 PASS"
