#!/usr/bin/env bash
# W-028 soak, fault-injection and resource-regression gate.
#
# This script runs the script unit tests, a clearly labelled short smoke, the
# full headless fault-injection suite, and validates the committed 2 h soak
# artifact. The short smoke is NEVER reported as the 2 h gate; the 8 h GA soak
# and the graphical-VM scenarios are reported as NOT_RUN until they are run.
set -uo pipefail
umask 077

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
export CARGO_TERM_COLOR=never

EVIDENCE="framework/evidence/W-028"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/wrone-w028-verify.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

STATUS=0
fail() {
  echo "FAIL: $*" >&2
  STATUS=1
}
section() {
  printf '\n== %s ==\n' "$*"
}

section "environment"
echo "root: $ROOT"
echo "date: $(date -Is)"
echo "offline: $CARGO_NET_OFFLINE"
rustc --version
python3 --version
command -v bwrap >/dev/null && echo "bwrap: $(command -v bwrap)" || echo "bwrap: missing"

section "script unit tests"
if python3 -m unittest -v scripts/test_soak.py scripts/test_wrone_ipc.py; then
  echo "PASS: soak and IPC helper unit tests"
else
  fail "script unit tests failed"
fi

section "short smoke (explicitly not the 2 h gate)"
if bash scripts/soak.sh --cycles 5 --interval 1 --warmup 0s --cycle-gap 0.2 \
  --out-dir "$TMP/smoke"; then
  SMOKE_JSON="$(find "$TMP/smoke" -maxdepth 1 -name 'soak-*.json' -print | sort | tail -1)"
  if [[ -n "$SMOKE_JSON" ]] && python3 - "$SMOKE_JSON" <<'PY'
import json
import sys

document = json.load(open(sys.argv[1]))
assert document["cycles"] == 5, document["cycles"]
assert document["duration_s"] < 600, document["duration_s"]
assert document["summary"]["status"] == "pass", document["summary"]
print("short smoke: 5 cycles, "
      f"{document['duration_s']:.1f}s, PASS (not a duration gate)")
PY
  then
    :
  else
    fail "short smoke did not produce a passing 5-cycle artifact"
  fi
else
  fail "short smoke failed"
fi

section "fault injection (headless cases)"
if bash scripts/fault-inject.sh --out-dir "$TMP/faults"; then
  FAULT_JSON="$(find "$TMP/faults" -maxdepth 1 -name 'faults-*.json' -print | sort | tail -1)"
  if [[ -n "$FAULT_JSON" ]] && python3 - "$FAULT_JSON" <<'PY'
import json
import sys

document = json.load(open(sys.argv[1]))
summary = document["summary"]
assert summary["fail"] == 0, summary
assert summary["pass"] >= 21, summary
print(f"fault cases: PASS={summary['pass']} FAIL={summary['fail']} "
      f"NOT_RUN={summary['not_run']}")
PY
  then
    :
  else
    fail "fault-injection summary is incomplete"
  fi
else
  fail "fault-injection suite reported a failure"
fi

section "200-cycle resource regression"
CYCLE_JSON="$(find "$EVIDENCE" -maxdepth 1 -name 'soak-20261113-120606.json' -print)"
if [[ -n "$CYCLE_JSON" ]]; then
  python3 "$EVIDENCE/check_soak.py" --min-duration 0 --min-cycles 200 \
    "$CYCLE_JSON" || fail "200-cycle artifact violates a resource threshold"
else
  fail "the 200-cycle soak artifact is missing"
fi

section "2 h CI soak artifact"
SOAK_JSON="$(find "$EVIDENCE/soak-2h" -maxdepth 1 -name 'soak-*.json' -print 2>/dev/null | sort | tail -1)"
if [[ -n "$SOAK_JSON" ]]; then
  python3 "$EVIDENCE/check_soak.py" --min-duration 7200 --min-cycles 200 \
    "$SOAK_JSON" || fail "the 2 h soak artifact does not satisfy the gate"
else
  fail "no 2 h soak artifact in $EVIDENCE/soak-2h"
fi

section "not run"
echo "NOT_RUN: 8 h GA soak has not been executed on the GA build"
echo "NOT_RUN: real-mode VRAM sampling is not part of the headless mock artifact"

echo
if [[ "$STATUS" -eq 0 ]]; then
  echo "PASS: W-028 headless soak/fault gate (2 h artifact + fault suite)"
else
  echo "FAIL: W-028 headless soak/fault gate"
fi
exit "$STATUS"
