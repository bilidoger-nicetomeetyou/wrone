#!/usr/bin/env bash
# W-005 live switch evidence (opt-in; restarts nothing, restores the previous
# input method on exit). Requires the component installed by install-ime.sh.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
STAMP="$(date +%Y%m%d-%H%M%S)"
LOG="framework/evidence/W-005/live-switch-$STAMP.log"
exec > >(tee "$LOG") 2>&1

ADDR="${IBUS_ADDRESS:-$(grep -h '^IBUS_ADDRESS=' "$HOME"/.config/ibus/bus/* 2>/dev/null | tail -1 | cut -d= -f2- || true)}"
export IBUS_ADDRESS="$ADDR"
ORIGINAL="$(ibus engine)"
NEW_PID=""

restore() {
  if [[ -n "$ORIGINAL" ]]; then
    echo "restoring input method: $ORIGINAL"
    ibus engine "$ORIGINAL" >/dev/null 2>&1 || true
  fi
  if [[ -n "$NEW_PID" ]]; then
    kill "$NEW_PID" 2>/dev/null || true
  fi
}
trap restore EXIT

echo "date: $(date -Is)"
echo "IBUS_ADDRESS=$ADDR"
echo "original engine: $ORIGINAL"
echo "--- component listed"
ibus list-engine | grep -E '(^| )wrone( |$)' || {
  echo "wrone is not registered; run packaging/install-ime.sh --systemd-dropin" >&2
  exit 1
}

echo "--- switch to wrone"
timeout 15 ibus engine wrone
sleep 1
CURRENT="$(ibus engine)"
echo "current engine: $CURRENT"
[[ "$CURRENT" == "wrone" ]]

echo "--- engine process"
NEW_PID="$(pgrep -x wrone-ibus | head -1 || true)"
echo "wrone-ibus pid: ${NEW_PID:-<none>}"
[[ -n "$NEW_PID" ]]

echo "--- engine object on the private bus"
gdbus introspect --address "$ADDR" --dest org.freedesktop.IBus.wrone \
  --object-path /org/freedesktop/IBus/Engine/wrone | \
  grep -E "interface org.freedesktop.IBus.Engine|ProcessKeyEvent|SetSurroundingText"

echo "--- switch back happens in the exit trap"
echo "W-005 live switch: PASS"
