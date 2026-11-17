#!/usr/bin/env bash
# W-025 evidence verifier.
#
# Re-checks the packaged artifact identities, the automatic VM logs, the
# 2026-11-16 physical seat0/tty2 logout/login and boot-autostart evidence, the
# system-journal redaction audit, and the missing-model regression test. Real
# IBus focus-triggered commit remains W-023 scope and stays a NOT_RUN: line.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"

EVIDENCE="framework/evidence/W-025"
PACKAGE="dist/wrone_0.2.0-preview.2-w025-local_amd64.deb"
EXPECTED_PACKAGE_SHA="64e18eee811e8ef5a1d17b1b1c0204b0383bf88be0b65138dc7901bdca5e665f"
EXPECTED_WRONE_SHA="b71479612d975daf85cb2b7659167e5e054b25e422bce3db79660318d8c96567"
RELEASE_PACKAGE="dist/wrone_0.2.0-preview.2_amd64.deb"
EXPECTED_RELEASE_SHA="cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350"
RC_PACKAGE="dist/wrone_1.0.0~rc1_amd64.deb"
EXPECTED_RC_SHA="fcad84b3254011ce4ae55788ff897309022a930be75baa179db58235270b9289"
EXPECTED_CONFIG_SHA="06d861957956fbf751b0618b604a463144be468af1111db4901ab16351eeb450"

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
    echo "FAIL unexpected marker in $path: $marker"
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
if [[ -f "$RELEASE_PACKAGE" ]]; then
  actual="$(sha256sum "$RELEASE_PACKAGE" | awk '{print $1}')"
  echo "$RELEASE_PACKAGE sha256=$actual"
  [[ "$actual" == "$EXPECTED_RELEASE_SHA" ]] || { echo "FAIL release artifact changed"; fail=1; }
else
  echo "NOT_RUN: dist/wrone_0.2.0-preview.2_amd64.deb is absent; release hash not rechecked"
fi
echo "== real 1.0.0~rc1 artifact identity =="
if [[ ! -f "$RC_PACKAGE" ]]; then
  echo "FAIL missing $RC_PACKAGE"
  fail=1
else
  actual="$(sha256sum "$RC_PACKAGE" | awk '{print $1}')"
  echo "$RC_PACKAGE sha256=$actual"
  [[ "$actual" == "$EXPECTED_RC_SHA" ]] || { echo "FAIL RC package hash mismatch"; fail=1; }
  version="$(dpkg-deb -f "$RC_PACKAGE" Version)"
  echo "RC package version=$version"
  [[ "$version" == "1.0.0~rc1" ]] || { echo "FAIL unexpected RC version"; fail=1; }
fi

echo "== evidence files =="
for name in \
  environment.log systemd.log journal-redaction.log journal-after-dictation.log \
  journal-bad-model.log dictation-ipc.log upgrade-rollback.log \
  upgrade-install.log downgrade-install.log uninstall.log reinstall.log \
  rc-package.txt rc-version.txt rc-wrone-version.log package-under-test.txt \
  uninstalled-enabled.log package.sha256 \
  package-query.log binaries.sha256 config-before.sha256 config-injected.sha256 \
  config-restored.sha256 models-file-count.txt models-targets.txt; do
  check_file "$EVIDENCE/logs/$name"
done
for stage in after-upgrade after-downgrade after-uninstall after-reinstall; do
  check_file "$EVIDENCE/logs/$stage.config.sha256"
  check_file "$EVIDENCE/logs/$stage.config-key.log"
  check_file "$EVIDENCE/logs/$stage.models.log"
done

echo "== package and binaries =="
check_marker "$EVIDENCE/logs/package.sha256" "$EXPECTED_PACKAGE_SHA"
check_marker "$EVIDENCE/logs/package-query.log" "wrone 0.2.0-preview.2 install ok installed"
check_marker "$EVIDENCE/logs/binaries.sha256" "$EXPECTED_WRONE_SHA"
check_marker "$EVIDENCE/logs/config-before.sha256" "$EXPECTED_CONFIG_SHA"
check_marker "$EVIDENCE/logs/config-restored.sha256" "$EXPECTED_CONFIG_SHA"
check_marker "$EVIDENCE/logs/models-file-count.txt" "388"
check_marker "$EVIDENCE/logs/models-targets.txt" "streaming-zipformer-bilingual-zh-en"
check_marker "$EVIDENCE/logs/models-targets.txt" "sensevoice"
check_marker "$EVIDENCE/logs/models-targets.txt" "kokoro-multi-lang"

