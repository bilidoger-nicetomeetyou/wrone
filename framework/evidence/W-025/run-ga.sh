#!/usr/bin/env bash
# Host-side driver for the W-025 GA upgrade/rollback/reboot/journal matrix.
#
# Runs in the test VM only. It starts from the canonical preview.2 package,
# upgrades to the final GA package, downgrades, reinstalls, uninstalls,
# reinstalls, reboots, checks autostart/permissions, and audits journald
# redaction with a supervised mock dictation. Evidence is copied to
# framework/evidence/W-025/ga/.
#
# Environment overrides:
#   WRONE_W025_GA_PACKAGE   default dist/wrone_1.0.0_amd64.deb
#   WRONE_W025_BASE_PACKAGE default <main-worktree>/dist/wrone_0.2.0-preview.2_amd64.deb
#   WRONE_VM_HOST/PORT/USER/KEY, WRONE_VM_NAME
#   WRONE_W025_KEEP_VM=1    leave the VM running after the run
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

VM_HOST="${WRONE_VM_HOST:-127.0.0.1}"
VM_PORT="${WRONE_VM_PORT:-2222}"
VM_USER="${WRONE_VM_USER:-<USER>}"
VM_KEY="${WRONE_VM_KEY:-$HOME/wrone-vm-assets/id_ed25519}"
VM_NAME="${WRONE_VM_NAME:-wrone-vm}"
GA_PKG="${WRONE_W025_GA_PACKAGE:-$ROOT/dist/wrone_1.0.0_amd64.deb}"
BASE_PKG="${WRONE_W025_BASE_PACKAGE:-/home/user/AndroidStudioProjects/wrone-project/wrone/dist/wrone_0.2.0-preview.2_amd64.deb}"
EVIDENCE="$ROOT/framework/evidence/W-025/ga"
# The guest clears /tmp across the reboot in the matrix. Keep the harness,
# packages and run logs under the login user's home so the post-reboot
# autostart/journal checks can still find them.
GUEST="/home/user/w025-ga"
TARGET="$VM_USER@$VM_HOST"
SSH=(ssh -i "$VM_KEY" -p "$VM_PORT" -o StrictHostKeyChecking=no -o ConnectTimeout=5)
SCP=(scp -i "$VM_KEY" -P "$VM_PORT" -o StrictHostKeyChecking=no)

guest() {
  "${SSH[@]}" "$TARGET" "$@"
}

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

[[ -f "$GA_PKG" ]] || fail "missing GA package: $GA_PKG"
[[ -f "$BASE_PKG" ]] || fail "missing canonical preview.2 package: $BASE_PKG"
[[ -f "$VM_KEY" ]] || fail "missing SSH key: $VM_KEY"
[[ "$(sha256sum "$BASE_PKG" | awk '{print $1}')" == \
  "cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350" ]] \
  || fail "base package is not canonical preview.2"
echo "GA package:   $GA_PKG"
echo "GA sha256:    $(sha256sum "$GA_PKG" | awk '{print $1}')"
echo "base package: $BASE_PKG"

echo "== start/wait for the VM =="
if ! guest 'echo ready' >/dev/null 2>&1; then
  "$HOME/wrone-vm-assets/run-vm.sh" start >/dev/null
  deadline=$((SECONDS + 240))
  until guest 'echo ready' >/dev/null 2>&1; do
    (( SECONDS < deadline )) || fail "guest SSH did not become ready"
    sleep 3
  done
  sleep 10
fi
guest 'echo guest-ok'
guest 'wrone --version || true'

echo "== sync harness and packages =="
guest "rm -rf '$GUEST'; mkdir -p '$GUEST/harness' '$GUEST/pkg' '$GUEST/run'"
tar -C "$ROOT/framework/evidence/W-025/harness" -cf - . \
  | guest "tar -C '$GUEST/harness' -xf -"
guest "chmod +x '$GUEST/harness/'*.sh"
"${SCP[@]}" "$BASE_PKG" "$TARGET:$GUEST/pkg/wrone_0.2.0-preview.2_amd64.deb"
"${SCP[@]}" "$GA_PKG" "$TARGET:$GUEST/pkg/wrone_1.0.0_amd64.deb"

echo "== upgrade/downgrade/uninstall/reinstall matrix =="
guest "export W025_OUT='$GUEST/run'; \
  bash '$GUEST/harness/upgrade-rollback-ga.sh' \
  '$GUEST/pkg/wrone_0.2.0-preview.2_amd64.deb' \
  '$GUEST/pkg/wrone_1.0.0_amd64.deb'"

echo "== reboot and check GA autostart/permissions =="
guest 'sudo -n reboot' || true
sleep 8
deadline=$((SECONDS + 300))
until guest 'echo ready' >/dev/null 2>&1; do
  (( SECONDS < deadline )) || fail "guest did not return after reboot"
  sleep 3
done
sleep 10
guest "export W025_OUT='$GUEST/run'; bash '$GUEST/harness/ga-reboot-check.sh'"

echo "== journald redaction on the GA package =="
guest "export W025_OUT='$GUEST/run'; bash '$GUEST/harness/journal-redaction.sh'"

echo "== collect evidence =="
mkdir -p "$EVIDENCE"
rm -rf "$EVIDENCE/run"
"${SCP[@]}" -r "$TARGET:$GUEST/run" "$EVIDENCE/run"
sha256sum "$GA_PKG" | awk '{print $1}' >"$EVIDENCE/package.sha256"
dpkg-deb --field "$GA_PKG" Version >"$EVIDENCE/package-version.txt"
{
  echo "package: $(basename "$GA_PKG")"
  echo "version: $(cat "$EVIDENCE/package-version.txt")"
  echo "sha256: $(cat "$EVIDENCE/package.sha256")"
  echo "date: $(date -Is)"
} >"$EVIDENCE/package.txt"

fail=0
check_log() {
  local file="$1"
  [[ -f "$file" ]] || { echo "FAIL missing $file" >&2; fail=1; return; }
  grep -Fq 'RESULT PASS=' "$file" || { echo "FAIL $file has no RESULT" >&2; fail=1; }
  grep -Fq 'FAIL=0' "$file" || { echo "FAIL $file has a failure" >&2; fail=1; }
}
check_log "$EVIDENCE/run/upgrade-matrix.log"
check_log "$EVIDENCE/run/reboot-autostart.log"
check_log "$EVIDENCE/run/journal-redaction.log"
grep -Fq 'PASS after-upgrade package version is 1.0.0' \
  "$EVIDENCE/run/upgrade-matrix.log" || { echo "FAIL matrix upgrade marker" >&2; fail=1; }
grep -Fq 'PASS after-downgrade package version is 0.2.0-preview.2' \
  "$EVIDENCE/run/upgrade-matrix.log" || { echo "FAIL matrix downgrade marker" >&2; fail=1; }

if [[ "$fail" -ne 0 ]]; then
  fail "W-025 GA matrix failed; see $EVIDENCE/run"
fi
echo "PASS: W-025 GA upgrade/rollback/reboot/journal matrix"

if [[ "${WRONE_W025_KEEP_VM:-0}" != "1" ]]; then
  "$HOME/wrone-vm-assets/run-vm.sh" stop >/dev/null || true
  echo "VM stopped (set WRONE_W025_KEEP_VM=1 to keep it)"
fi
