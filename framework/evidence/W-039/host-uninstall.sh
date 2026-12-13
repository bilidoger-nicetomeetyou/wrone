#!/usr/bin/env bash
# W-039 host check: remove the real user-level install and prove nothing is
# left running or registered.
#
# DESTRUCTIVE: this deletes ~/.config/wrone, ~/.cache/wrone and
# ~/.local/share/wrone (model symlinks only; targets are never followed).
# Run it only on a machine where that is intended.
#
# Output: logs/host-uninstall.log
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
LOG="$ROOT/framework/evidence/W-039/logs/host-uninstall.log"
mkdir -p "$(dirname "$LOG")"

BIN="$HOME/.local/bin"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
CACHE_HOME="${XDG_CACHE_HOME:-$HOME/.cache}"

state() {
  local label="$1"
  echo "--- $label ---"
  echo "unit enabled: $(systemctl --user is-enabled wrone-daemon.service wrone-tray.service 2>&1 | tr '\n' ' ')"
  echo "unit active:  $(systemctl --user is-active wrone-daemon.service wrone-tray.service 2>&1 | tr '\n' ' ')"
  local procs
  procs="$(pgrep -af "$BIN/wrone" 2>/dev/null || true)"
  echo "wrone processes: ${procs:-none}"
  local llama
  llama="$(pgrep -af 'llama-server' 2>/dev/null | grep -F "$DATA_HOME/wrone/models" || true)"
  echo "wrone llama-server: ${llama:-none}"
  for path in \
    "$BIN/wrone" \
    "$BIN/wrone-ibus" \
    "$BIN/wrone-tray" \
    "$DATA_HOME/ibus/component/wrone-ibus.component.xml" \
    "$DATA_HOME/wrone/install-manifest.txt" \
    "$CONFIG_HOME/systemd/user/wrone-daemon.service" \
    "$CONFIG_HOME/systemd/user/wrone-tray.service" \
    "$CONFIG_HOME/wrone" \
    "$CACHE_HOME/wrone" \
    "$DATA_HOME/wrone"; do
    if [[ -e "$path" ]]; then echo "present: $path"; else echo "absent:  $path"; fi
  done
  echo "ibus engines matching wrone: $(ibus list-engine 2>/dev/null | grep -c wrone || true)"
}

{
  echo "date: $(date -Is)"
  echo "installer manifest: $DATA_HOME/wrone/install-manifest.txt"
  echo
  state "before"
  echo
  echo "== running scripts/uninstall-user.sh --purge-data =="
  bash "$ROOT/scripts/uninstall-user.sh" --purge-data
  sleep 3
  echo
  state "after"
} 2>&1 | tee "$LOG"

echo
echo "== assertions ==" | tee -a "$LOG"
fail=0
check() {
  local name="$1"; shift
  if "$@" >/dev/null 2>&1; then
    echo "PASS: $name" | tee -a "$LOG"
  else
    echo "FAIL: $name" | tee -a "$LOG"
    fail=1
  fi
}

not_present() { [[ ! -e "$1" && ! -L "$1" ]]; }
no_wrone_process() { ! pgrep -af "$BIN/wrone" >/dev/null 2>&1; }
units_disabled() {
  ! systemctl --user is-enabled wrone-daemon.service >/dev/null 2>&1 &&
    ! systemctl --user is-enabled wrone-tray.service >/dev/null 2>&1
}
units_inactive() {
  ! systemctl --user is-active wrone-daemon.service >/dev/null 2>&1 &&
    ! systemctl --user is-active wrone-tray.service >/dev/null 2>&1
}
engine_gone() { ! ibus list-engine 2>/dev/null | grep -q wrone; }

check "no wrone process is left" no_wrone_process
check "user units are not enabled" units_disabled
check "user units are not active" units_inactive
check "binaries are gone" not_present "$BIN/wrone"
check "IBus component is gone" not_present "$DATA_HOME/ibus/component/wrone-ibus.component.xml"
check "install manifest is gone" not_present "$DATA_HOME/wrone/install-manifest.txt"
check "config is purged" not_present "$CONFIG_HOME/wrone"
check "cache is purged" not_present "$CACHE_HOME/wrone"
check "data dir is purged" not_present "$DATA_HOME/wrone"
check "IBus no longer lists the engine" engine_gone

echo
if [[ "$fail" -eq 0 ]]; then
  echo "PASS: complete uninstall" | tee -a "$LOG"
else
  echo "FAIL: uninstall left something behind" | tee -a "$LOG"
fi
exit "$fail"
