#!/usr/bin/env bash
# Shared helpers for the W-025 VM harness.
# All scripts run as the `ubuntu` user with XDG_RUNTIME_DIR=/run/user/1000.

export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/1000}"
OUT="${W025_OUT:-/tmp/w025/run}"
mkdir -p "$OUT"

PASS=0
FAIL=0
NOT_RUN=0

start_log() {
  LOG="$OUT/$1.log"
  : >"$LOG"
  exec > >(tee -a "$LOG") 2>&1
}

ok() {
  PASS=$((PASS + 1))
  echo "PASS $*"
}

bad() {
  FAIL=$((FAIL + 1))
  echo "FAIL $*"
}

notrun() {
  NOT_RUN=$((NOT_RUN + 1))
  echo "NOT_RUN $*"
}

info() {
  echo "$*"
}

summary() {
  echo "RESULT PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
}

main_pid() {
  systemctl --user show -p MainPID --value "$1" 2>/dev/null || true
}

proc_count() {
  local pattern="$1"
  # pgrep -c prints 0 and exits 1 when nothing matches; keep the printed 0.
  pgrep -c -f "$pattern" 2>/dev/null || true
}

wait_active() {
  local unit="$1" i
  for i in $(seq 1 1200); do
    if systemctl --user is-active --quiet "$unit"; then
      return 0
    fi
    sleep 0.1
  done
  return 1
}

wait_socket() {
  local i
  for i in $(seq 1 1200); do
    [[ -S /run/user/1000/wrone/daemon.sock ]] && return 0
    sleep 0.1
  done
  return 1
}

wait_status() {
  local i
  for i in $(seq 1 1200); do
    /usr/bin/wrone status >/dev/null 2>&1 && return 0
    sleep 0.1
  done
  return 1
}

file_mode() {
  stat -c '%a' "$1" 2>/dev/null || echo missing
}
