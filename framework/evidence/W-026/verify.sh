#!/usr/bin/env bash
# W-026 evidence verifier.
#
# Re-checks the committed advisory snapshot, reports, pentest logs and the
# security regression tests. It does not pretend to run the external red-team
# or a fresh packaged release on machines without the local dist artifacts.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"

EVIDENCE="framework/evidence/W-026"
PACKAGE="dist/wrone_0.2.0-preview.2-w026-local_amd64.deb"
EXPECTED_PACKAGE_SHA="f7e5df328a6eaf1a4fc855dbf7f764d91cbf106467a0457ffbbbf324221b63d1"
RELEASE_PACKAGE="dist/wrone_0.2.0-preview.2_amd64.deb"
EXPECTED_RELEASE_SHA="f9b6ccc38c968b5626582694086d29c8d9ddf23cc3b2fbadb057c4ef42162d9b"
EXPECTED_DB_SHA="7075116dc3d5ffe7d91c1cb3e999d9680c6a613253cf9c3d0c11f143df8f6a2b"

fail=0
pass=0

check_file() {
  if [[ -s "$1" ]]; then
    pass=$((pass + 1))
  else
    echo "FAIL missing evidence file: $1"
    fail=1
  fi
}

check_marker() {
  if grep -Fq -- "$2" "$1"; then
    pass=$((pass + 1))
  else
    echo "FAIL marker not found in $1: $2"
    fail=1
  fi
}

check_absent() {
  if grep -Fq -- "$2" "$1"; then
    echo "FAIL unexpected marker in $1: $2"
    fail=1
  else
    pass=$((pass + 1))
  fi
}

echo "== evidence files =="
for name in \
  README.md pentest-checklist.md advisory-db.sha256 native-libs.toml \
  audit-latest/cve-report.json audit-latest/licenses.txt \
  audit-latest/sbom.cdx.json audit-latest/cargo-audit.json \
  audit-latest/supply-chain-report.json audit-latest/db-snapshot.txt \
  audit-latest/environment.txt audit-latest/license-policy-tests.log \
  logs/supply-chain-gate.log logs/missing-db.log logs/f07-loopback.log \
  logs/pentest-vm.log logs/host-security-tests.log \
  logs/package-inspection.log; do
  check_file "$EVIDENCE/$name"
done

echo "== advisory snapshot =="
DB="$EVIDENCE/advisory-db-rustsec-2026-11-10.tar.gz"
EXPECTED_DB="$(awk '{print $1; exit}' "$EVIDENCE/advisory-db.sha256")"
if [[ "$EXPECTED_DB" != "$EXPECTED_DB_SHA" ]]; then
  echo "FAIL advisory-db.sha256 records $EXPECTED_DB"
  fail=1
else
  pass=$((pass + 1))
fi
if [[ -f "$DB" ]]; then
  ACTUAL_DB="$(sha256sum "$DB" | awk '{print $1}')"
  echo "advisory_db_sha256=$ACTUAL_DB"
  if [[ "$ACTUAL_DB" == "$EXPECTED_DB_SHA" ]]; then
    pass=$((pass + 1))
  else
    echo "FAIL advisory database hash mismatch"
    fail=1
  fi
else
  echo "NOT_RUN: advisory database tarball is absent; checksum not rechecked"
fi

echo "== committed reports =="
python3 - "$EVIDENCE" <<'PY'
import json
import sys
from pathlib import Path

root = Path(sys.argv[1])
failures = []
cve = json.loads((root / "audit-latest/cve-report.json").read_text())
vulns = cve.get("vulnerabilities", {})
if vulns.get("count") != 0:
    failures.append(f"cve count is {vulns.get('count')}")
if vulns.get("high_or_critical") != 0:
    failures.append("high/critical cve count is not zero")
warnings = cve.get("warnings", {}).get("count")
if warnings != 3:
    failures.append(f"expected 3 unmaintained warnings, got {warnings}")

licenses = (root / "audit-latest/licenses.txt").read_text().splitlines()
rows = [line for line in licenses[1:] if line.strip()]
rejected = [line for line in rows if line.startswith("FAIL")]
if len(rows) < 150:
    failures.append(f"license report has only {len(rows)} packages")
if rejected:
    failures.append(f"{len(rejected)} license rejection(s)")

sbom = json.loads((root / "audit-latest/sbom.cdx.json").read_text())
components = sbom.get("components", [])
if sbom.get("bomFormat") != "CycloneDX" or sbom.get("specVersion") != "1.5":
    failures.append("SBOM is not CycloneDX 1.5")
if len(components) < 154:
    failures.append(f"SBOM has only {len(components)} components")
names = {item.get("name") for item in components}
for required in ("sherpa-onnx", "onnxruntime", "llama.cpp"):
    if required not in names:
        failures.append(f"SBOM is missing {required}")
for item in components:
    if not item.get("licenses"):
        failures.append(f"SBOM component has no license: {item.get('name')}")

summary = json.loads((root / "audit-latest/supply-chain-report.json").read_text())
if summary.get("pass") != 12 or summary.get("fail") != 0 or summary.get("not_run") != 0:
    failures.append(f"gate summary is {summary}")

if failures:
    for failure in failures:
        print(f"FAIL {failure}")
    sys.exit(1)
print(f"PASS reports ({len(rows)} licenses, {len(components)} SBOM components, 0 vulnerabilities)")
PY
if [[ $? -ne 0 ]]; then
  fail=1
