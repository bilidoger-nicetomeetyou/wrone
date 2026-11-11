#!/usr/bin/env bash
# W-023: prove the capture subprocess is started and stopped correctly.
#
# Runs against the instrumented windows A (text) and B (password). Checks:
#   1. idle: no pw-record
#   2. focus A + speech: pw-record runs while Listening
#   3. silence timeout: pw-record is gone again
#   4. focus B (password): no pw-record is ever started
#
# Output: $WRONE_EVIDENCE/logs/pw-record-checks.txt
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
source "$ROOT/session-env.sh"

E="${WRONE_EVIDENCE:-$HOME/wrone-evidence}"
L="$E/logs"
mkdir -p "$L"
OUT="$L/pw-record-checks.txt"
: >"$OUT"

state() {
  wrone status 2>/dev/null | awk -F': ' '/^state:/ {print $2; exit}'
}

record() {
  local label="$1" expected="$2" actual="$3" verdict="$4"
  printf '%-34s expected=%-8s actual=%-8s %s\n' "$label" "$expected" "$actual" "$verdict" | tee -a "$OUT"
}

capture() {
  if pgrep -x pw-record >/dev/null 2>&1; then
    pgrep -a pw-record >>"$OUT"
    echo running
  else
    echo stopped
  fi
}

cd "$ROOT"
python3 - <<'PY' | tee -a "$OUT"
import wrone_harness as h
from stress import focus_window

# Leave B first so focusing A is a real focus transition.
focus_window("B")
print("focus B before start:", h.active_window())
PY

idle_now="$(capture)"
record "idle before dictation" "stopped" "$idle_now" "$([[ $idle_now == stopped ]] && echo PASS || echo FAIL)"

python3 - <<'PY'
import time
import wrone_harness as h
from stress import focus_window

focus_window("A")
time.sleep(1.0)
print("state after focus A:", end=" ")
PY
sleep 1
during="$(capture)"
state_during="$(state)"
record "listening capture process" "running" "$during" "$([[ $during == running ]] && echo PASS || echo FAIL)"
record "state during speech" "Listening" "$state_during" "$([[ $state_during == Listening ]] && echo PASS || echo FAIL)"

pw-play --volume 1.0 --target wrone-vm-sink "$HOME/wrone-assets/media/speech.wav"
# 5.1 s clip + 3 s silence timeout + settle margin.
sleep 9
after_silence="$(capture)"
state_after="$(state)"
record "after silence capture process" "stopped" "$after_silence" "$([[ $after_silence == stopped ]] && echo PASS || echo FAIL)"
record "state after silence" "Idle" "$state_after" "$([[ $state_after == Idle ]] && echo PASS || echo FAIL)"

python3 - <<'PY' | tee -a "$OUT"
import wrone_harness as h
from stress import focus_window

print("focus B (password):", focus_window("B"), h.active_window())
PY
sleep 0.5
pw-play --volume 1.0 --target wrone-vm-sink "$HOME/wrone-assets/media/speech.wav"
sleep 1.5
excluded="$(capture)"
state_excluded="$(state)"
record "password capture process" "stopped" "$excluded" "$([[ $excluded == stopped ]] && echo PASS || echo FAIL)"
record "state while password focused" "Idle" "$state_excluded" "$([[ $state_excluded == Idle ]] && echo PASS || echo FAIL)"

python3 - <<'PY' | tee -a "$OUT"
import wrone_harness as h
from stress import focus_window

focus_window("A")
h.send_key("Escape")
PY
sleep 1

if grep -q 'FAIL' "$OUT"; then
  echo "pw-record-checks: FAIL"
  exit 1
fi
echo "pw-record-checks: PASS"
