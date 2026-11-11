#!/usr/bin/env bash
# W-023 evidence validator.
#
# The VM run inside the real GNOME Wayland guest cannot be reproduced on the
# development host, so this script validates the recorded evidence bundle and
# re-runs the focused regression tests that back the focus-dictation fix. It
# never claims a session result the bundle does not contain.
#
# Usage: bash framework/evidence/W-023/verify.sh
# Exit: 0 all assertions pass, 1 evidence missing or below the card thresholds.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
export CARGO_TERM_COLOR=never

EVIDENCE="$ROOT/framework/evidence/W-023"
LOGS="$EVIDENCE/logs"
MEDIA="$EVIDENCE/media"
FAILED=0

pass() { echo "PASS    $*"; }
fail() { echo "FAIL    $*"; FAILED=1; }

need_file() {
  local path="$1"
  if [[ -s "$path" ]]; then
    pass "evidence ${path#"$ROOT/"}"
  else
    fail "missing or empty: ${path#"$ROOT/"}"
  fi
}

echo "=== evidence bundle ==="
need_file "$EVIDENCE/README.md"
for file in session.txt artifact.txt engine.txt no-global-shortcuts.txt \
  content-type-summary.txt pw-record-checks.txt controls.jsonl stress.jsonl \
  negative.jsonl smoke.jsonl daemon.log verify-wayland-e2e.log \
  text-editor.txt focus-order.txt engine-switch.txt ibus-criticals.txt; do
  need_file "$LOGS/$file"
done
for shot in focus-listening.png preedit.png commit.png password-excluded.png \
  pin-excluded.png terminal-excluded.png; do
  need_file "$MEDIA/$shot"
done

echo
echo "=== matrix thresholds ==="
if python3 - "$LOGS" <<'PY'
import json
import pathlib
import sys

logs = pathlib.Path(sys.argv[1])
failed = False


def rows(name):
    path = logs / name
    if not path.exists() or not path.stat().st_size:
        print(f"FAIL {name} missing")
        return None
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


controls = rows("controls.jsonl")
if controls is not None:
    ok = (
        len(controls) >= 20
        and all(row.get("inserted_in") == ["A"] for row in controls)
        and all(row.get("commit_text_observed") for row in controls)
    )
    print(f"controls: n={len(controls)} 20/20-into-A={ok}")
    if not ok:
        failed = True

stress = rows("stress.jsonl")
if stress is not None:
    switched = [row for row in stress if row.get("switch")]
    anchored = [
        row for row in switched if row.get("final_ready_dbus_time") is not None
    ]
    in_window = [row for row in switched if row.get("in_final_window")]
    commit_window = [row for row in in_window if row.get("bucket") == "commit"]
    cross = [row for row in stress if row.get("cross_app_insert")]
    failures = [row for row in stress if row.get("result") != "PASS"]
    print(
        f"stress: n={len(stress)} switched={len(switched)} "
        f"FinalText-anchored={len(anchored)} in-window={len(in_window)} "
        f"commit-bucket-in-window={len(commit_window)} "
        f"cross_app={len(cross)} failures={len(failures)}"
    )
    if len(switched) < 120 or len(commit_window) < 60 or cross or failures:
        failed = True

negative = rows("negative.jsonl")
if negative is not None:
    cross = [row for row in negative if row.get("cross_app_insert")]
    failures = [row for row in negative if row.get("result") != "PASS"]
    print(f"negative: n={len(negative)} cross_app={len(cross)} failures={len(failures)}")
    if len(negative) < 20 or cross or failures:
        failed = True

smoke = rows("smoke.jsonl")
if smoke is not None:
    bad = [row for row in smoke if row.get("status") != "PASS"]
    print(f"smoke: n={len(smoke)} failures={len(bad)}")
    if len(smoke) < 8 or bad:
        failed = True

raise SystemExit(1 if failed else 0)
PY
then
  pass "control/stress/negative/smoke matrices meet the card thresholds"
else
  fail "matrix evidence is below the card thresholds"
fi

echo
echo "=== artifact provenance ==="
if grep -q 'f041fa7cc300bc34dbaf96069def5cd8591a62c208b4abc0fb7e8cd6741e2746' "$LOGS/artifact.txt"; then
  pass "VM candidate SHA-256 recorded (f041fa7c…2746)"
else
  fail "VM candidate SHA-256 not recorded in logs/artifact.txt"
fi
if grep -q 'cfeea47c8e48f271e4c0f353ea02513beef1ea9a03f2132e6235c278c98f0350' \
  dist/SHA256SUMS 2>/dev/null; then
  pass "distributable preview.2 hash unchanged (cfeea47c…f0350)"
else
  fail "dist/SHA256SUMS no longer records the preview.2 re-cut hash"
fi

echo
echo "=== IBus serialization criticals ==="
if grep -q '^IBUS_SERIALIZATION_CRITICALS=0$' "$LOGS/ibus-criticals.txt" 2>/dev/null; then
  pass "IBUS_SERIALIZATION_CRITICALS=0"
else
  fail "IBUS_SERIALIZATION_CRITICALS is missing or non-zero"
fi

echo
echo "=== focus-dictation regression tests ==="
TEST_LOG="$(mktemp -p /tmp/opencode w023-tests.XXXXXX)"
if cargo test -p wrone-ime --offline >"$TEST_LOG" 2>&1; then
  for name in stale_excluded_content_type_burst_does_not_block_allowed_focus \
    excluded_value_after_an_allow_revokes_the_pending_start; do
    if grep -q "test tests::$name ... ok" "$TEST_LOG"; then
      pass "$name"
    else
      fail "$name did not run or pass"
    fi
  done
else
  tail -40 "$TEST_LOG"
  fail "cargo test -p wrone-ime failed"
fi
rm -f "$TEST_LOG"

echo
echo "=== collector syntax ==="
if bash -n scripts/verify-wayland-e2e.sh; then
  pass "scripts/verify-wayland-e2e.sh parses"
else
  fail "scripts/verify-wayland-e2e.sh has a syntax error"
fi

echo
if [[ "$FAILED" -eq 0 ]]; then
  echo "W-023 verify: PASS"
  exit 0
fi
echo "W-023 verify: FAIL"
exit 1