else
  pass=$((pass + 1))
fi

echo "== gate and pentest markers =="
check_marker "$EVIDENCE/logs/supply-chain-gate.log" "RESULT PASS=12 FAIL=0 NOT_RUN=0"
check_marker "$EVIDENCE/logs/supply-chain-gate.log" "injected fixture advisory was detected"
check_marker "$EVIDENCE/logs/supply-chain-gate.log" "PASS package contains usr/share/doc/wrone/LICENSE-SHERPA-ONNX"
check_marker "$EVIDENCE/logs/supply-chain-gate.log" "PASS package contains usr/share/doc/wrone/LICENSE-ONNXRUNTIME"
check_marker "$EVIDENCE/logs/missing-db.log" "W-026 supply-chain gate is blocked by NOT_RUN checks"
check_marker "$EVIDENCE/logs/missing-db.log" "RESULT PASS=8 FAIL=0 NOT_RUN=2"
check_marker "$EVIDENCE/logs/f07-loopback.log" "RESULT PASS=9 FAIL=0 NOT_RUN=0"
check_marker "$EVIDENCE/logs/f07-loopback.log" "without_key_http=401"
check_marker "$EVIDENCE/logs/f07-loopback.log" "with_key_http=200"
check_marker "$EVIDENCE/logs/f07-loopback.log" "PASS no wildcard listener"
check_absent "$EVIDENCE/logs/f07-loopback.log" "w026-f07-loopback-sentinel"
check_marker "$EVIDENCE/logs/pentest-vm.log" "RESULT PASS=23 FAIL=0 NOT_RUN=0"
check_marker "$EVIDENCE/logs/pentest-vm.log" "PASS daemon survived an oversized IPC line"
check_marker "$EVIDENCE/logs/pentest-vm.log" "PASS traversal profile id was rejected"
check_marker "$EVIDENCE/logs/pentest-vm.log" "PASS tampered model content was rejected"
check_marker "$EVIDENCE/logs/pentest-vm.log" "PASS import refuses to replace an existing symlink without --force"
check_marker "$EVIDENCE/logs/pentest-vm.log" "PASS IPC client strings do not reach the journal"
check_absent "$EVIDENCE/logs/pentest-vm.log" "w026-f07-loopback-sentinel"

echo "== artifact identity =="
if [[ -f "$PACKAGE" ]]; then
  actual="$(sha256sum "$PACKAGE" | awk '{print $1}')"
  echo "$PACKAGE sha256=$actual"
  if [[ "$actual" == "$EXPECTED_PACKAGE_SHA" ]]; then
    pass=$((pass + 1))
  else
    echo "FAIL W-026 package hash mismatch"
    fail=1
  fi
  if dpkg-deb -c "$PACKAGE" | grep -Fq './usr/share/doc/wrone/LICENSE-SHERPA-ONNX'; then
    pass=$((pass + 1))
  else
    echo "FAIL W-026 package lacks LICENSE-SHERPA-ONNX"
    fail=1
  fi
  if dpkg-deb -c "$PACKAGE" | grep -Fq './usr/share/doc/wrone/LICENSE-ONNXRUNTIME'; then
    pass=$((pass + 1))
  else
    echo "FAIL W-026 package lacks LICENSE-ONNXRUNTIME"
    fail=1
  fi
else
  echo "NOT_RUN: $PACKAGE is absent; package hash and native license texts not rechecked"
fi
if [[ -f "$RELEASE_PACKAGE" ]]; then
  actual="$(sha256sum "$RELEASE_PACKAGE" | awk '{print $1}')"
  echo "$RELEASE_PACKAGE sha256=$actual"
  if [[ "$actual" == "$EXPECTED_RELEASE_SHA" ]]; then
    pass=$((pass + 1))
  else
    echo "FAIL release artifact changed"
    fail=1
  fi
else
  echo "NOT_RUN: $RELEASE_PACKAGE is absent; release hash not rechecked"
fi

echo "== security regression tests =="
run_test() {
  local label="$1"
  shift
  if RUSTUP_TOOLCHAIN="$RUSTUP_TOOLCHAIN" cargo test "$@"; then
    pass=$((pass + 1))
  else
    echo "FAIL $label"
    fail=1
  fi
}
run_test "model manifest tests" -p wrone-foundation models::tests
run_test "IPC reader tests" -p wrone-core daemon::tests
run_test "IBus IPC reader tests" -p wrone-ime ipc::tests
run_test "WAV parser tests" -p wrone-audio wav::tests
run_test "llama.cpp F-07 unit tests" -p wrone-llm --features llama server::tests
if python3 -m unittest scripts/test_supply_chain.py >/dev/null 2>&1; then
  pass=$((pass + 1))
else
  echo "FAIL supply-chain policy tests"
  fail=1
fi

# Explicit boundaries. These are outside W-026 scope, not unexecuted W-026
# assertions, so they are not counted as either PASS or NOT_RUN.
echo "OUT_OF_SCOPE: external red-team and physical side-channel testing"
echo "OUT_OF_SCOPE: artifact signing (W-030)"
echo "OUT_OF_SCOPE: cutting the v1.0.0 GA package (release-check.sh runs the gate on it)"

echo
echo "checks_passed=$pass"
if [[ "$fail" -ne 0 ]]; then
  echo "W-026 evidence verification FAILED"
  exit 1
fi
echo "W-026 automated evidence verification PASSED (bounded assertions only)"