echo "== user systemd and crash recovery =="
check_marker "$EVIDENCE/logs/environment.log" "doctor_exit=0"
check_marker "$EVIDENCE/logs/environment.log" "config_exit=0"
check_marker "$EVIDENCE/logs/systemd.log" "PASS enable --now returned success"
check_marker "$EVIDENCE/logs/systemd.log" "PASS wrone-daemon.service is-enabled"
check_marker "$EVIDENCE/logs/systemd.log" "PASS wrone-tray.service is-enabled"
check_marker "$EVIDENCE/logs/systemd.log" "PASS daemon runs as uid 1000"
check_marker "$EVIDENCE/logs/systemd.log" "PASS tray runs as uid 1000"
check_marker "$EVIDENCE/logs/systemd.log" "PASS runtime dir is 0700"
check_marker "$EVIDENCE/logs/systemd.log" "PASS socket is 0600"
check_marker "$EVIDENCE/logs/systemd.log" "PASS pid file is 0600"
check_marker "$EVIDENCE/logs/systemd.log" "PASS repeated start kept the same MainPIDs"
check_marker "$EVIDENCE/logs/systemd.log" "PASS no daemon process after stop"
check_marker "$EVIDENCE/logs/systemd.log" "PASS daemon process restarted within 5 s"
check_marker "$EVIDENCE/logs/systemd.log" "PASS wrone status answered after restart"
check_marker "$EVIDENCE/logs/systemd.log" "PASS tray restarted within 5 s"
check_marker "$EVIDENCE/logs/systemd.log" "RESULT PASS=26 FAIL=0 NOT_RUN=2"

echo "== journald redaction and recovery hint =="
check_marker "$EVIDENCE/logs/journal-redaction.log" "final_text_present=yes"
check_marker "$EVIDENCE/logs/journal-redaction.log" "journal_count[你好]=0"
check_marker "$EVIDENCE/logs/journal-redaction.log" "journal_count[你好世界]=0"
check_marker "$EVIDENCE/logs/journal-redaction.log" "journal_count[你好，世界。]=0"
check_marker "$EVIDENCE/logs/journal-redaction.log" "journal_count[w025-journal-sentinel]=0"
check_marker "$EVIDENCE/logs/journal-redaction.log" "PASS missing model is reported with its path"
check_marker "$EVIDENCE/logs/journal-redaction.log" "PASS missing-model error names the recovery command"
check_marker "$EVIDENCE/logs/journal-redaction.log" "RESULT PASS=10 FAIL=0 NOT_RUN=1"
check_marker "$EVIDENCE/logs/journal-after-dictation.log" "DEBUG daemon starting mock=true"
check_marker "$EVIDENCE/logs/journal-bad-model.log" "wrone models import"
check_absent "$EVIDENCE/logs/dictation-ipc.log" "你好世界"

echo "== physical seat0/tty2 session and autostart (2026-11-16) =="
PHYSICAL="$EVIDENCE/physical"
for name in \
  systemd.log session-before.txt session-after.txt greeter-login.log \
  journal-redaction.log journal-system.log journal-after-dictation.log \
  journal-bad-model.log dictation-ipc.log config-test.toml config-bad.toml \
  boot-autostart.log boot-autostart-1280x800.png; do
  check_file "$PHYSICAL/$name"
done
check_marker "$PHYSICAL/systemd.log" "session_id=11"
check_marker "$PHYSICAL/systemd.log" "Type=wayland"
check_marker "$PHYSICAL/systemd.log" "PASS collector sees XDG_SESSION_TYPE=wayland"
check_marker "$PHYSICAL/systemd.log" "PASS GDM greeter is active after logout"
check_marker "$PHYSICAL/systemd.log" "PASS QMP keyboard typed the greeter password"
check_marker "$PHYSICAL/systemd.log" "PASS GDM autologin created a new graphical session (6 s)"
check_marker "$PHYSICAL/systemd.log" "after login: daemon=14319 tray=14326 autostart_seconds=10"
check_marker "$PHYSICAL/systemd.log" "PASS graphical-session.target is active after login"
check_marker "$PHYSICAL/systemd.log" "PASS new daemon PID differs from the pre-logout PID"
check_marker "$PHYSICAL/systemd.log" "PASS new tray PID differs from the pre-logout PID"
check_marker "$PHYSICAL/systemd.log" "PASS exactly one daemon after login"
check_marker "$PHYSICAL/systemd.log" "PASS exactly one tray after login"
check_marker "$PHYSICAL/systemd.log" "PASS runtime dir is 0700 after login"
check_marker "$PHYSICAL/systemd.log" "PASS socket is 0600 after login"
check_marker "$PHYSICAL/systemd.log" "RESULT PASS=44 FAIL=0 NOT_RUN=1"
check_marker "$PHYSICAL/systemd.log" "NOT_RUN real IBus focus-triggered dictation commit after recovery (belongs to W-023)"
check_marker "$PHYSICAL/session-after.txt" "Id=15"
check_marker "$PHYSICAL/session-after.txt" "Type=wayland"
check_marker "$PHYSICAL/greeter-login.log" "sent ['<redacted-test-password>']"
check_absent "$PHYSICAL/greeter-login.log" "'w', 'r', 'o', 'n', 'e'"
check_marker "$PHYSICAL/boot-autostart.log" "boot_id: 5b2cc2ec-fa99-436d-94cd-c7e700eaf3b3"
check_marker "$PHYSICAL/boot-autostart.log" "wrone-daemon.service is-enabled=enabled is-active=active MainPID=6791"
check_marker "$PHYSICAL/boot-autostart.log" "wrone-tray.service is-enabled=enabled is-active=active MainPID=6792"
check_marker "$PHYSICAL/boot-autostart.log" "700 /run/user/1000/wrone"
check_marker "$PHYSICAL/boot-autostart.log" "600 /run/user/1000/wrone/daemon.sock"
check_marker "$PHYSICAL/boot-autostart.log" "state: Idle"
check_marker "$PHYSICAL/journal-redaction.log" "RESULT PASS=15 FAIL=0 NOT_RUN=0"
check_marker "$PHYSICAL/journal-redaction.log" "system_journal_count[你好]=0"
check_marker "$PHYSICAL/journal-redaction.log" "system_journal_count[你好世界]=0"
check_marker "$PHYSICAL/journal-redaction.log" "system_journal_count[你好，世界。]=0"
check_marker "$PHYSICAL/journal-redaction.log" "system_journal_count[w025-journal-sentinel]=0"
check_absent "$PHYSICAL/journal-system.log" "w025-journal-sentinel"
check_absent "$PHYSICAL/journal-system.log" "你好世界"
python3 - "$PHYSICAL" <<'PY'
import struct
import sys
from pathlib import Path

