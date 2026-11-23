#!/usr/bin/env bash
# W-028 soak, fault-injection and resource-regression gate.
#
# This script runs the script unit tests, a clearly labelled short smoke, the
# full headless fault-injection suite, validates the committed 2 h/8 h soak
# artifacts and the committed graphical-VM report, and revalidates the
# graphical run before the four VM cases can count as PASS. The short smoke is
# NEVER reported as a duration gate; a missing 8 h artifact stays NOT_RUN.
set -uo pipefail
umask 077

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
export CARGO_TERM_COLOR=never

EVIDENCE="framework/evidence/W-028"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/wrone-w028-verify.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

# Latest graphical-VM run; the fault driver validates it before counting the
# four VM cases as PASS.
GRAPHICAL_JSON="$(find "$EVIDENCE/graphical/runs" -maxdepth 2 \
  -name 'graphical-*.json' -print 2>/dev/null | sort | tail -1)"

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

section "fault injection (headless cases + graphical VM artifact)"
FAULT_ARGS=(--out-dir "$TMP/faults")
if [[ -n "$GRAPHICAL_JSON" ]]; then
  FAULT_ARGS+=(--graphical-evidence "$GRAPHICAL_JSON")
fi
if bash scripts/fault-inject.sh "${FAULT_ARGS[@]}"; then
  FAULT_JSON="$(find "$TMP/faults" -maxdepth 1 -name 'faults-*.json' -print | sort | tail -1)"
  if [[ -n "$FAULT_JSON" ]] && python3 - "$FAULT_JSON" <<'PY'
import json
import sys

document = json.load(open(sys.argv[1]))
summary = document["summary"]
assert summary["fail"] == 0, summary
assert summary["pass"] >= 25, summary
assert summary["not_run"] == 0, summary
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

section "graphical VM scenarios"
if [[ -z "$GRAPHICAL_JSON" ]]; then
  fail "no graphical VM report in $EVIDENCE/graphical/runs"
else
  echo "artifact: $GRAPHICAL_JSON"
  if python3 - "$GRAPHICAL_JSON" "$VERSION" <<'PY'
import json
import sys

REQUIRED = (
    "live_ibus_focus",
    "audio_hotplug",
    "daemon_kill_live_dictation",
    "suspend_resume",
)
document = json.load(open(sys.argv[1]))
summary = document["summary"]
assert summary.get("status") == "pass", summary
assert summary.get("pass") == 4, summary
assert summary.get("fail") == 0, summary
session = document["session"]
assert session["session_type"] == "wayland", session
assert session["lock_on_suspend"] == "false", session
assert session["wrone_version"] == f"wrone {sys.argv[2]}", session
print(f"PASS: graphical package {session['wrone_version']} "
      f"(ibus sha256 {session['ibus_binary_sha256']})")
for name in REQUIRED:
    scenario = document["scenarios"][name]
    assert scenario["status"] == "pass", (name, scenario["status"])
    checks = scenario["checks"]
    assert checks and all(item["ok"] is True for item in checks), name
    print(f"PASS: {name} ({len(checks)} checks)")
susp = document["scenarios"]["suspend_resume"]["detail"]
assert susp["sleep_s"] >= 2.0, susp["sleep_s"]
print(f"PASS: real S3 sleep {susp['sleep_s']:.2f}s")
print("PASS: graphical VM scenarios (4/4)")
PY
  then
    :
  else
    fail "the graphical VM artifact does not satisfy the gate"
  fi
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

section "GA soak artifact (8 h or ADR-017 accelerated)"
SOAK8_JSON="$(find "$EVIDENCE/soak-8h" -maxdepth 1 -name 'soak-*.json' -print 2>/dev/null | sort | tail -1)"
SOAK_ADR="framework/docs/adr/ADR-017-accelerated-ga-soak.md"
ACCEL_JSON=""
if [[ -n "$SOAK8_JSON" ]]; then
  echo "artifact: $SOAK8_JSON"
  python3 "$EVIDENCE/check_soak.py" --min-duration 28800 --min-cycles 200 \
    "$SOAK8_JSON" || fail "the 8 h GA soak artifact does not satisfy the gate"
  python3 - "$SOAK8_JSON" <<'PY'
import json
import sys

document = json.load(open(sys.argv[1]))
assert document["requested_duration_s"] >= 28800, document["requested_duration_s"]
assert document["duration_s"] >= 28800, document["duration_s"]
print(f"8 h GA soak: {document['duration_s']:.1f}s, "
      f"{document['cycles']} cycles, mode={document['mode']}, PASS")
PY
elif [[ -f "$SOAK_ADR" ]] && grep -Fq '状态：**Accepted**' "$SOAK_ADR"; then
  ACCEL_JSON="$(find "$EVIDENCE/soak-accel" -maxdepth 1 -name 'soak-*.json' -print 2>/dev/null | sort | tail -1)"
  if [[ -n "$ACCEL_JSON" ]]; then
    echo "artifact: $ACCEL_JSON (ADR-017 accelerated)"
    python3 "$EVIDENCE/check_soak.py" --min-duration 7200 --min-cycles 24770 \
      "$ACCEL_JSON" || fail "the ADR-017 accelerated soak artifact does not satisfy the gate"
    ACCEL_LOG="$EVIDENCE/soak-accel/logs/$(basename "${ACCEL_JSON%.json}").daemon.log"
    if [[ -f "$ACCEL_LOG" ]]; then
      python3 "$EVIDENCE/check_wallclock.py" --json "$ACCEL_JSON" \
        --daemon-log "$ACCEL_LOG" || fail "the accelerated soak has a wall-clock suspend/restart gap"
    else
      fail "missing daemon log for the accelerated soak wall-clock check"
    fi
    python3 - "$ACCEL_JSON" <<'PY'
import json
import sys

document = json.load(open(sys.argv[1]))
assert document["duration_s"] >= 7200, document["duration_s"]
assert document["cycles"] >= 24770, document["cycles"]
print(f"ADR-017 accelerated soak: {document['duration_s']:.1f}s wall clock, "
      f"{document['cycles']} cycles, mode={document['mode']}, PASS")
PY
  else
    echo "NOT_RUN: ADR-017 is accepted but no accelerated soak artifact exists"
  fi
else
  echo "NOT_RUN: 8 h GA soak has not been executed on the GA build"
fi

section "not run"
echo "NOT_RUN: real-GPU VRAM growth over a long soak is not sampled by the mock soak (absolute HQ VRAM is recorded in W-031)"

echo
if [[ "$STATUS" -eq 0 ]]; then
  if [[ -n "$SOAK8_JSON" ]]; then
    echo "PASS: W-028 gate (2 h + 8 h GA soak + 25/25 fault cases + 4/4 graphical VM scenarios)"
  elif [[ -n "$ACCEL_JSON" ]]; then
    echo "PASS: W-028 gate (2 h + ADR-017 accelerated GA soak + 25/25 fault cases + 4/4 graphical VM scenarios); 8 h wall clock NOT_RUN by ADR-017"
  else
    echo "PASS: W-028 gate for the 2 h soak, fault cases and graphical VM scenarios; GA soak is NOT_RUN"
  fi
else
  echo "FAIL: W-028 gate"
fi
exit "$STATUS"
