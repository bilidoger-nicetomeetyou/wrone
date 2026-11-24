#!/bin/bash
# ADR-017 accelerated GA soak supervisor.
#
# Survives tmux/OpenCode session loss and host reboots: cron invokes this every
# minute, flock keeps a single run, and an interrupted run (reboot, poweroff)
# is archived and restarted from scratch. A completed artifact is validated
# before `done` is written; `failed` stops the retry loop for human review.
set -u

ROOT=/home/user/.local/share/opencode/worktree/4d7d0f/release-w-032-ga
STATE=/home/user/.local/state/wrone-soak-accel
OUT="$ROOT/framework/evidence/W-028/soak-accel"
CHECK="$ROOT/framework/evidence/W-028/check_soak.py"
WALL="$ROOT/framework/evidence/W-028/check_wallclock.py"
LOG="$STATE/cron.log"

mkdir -p "$STATE" "$OUT/attempts"
exec 9>"$STATE/lock"
flock -n 9 || exit 0

if [[ -e "$STATE/done" || -e "$STATE/failed" ]]; then
  exit 0
fi

latest_json() {
  find "$OUT" -maxdepth 1 -name 'soak-*.json' -print 2>/dev/null | sort | tail -1
}

validate() {
  local json="$1" log
  log="$OUT/logs/$(basename "${json%.json}").daemon.log"
  python3 "$CHECK" --min-duration 7200 --min-cycles 24770 "$json" \
    && python3 "$WALL" --json "$json" --daemon-log "$log"
}

# A previous attempt already finished (e.g. the wrapper was killed after the
# soak ended). Validate it instead of throwing it away.
JSON="$(latest_json)"
if [[ -n "$JSON" ]]; then
  if validate "$JSON"; then
    touch "$STATE/done"
    echo "=== validated existing artifact $(date -Is) ===" >>"$LOG"
    exit 0
  fi
  touch "$STATE/failed"
  echo "=== existing artifact failed validation $(date -Is) ===" >>"$LOG"
  exit 1
fi

# Archive logs from an interrupted run. They are evidence of the interruption,
# never spliced into the next run.
if compgen -G "$OUT/logs/*.log" >/dev/null; then
  stamp="$(basename "$(ls "$OUT"/logs/*.log | head -1)" .log | sed 's/^soak-//')"
  mkdir -p "$OUT/attempts/$stamp"
  mv "$OUT"/logs/* "$OUT/attempts/$stamp"/
  rmdir "$OUT/logs" 2>/dev/null || true
fi

echo "=== start $(date -Is) boot=$(cat /proc/sys/kernel/random/boot_id) ===" >>"$LOG"
cd "$ROOT" || exit 1
export RUSTUP_TOOLCHAIN=stable
export CARGO_NET_OFFLINE=true
export XDG_RUNTIME_DIR=/run/user/1001
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus

bash scripts/soak.sh --duration 2h --interval 30 --warmup 5m --cycle-gap 0 \
  --out-dir framework/evidence/W-028/soak-accel >>"$LOG" 2>&1
RC=$?
echo "=== exit $RC $(date -Is) ===" >>"$LOG"

if [[ "$RC" -ne 0 ]]; then
  touch "$STATE/failed"
  exit "$RC"
fi
JSON="$(latest_json)"
if [[ -n "$JSON" ]] && validate "$JSON"; then
  touch "$STATE/done"
  echo "=== PASS $(date -Is) artifact=$JSON ===" >>"$LOG"
  exit 0
fi
touch "$STATE/failed"
echo "=== validation failed $(date -Is) ===" >>"$LOG"
exit 1
