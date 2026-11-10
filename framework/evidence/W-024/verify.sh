#!/usr/bin/env bash
# W-024 evidence verifier.
#
# This script re-checks the artifact identity, the committed evidence markers
# and the fast UI test subset. It cannot re-create a physical GNOME session in
# this repository checkout, so the unmeasured assertions are printed as
# line-leading NOT_RUN: entries and must never be counted as PASS.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"

EVIDENCE="framework/evidence/W-024"
PACKAGE="dist/wrone_0.2.0-preview.2-w024-local_amd64.deb"
EXPECTED_PACKAGE_SHA="664a2a26603a3f58fd47f6f1a92d43a258001c232994cb9bc247394f07523e9b"
RELEASE_PACKAGE="dist/wrone_0.2.0-preview.2_amd64.deb"
EXPECTED_RELEASE_SHA="f9b6ccc38c968b5626582694086d29c8d9ddf23cc3b2fbadb057c4ef42162d9b"

fail=0
check_file() {
  local path="$1"
  if [[ ! -s "$path" ]]; then
    echo "FAIL missing evidence file: $path"
    fail=1
  fi
}

check_marker() {
  local path="$1" marker="$2"
  if ! grep -Fq -- "$marker" "$path"; then
    echo "FAIL marker not found in $path: $marker"
    fail=1
  fi
}

echo "== artifact identity =="
if [[ ! -f "$PACKAGE" ]]; then
  echo "FAIL missing $PACKAGE"
  fail=1
else
  actual="$(sha256sum "$PACKAGE" | awk '{print $1}')"
  echo "$PACKAGE sha256=$actual"
  [[ "$actual" == "$EXPECTED_PACKAGE_SHA" ]] || { echo "FAIL package hash mismatch"; fail=1; }
  version="$(dpkg-deb -f "$PACKAGE" Version)"
  echo "package version=$version"
  [[ "$version" == "0.2.0-preview.2" ]] || { echo "FAIL unexpected version"; fail=1; }
fi

echo "== distributable preview.2 unchanged =="
if [[ -f "$RELEASE_PACKAGE" ]]; then
  actual="$(sha256sum "$RELEASE_PACKAGE" | awk '{print $1}')"
  echo "$RELEASE_PACKAGE sha256=$actual"
  [[ "$actual" == "$EXPECTED_RELEASE_SHA" ]] || { echo "FAIL release artifact changed"; fail=1; }
else
  echo "NOT_RUN: dist/wrone_0.2.0-preview.2_amd64.deb is absent; release hash not rechecked"
fi

echo "== evidence files =="
for name in \
  00-deb.sha256 00-binaries.sha256 00-install.log 00-query.log 00-files.log \
  00-doctor.log 01-a11y-red.log 02-a11y-green.log 02-a11y-reopen.log \
  03-hidden-fields.log 04-readonly-before.sha 04-readonly-after.sha \
  04-readonly-save.log 05-load-error-window.log 06-tray-events.log \
  06-tray-actions.log 06-tray-visible-atspi.log 06-tray-menu-atspi.log \
  07-tray-states.log 08-selection-ipc.log 09-smoke.log 10-scale-normal.log \
  10-scale-dark.log 10-scale-scale200.log 10-scale-dark200.log \
  11-permissions-and-processes.log 12-gates.log; do
  check_file "$EVIDENCE/logs/$name"
done

echo "== acceptance markers =="
check_marker "$EVIDENCE/logs/01-a11y-red.log" "FAIL missing/unusable controls: 8"
check_marker "$EVIDENCE/logs/02-a11y-green.log" "PASS accessible controls editable and save clicked"
check_marker "$EVIDENCE/logs/02-a11y-green.log" "spin 'Sample rate (Hz)' -> 48000.0"
check_marker "$EVIDENCE/logs/02-a11y-green.log" "combo 'Quality' select 3 -> True"
check_marker "$EVIDENCE/logs/02-a11y-saved-config.toml" "sample_rate = 48000"
check_marker "$EVIDENCE/logs/02-a11y-saved-config.toml" "quality = \"high\""
check_marker "$EVIDENCE/logs/02-a11y-reopen.log" "PASS reopened values match saved draft"
check_marker "$EVIDENCE/logs/03-hidden-fields.log" "llm.api_key: before='<redacted-test-key>' after='<redacted-test-key>' ok=True"
check_marker "$EVIDENCE/logs/03-hidden-fields.log" "llm.port: before=47821 after=47821 ok=True"
check_marker "$EVIDENCE/logs/03-hidden-fields.log" "llm.extra_args: before=['--threads', '2'] after=['--threads', '2'] ok=True"
check_marker "$EVIDENCE/logs/04-readonly-save.log" "Cannot save: I/O error: Permission denied (os error 13)"
if ! cmp -s "$EVIDENCE/logs/04-readonly-before.sha" "$EVIDENCE/logs/04-readonly-after.sha"; then
  echo "FAIL read-only config hash changed"
  fail=1
