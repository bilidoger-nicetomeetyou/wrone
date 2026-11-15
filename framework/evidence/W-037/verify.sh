#!/usr/bin/env bash
# W-037 acceptance gate: tray speech actions no longer expose an entry that
# always fails, and every failure is visible to the user.
#
# The physical tray click, the real desktop notification bubble and audible
# playback are NOT_RUN: wrone-vm has no graphical login and no notification
# daemon. The committed VM logs and the unit tests are the measurable part.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"

EVIDENCE="framework/evidence/W-037"
PACKAGE="dist/wrone_0.2.0-preview.2-w024-local3_amd64.deb"
EXPECTED_PACKAGE_SHA="71ffd8741c2029563b92a7acdfb03de706813acbc78d3e424b6833dbfd9c2fb4"
EXPECTED_VERSION="0.2.0-preview.2-w024-local3"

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

check_absent() {
  local path="$1" marker="$2"
  if grep -Fq -- "$marker" "$path"; then
    echo "FAIL forbidden marker present in $path: $marker"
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
  [[ "$version" == "$EXPECTED_VERSION" ]] || { echo "FAIL unexpected version"; fail=1; }
fi

echo "== source contract =="
# No clickable-but-always-failing selection entry anywhere in the tray.
if grep -rn "Read selection aloud\|SpeakSelection" crates/wrone-ui/src/tray; then
  echo "FAIL obsolete selection tray action still present"
  fail=1
fi
check_marker crates/wrone-ui/src/tray/menu.rs "SpeakLastTranscript"
check_marker crates/wrone-ui/src/tray/menu.rs "Read latest transcript"
check_marker crates/wrone-ui/src/tray/menu.rs "SpeakSource::LastTranscript"
# The daemon still rejects third-party selection requests explicitly and does
# not pretend to support them.
check_marker crates/wrone-core/src/daemon.rs "selection capture is not supported"
check_marker crates/wrone-core/src/daemon.rs "explicit speak requests require non-empty text"
# Failure feedback goes through a notification, not only the log.
check_marker crates/wrone-ui/src/tray/service.rs "notify_user(action_failure_message(action, true))"
check_marker crates/wrone-ui/src/tray/service.rs "No committed transcript is available yet."
# Privacy: the last transcript is kept in memory only, independent of history.
check_marker crates/wrone-core/src/pipeline.rs "last_transcript: Mutex<Option<String>>"
check_marker crates/wrone-core/src/pipeline.rs "is never logged and is dropped on restart"
check_absent crates/wrone-core/src/pipeline.rs "tracing::info!(text"

echo "== evidence files =="
for name in \
  00-artifact.log 01-fake-daemon-failure.log 02-live-mock-accept.log; do
  check_file "$EVIDENCE/logs/$name"
done

echo "== fake daemon: rejection is visible, success is silent =="
check_marker "$EVIDENCE/logs/01-fake-daemon-failure.log" 'tray action rejected action="Read latest transcript" code="ipc"'
check_marker "$EVIDENCE/logs/01-fake-daemon-failure.log" "Wrone No committed transcript is available yet. Finish a dictation, then try again."
check_marker "$EVIDENCE/logs/01-fake-daemon-failure.log" 'tray action accepted action="Stop speaking"'
check_marker "$EVIDENCE/logs/01-fake-daemon-failure.log" 'tray quit requested'
# Exactly one failure notification: the accepted Stop speaking must not add one.
[[ "$(grep -c '^Wrone ' "$EVIDENCE/logs/01-fake-daemon-failure.log")" -eq 1 ]] || {
  echo "FAIL fake-daemon run must emit exactly one notification"
  fail=1
}

echo "== live mock daemon: pre-transcript rejected, post-transcript accepted =="
check_marker "$EVIDENCE/logs/02-live-mock-accept.log" "notify_before=1"
check_marker "$EVIDENCE/logs/02-live-mock-accept.log" "notify_after=1"
check_marker "$EVIDENCE/logs/02-live-mock-accept.log" "event final_text text_len=4"
check_marker "$EVIDENCE/logs/02-live-mock-accept.log" 'tray action rejected action="Read latest transcript" code="ipc"'
check_marker "$EVIDENCE/logs/02-live-mock-accept.log" 'tray action accepted action="Read latest transcript"'
check_marker "$EVIDENCE/logs/02-live-mock-accept.log" 'tray action accepted action="Stop speaking"'
check_marker "$EVIDENCE/logs/02-live-mock-accept.log" 'tray quit requested'
# The live transcript must never appear in the logs (F-03).
if grep -Eiq 'final_text.*(你好|世界)' "$EVIDENCE/logs/02-live-mock-accept.log"; then
  echo "FAIL transcript content leaked into the live log"
  fail=1
fi

echo "== artifact log =="
check_marker "$EVIDENCE/logs/00-artifact.log" "wrone $EXPECTED_VERSION install ok installed"
check_marker "$EVIDENCE/logs/00-artifact.log" "/usr/bin/wrone-tray"

echo "== unit tests =="
cargo test -p wrone-ui --lib tray
cargo test -p wrone-core speak_without_data_returns_explicit_errors
cargo test -p wrone-core apply_config_disabling_retention_clears_history_and_stops_recording
cargo test -p wrone-core driver_commits_the_rewritten_transcript

# Honest boundaries. These are not PASS and must stay visible to the gate.
echo "NOT_RUN: audible TTS playback of a tray action (wrone-vm has no audio sink and no graphical login)"
echo "NOT_RUN: physical tray icon click and real desktop notification bubble (notify-send is stubbed in the VM)"
echo "NOT_RUN: assertion 1 as originally written (speak selected text); selection capture was removed by the documented product decision because GNOME Wayland has no reliable offline selection source"

if [[ "$fail" -ne 0 ]]; then
  echo "W-037 evidence verification FAILED"
  exit 1
fi
echo "W-037 automated evidence verification PASSED (bounded assertions only)"
