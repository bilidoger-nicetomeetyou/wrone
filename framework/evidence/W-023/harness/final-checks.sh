#!/usr/bin/env bash
# W-023 final in-guest sequence: calibrate, stress controls, negative controls,
# engine switch, exclusion smokes, pw-record checks. Run with A(text)+B(password)
# open after the anchored stress matrix has finished.
#
# Each step appends to the shared logs; the script stops on the first failure so
# a partial run can never be mistaken for a completed one.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
source "$ROOT/session-env.sh"
cd "$ROOT"

E="${WRONE_EVIDENCE:-$HOME/wrone-evidence}"
L="$E/logs"
CLIP="$HOME/wrone-assets/media/speech.wav"
SINK="wrone-vm-sink"

state() {
  wrone status 2>/dev/null | awk -F': ' '/^state:/ {print $2; exit}'
}

step() {
  echo
  echo "===== $* ====="
}

app_running() {
  local name="$1"
  local p cmd
  for p in $(pgrep -x python3); do
    cmd="$(tr '\0' ' ' </proc/"$p"/cmdline 2>/dev/null || true)"
    case "$cmd" in
      *"guest/app.py --name $name"*) return 0 ;;
    esac
  done
  return 1
}

ensure_app() {
  local name="$1" kind="$2"
  if ! app_running "$name"; then
    setsid nohup python3 "$ROOT/app.py" --name "$name" --type "$kind" \
      >"$L/app-$name.log" 2>&1 </dev/null &
    sleep 2
  fi
}

wait_idle() {
  local deadline=$((SECONDS + 20))
  while (( SECONDS < deadline )); do
    [[ "$(state)" == "Idle" ]] && return 0
    sleep 0.5
  done
  return 1
}

step "wait for the daemon to settle after the stress matrix"
wait_idle || { echo "FAIL daemon is not Idle before final checks"; exit 1; }

step "calibration control (20 sessions, no switch)"
ensure_app A text
ensure_app B password
python3 - <<'PY'
import wrone_harness as h
from stress import focus_window

focus_window("A")
focus_window("B")
print("active window before control:", h.active_window())
PY
python3 stress.py control --clip "$CLIP" --sink "$SINK" \
  --out "$L/controls.jsonl" --iterations 20

step "negative controls (10 no-focus + 10 ibus-daemon timeout)"
python3 stress.py negative --clip "$CLIP" --sink "$SINK" \
  --no-focus 10 --timeout 10 --commit-latency-ms 722 \
  --out "$L/negative.jsonl"
wait_idle || { echo "FAIL daemon did not return to Idle after negative controls"; exit 1; }

step "engine switch during dictation"
bash "$ROOT/engine-switch-check.sh"
wait_idle || true

step "smoke: core (ASCII / Escape / silence / focus-out / password refocus)"
python3 smoke.py --phase core

step "smoke: pin (A+P)"
ensure_app P pin
python3 smoke.py --phase pin
python3 - <<'PY'
from stress import focus_window

focus_window("A")
PY
pkill -f "guest/app.py --name P" 2>/dev/null || true
sleep 1

step "smoke: terminal (A+T)"
if ! app_running T; then
  setsid nohup python3 "$ROOT/app.py" --name T --type terminal \
    >"$L/app-T.log" 2>&1 </dev/null &
  sleep 2
fi
python3 smoke.py --phase terminal
pkill -f "guest/app.py --name T" 2>/dev/null || true
sleep 1

step "pw-record process checks (A+B)"
python3 - <<'PY'
from stress import focus_window

focus_window("A")
focus_window("B")
PY
bash "$ROOT/pw-record-check.sh"
wait_idle || true

echo
echo "final-checks: DONE"