fi
check_marker "$EVIDENCE/logs/05-load-error-window.log" "PASS load error page readable and closable"
check_marker "$EVIDENCE/logs/06-tray-actions.log" 'tray action accepted action="Stop speaking"'
check_marker "$EVIDENCE/logs/06-tray-actions.log" 'tray action rejected action="Read selection aloud" code="ipc"'
check_marker "$EVIDENCE/logs/06-tray-visible-atspi.log" "hit: ('gnome-shell', 'menu', 'Wrone', '')"
check_marker "$EVIDENCE/logs/06-tray-menu-atspi.log" "menu: 'Wrone'"
check_marker "$EVIDENCE/logs/07-tray-states.log" "PASS all seven tray states plus recovery to Idle"
check_marker "$EVIDENCE/logs/08-selection-ipc.log" "speak requires explicit text until selection capture lands (W-017)"
check_marker "$EVIDENCE/logs/09-smoke.log" "settings window presented"
for mode in normal dark scale200 dark200; do
  check_marker "$EVIDENCE/logs/10-scale-$mode.log" "PASS all groups and key controls present"
done
check_marker "$EVIDENCE/logs/11-permissions-and-processes.log" "600 ubuntu:ubuntu /tmp/w024/a11y/config.toml"
check_marker "$EVIDENCE/logs/11-permissions-and-processes.log" "600 ubuntu:ubuntu /tmp/w024/hidden/config.toml"
check_marker "$EVIDENCE/logs/11-permissions-and-processes.log" "600 ubuntu:ubuntu /tmp/w024/ro/config.toml"
check_marker "$EVIDENCE/logs/12-gates.log" "test_exit=0"
check_marker "$EVIDENCE/logs/12-gates.log" "PASS=14 FAIL=0 NOT_RUN=0"

echo "== fast UI test subset =="
if ! RUSTUP_TOOLCHAIN="$RUSTUP_TOOLCHAIN" cargo test -p wrone-ui --lib; then
  echo "FAIL cargo test -p wrone-ui --lib"
  fail=1
fi

echo "== GUI rebuild =="
if pkg-config --exists gtk4 libadwaita-1 2>/dev/null; then
  if ! RUSTUP_TOOLCHAIN="$RUSTUP_TOOLCHAIN" cargo build -p wrone-ui --features gui --bin wrone-settings; then
    echo "FAIL wrone-settings GUI build"
    fail=1
  fi
else
  echo "NOT_RUN: GTK4/libadwaita development headers unavailable; packaged wrone-settings was not rebuilt"
fi

# Honest boundaries. These are not PASS and must stay visible to the gate.
echo "NOT_RUN: keyboard-only save in a physical session (nested RemoteDesktop key/pointer injection did not reach the unfocused window)"
echo "NOT_RUN: visual clipping / light-dark screenshots (GNOME Screenshot denied; Broadway and WebKitWebDriver timed out)"
echo "NOT_RUN: 200% scaling clip check (nested Wayland ignored GDK_SCALE; frame stayed 560x760)"
echo "NOT_RUN: physical Wayland login, Orca and real IBus focus acceptance (wrone-vm has no graphical login)"
echo "NOT_RUN: W-024 assertion 4 is partial because tray 'Read selection aloud' always fails (defect W-037)"

if [[ "$fail" -ne 0 ]]; then
  echo "W-024 evidence verification FAILED"
  exit 1
fi
echo "W-024 automated evidence verification PASSED (bounded assertions only)"