data = (Path(sys.argv[1]) / "boot-autostart-1280x800.png").read_bytes()
assert data[:8] == b"\x89PNG\r\n\x1a\n"
assert struct.unpack(">II", data[16:24]) == (1280, 800)
assert len(data) > 10_000
print("PASS boot-autostart screenshot is 1280x800")
PY

echo "== upgrade / downgrade / uninstall =="
check_marker "$EVIDENCE/logs/rc-version.txt" "1.0.0~rc1"
check_marker "$EVIDENCE/logs/package-under-test.txt" "$EXPECTED_RELEASE_SHA"
check_marker "$EVIDENCE/logs/package-under-test.txt" "Version: 0.2.0-preview.2"
check_marker "$EVIDENCE/logs/rc-package.txt" "$EXPECTED_RC_SHA"
check_marker "$EVIDENCE/logs/rc-package.txt" "Version: 1.0.0~rc1"
check_marker "$EVIDENCE/logs/rc-wrone-version.log" "wrone 1.0.0-rc.1"
check_marker "$EVIDENCE/logs/upgrade-rollback.log" "PASS base artifact is the canonical preview.2"
check_marker "$EVIDENCE/logs/upgrade-rollback.log" "PASS RC artifact metadata is 1.0.0~rc1"
check_marker "$EVIDENCE/logs/upgrade-rollback.log" "PASS RC binary reports the 1.0.0-rc.1 source version"
check_absent "$EVIDENCE/logs/upgrade-rollback.log" "build synthetic"
check_absent "$EVIDENCE/logs/upgrade-rollback.log" "rc-build.log"
check_marker "$EVIDENCE/logs/upgrade-rollback.log" "PASS upgrade version is 1.0.0~rc1"
check_marker "$EVIDENCE/logs/upgrade-rollback.log" "PASS downgrade version is 0.2.0-preview.2"
check_marker "$EVIDENCE/logs/upgrade-rollback.log" "PASS package removed"
check_marker "$EVIDENCE/logs/upgrade-rollback.log" "PASS config survived uninstall"
check_marker "$EVIDENCE/logs/upgrade-rollback.log" "PASS models survived uninstall"
for stage in after-upgrade after-downgrade after-uninstall after-reinstall; do
  check_marker "$EVIDENCE/logs/$stage.config-key.log" "sentinel_count=1"
  check_marker "$EVIDENCE/logs/$stage.models.log" "model_files=388"
done
check_marker "$EVIDENCE/logs/upgrade-rollback.log" "PASS original config bytes restored"
check_marker "$EVIDENCE/logs/upgrade-rollback.log" "RESULT PASS=27 FAIL=0 NOT_RUN=2"

echo "== missing-model regression test =="
if ! RUSTUP_TOOLCHAIN="$RUSTUP_TOOLCHAIN" cargo test -p wrone-foundation \
  error::tests::missing_model_error_names_the_recovery_commands; then
  echo "FAIL missing-model regression test"
  fail=1
fi

echo "== privacy sanity =="
if grep -RIn -- 'api_key = "w025' "$EVIDENCE/logs" >/dev/null 2>&1; then
  echo "FAIL a test API key was written to the logs"
  fail=1
fi

# Honest boundaries. These are not PASS and must stay visible to the gate.
echo "NOT_RUN: real IBus focus-triggered dictation commit after recovery (belongs to W-023)"
echo "NOT_RUN: GA 1.0.0 upgrade path (no GA artifact yet; W-032 must rerun it)"

if [[ "$fail" -ne 0 ]]; then
  echo "W-025 evidence verification FAILED"
  exit 1
fi
echo "W-025 automated evidence verification PASSED (bounded assertions only)"
