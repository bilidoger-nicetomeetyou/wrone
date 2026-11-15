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
MEDIA_PACKAGE="dist/wrone_0.2.0-preview.2-w024-local3_amd64.deb"
EXPECTED_MEDIA_SHA="71ffd8741c2029563b92a7acdfb03de706813acbc78d3e424b6833dbfd9c2fb4"
MEDIA_VERSION="0.2.0-preview.2-w024-local3"
LOG_PACKAGE="dist/wrone_0.2.0-preview.2-w024-local_amd64.deb"
EXPECTED_LOG_SHA="664a2a26603a3f58fd47f6f1a92d43a258001c232994cb9bc247394f07523e9b"
RELEASE_PACKAGE="dist/wrone_0.2.0-preview.2_amd64.deb"
EXPECTED_RELEASE_SHA="cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350"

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

echo "== media artifact identity (2026-11-14 capture) =="
if [[ ! -f "$MEDIA_PACKAGE" ]]; then
  echo "FAIL missing $MEDIA_PACKAGE"
  fail=1
else
  actual="$(sha256sum "$MEDIA_PACKAGE" | awk '{print $1}')"
  echo "$MEDIA_PACKAGE sha256=$actual"
  [[ "$actual" == "$EXPECTED_MEDIA_SHA" ]] || { echo "FAIL media package hash mismatch"; fail=1; }
  version="$(dpkg-deb -f "$MEDIA_PACKAGE" Version)"
  echo "media package version=$version"
  [[ "$version" == "$MEDIA_VERSION" ]] || { echo "FAIL unexpected media package version"; fail=1; }
fi

echo "== a11y/AT-SPI log artifact identity (2026-11-10 capture) =="
if [[ ! -f "$LOG_PACKAGE" ]]; then
  echo "FAIL missing $LOG_PACKAGE"
  fail=1
else
  actual="$(sha256sum "$LOG_PACKAGE" | awk '{print $1}')"
  echo "$LOG_PACKAGE sha256=$actual"
  [[ "$actual" == "$EXPECTED_LOG_SHA" ]] || { echo "FAIL a11y package hash mismatch"; fail=1; }
  version="$(dpkg-deb -f "$LOG_PACKAGE" Version)"
  echo "a11y package version=$version"
  [[ "$version" == "0.2.0-preview.2" ]] || { echo "FAIL unexpected a11y package version"; fail=1; }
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

echo "== 2026-11-14 screenshots and recordings =="
MEDIA="$EVIDENCE/media/2026-11-14"
for name in light dark scale2 dark2 error; do
  check_file "$MEDIA/$name.webm"
  check_file "$MEDIA/$name.png"
done
check_file "$MEDIA/summary.txt"
check_marker "$MEDIA/summary.txt" "case=light geometry=1920x1080 theme=light requested_scale=1"
check_marker "$MEDIA/summary.txt" "case=dark geometry=1920x1080 theme=dark requested_scale=1"
check_marker "$MEDIA/summary.txt" "case=scale2 geometry=2880x1800 theme=light requested_scale=2"
check_marker "$MEDIA/summary.txt" "case=dark2 geometry=2880x1800 theme=dark requested_scale=2"
check_marker "$MEDIA/summary.txt" "case=error geometry=1920x1080 theme=light requested_scale=1"
check_marker "$MEDIA/summary.txt" "display_before=scale=1"
python3 - "$MEDIA" <<'PY'
import struct
import sys
from pathlib import Path

root = Path(sys.argv[1])
expected = {
    "light": (1920, 1080),
    "dark": (1920, 1080),
    "error": (1920, 1080),
    "scale2": (2880, 1800),
    "dark2": (2880, 1800),
}
for name, (width, height) in expected.items():
    data = (root / f"{name}.png").read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", name
    got = struct.unpack(">II", data[16:24])
    assert got == (width, height), (name, got)
    assert len(data) > 20_000, (name, len(data))
    assert (root / f"{name}.webm").stat().st_size > 10_000, name
print("PASS 5 PNG frames at native compositor resolution and 5 non-empty recordings")
PY
# The two scaled captures must show a real compositor scale change, not GDK_SCALE.
[[ "$(grep -c 'display_after=scale=2' "$MEDIA/summary.txt")" -eq 2 ]] || {
  echo "FAIL 200% captures did not apply a real DisplayConfig scale"
  fail=1
}
[[ "$(grep -c 'settings_alive=yes' "$MEDIA/summary.txt")" -eq 5 ]] || {
  echo "FAIL a settings process died during capture"
  fail=1
}
[[ "$(grep -c 'screencast=(true' "$MEDIA/summary.txt")" -eq 5 ]] || {
  echo "FAIL a screencast did not start"
  fail=1
}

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
check_marker "$EVIDENCE/logs/06-tray-actions.log" 'tray quit requested'
check_marker "$EVIDENCE/logs/06-tray-settings-process.log" "/usr/bin/wrone-settings --config"
# Historical defect record: the 2026-11-10 log shows the old selection item
# was always rejected. W-037 then removed it and replaced it with the last
# transcript action, whose acceptance is evidenced by the W-037 live run.
check_marker "$EVIDENCE/logs/06-tray-actions.log" 'tray action rejected action="Read selection aloud" code="ipc"'
check_marker "framework/evidence/W-037/logs/02-live-mock-accept.log" 'tray action accepted action="Read latest transcript"'
check_marker "framework/evidence/W-037/logs/02-live-mock-accept.log" 'tray action accepted action="Stop speaking"'
check_marker "$EVIDENCE/logs/06-tray-visible-atspi.log" "hit: ('gnome-shell', 'menu', 'Wrone', '')"
check_marker "$EVIDENCE/logs/06-tray-menu-atspi.log" "menu: 'Wrone'"
check_marker "$EVIDENCE/logs/07-tray-states.log" "PASS all seven tray states plus recovery to Idle"
check_marker "$EVIDENCE/logs/08-selection-ipc.log" "speak requires explicit text until selection capture lands (W-017)"
# ^ historical daemon behavior; W-037 now returns `unsupported` for Selection.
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
echo "NOT_RUN: tray screenshot and physical tray icon click (tray is verified through AT-SPI and DBusMenu Event injection; no compositor screenshot of the top bar)"
echo "NOT_RUN: physical Wayland login, Orca and real IBus focus acceptance (wrone-vm has no graphical login)"

if [[ "$fail" -ne 0 ]]; then
  echo "W-024 evidence verification FAILED"
  exit 1
fi
echo "W-024 automated evidence verification PASSED (bounded assertions only)"
