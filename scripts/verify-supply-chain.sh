#!/usr/bin/env bash
# W-026 dependency CVE, license and SBOM gate.
#
# The advisory database is a pinned, checksummed RustSec snapshot committed in
# framework/evidence/W-026/. `cargo audit` never fetches; a missing tool or
# database is reported as NOT_RUN and blocks the release gate.
#
# Usage:
#   bash scripts/verify-supply-chain.sh
#   WRONE_SUPPLY_DEB=dist/wrone_1.0.0_amd64.deb bash scripts/verify-supply-chain.sh
#   bash scripts/verify-supply-chain.sh --require   # NOT_RUN becomes exit 2
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_TERM_COLOR=never

OUT="${WRONE_SUPPLY_OUT:-framework/evidence/W-026/audit-latest}"
DB_ARCHIVE="${WRONE_ADVISORY_DB_ARCHIVE:-framework/evidence/W-026/advisory-db-rustsec-2026-11-10.tar.gz}"
DB_SHA_FILE="${WRONE_ADVISORY_DB_SHA_FILE:-framework/evidence/W-026/advisory-db.sha256}"
NATIVE_MANIFEST="${WRONE_NATIVE_MANIFEST:-framework/evidence/W-026/native-libs.toml}"
REQUIRE=0
SELF_TEST=1
for arg in "$@"; do
  case "$arg" in
    --require) REQUIRE=1 ;;
    --no-self-test) SELF_TEST=0 ;;
    --self-test) SELF_TEST=1 ;;
    -h|--help)
      sed -n '2,14p' "$0"
      exit 0
      ;;
    *) echo "verify-supply-chain: unknown argument: $arg" >&2; exit 2 ;;
  esac
done
[[ "${WRONE_SUPPLY_REQUIRE:-0}" == "1" ]] && REQUIRE=1

mkdir -p "$OUT"
rm -f "$OUT"/cve-report.json "$OUT"/cargo-audit.json "$OUT"/cargo-audit.err \
  "$OUT"/licenses.txt "$OUT"/sbom.cdx.json "$OUT"/supply-chain-report.json \
  "$OUT"/environment.txt "$OUT"/db-snapshot.txt

PASS=0
FAIL=0
NOT_RUN=0

ok() { PASS=$((PASS + 1)); echo "PASS $*"; }
bad() { FAIL=$((FAIL + 1)); echo "FAIL $*"; }
notrun() { NOT_RUN=$((NOT_RUN + 1)); echo "NOT_RUN $*"; }

TMP="$(mktemp -d "${TMPDIR:-/tmp}/wrone-w026.XXXXXX")"
cleanup() { rm -rf "$TMP"; }
trap cleanup EXIT

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
COMMIT="$(git rev-parse HEAD 2>/dev/null || echo unknown)"
echo "date: $(date -Is)"
echo "commit: $COMMIT"
echo "version: $VERSION"
echo "advisory archive: $DB_ARCHIVE"

{
  echo "date: $(date -Is)"
  echo "commit: $COMMIT"
  echo "version: $VERSION"
  echo "arch: $ARCH"
  echo "rustc: $(rustc --version 2>&1 || true)"
  echo "cargo: $(cargo --version 2>&1 || true)"
  echo "cargo-audit: $(cargo audit --version 2>&1 || echo missing)"
  echo "python3: $(python3 --version 2>&1 || true)"
  echo "db archive: $DB_ARCHIVE"
  echo "db archive sha256: $(sha256sum "$DB_ARCHIVE" 2>/dev/null | awk '{print $1}' || true)"
} >"$OUT/environment.txt"

# ---------------------------------------------------------------------------
# Advisory database snapshot

echo
echo "== advisory database snapshot =="
DB_DIR=""
if [[ ! -f "$DB_ARCHIVE" ]]; then
  notrun "advisory database archive is missing: $DB_ARCHIVE"
elif [[ ! -f "$DB_SHA_FILE" ]]; then
  bad "advisory database checksum file is missing: $DB_SHA_FILE"
else
  EXPECTED="$(awk '{print $1; exit}' "$DB_SHA_FILE")"
  ACTUAL="$(sha256sum "$DB_ARCHIVE" | awk '{print $1}')"
  if [[ "$EXPECTED" != "$ACTUAL" ]]; then
    bad "advisory database checksum mismatch (expected $EXPECTED, got $ACTUAL)"
  else
    ok "advisory database checksum $ACTUAL"
    mkdir -p "$TMP/db"
    if ! tar -C "$TMP/db" -xzf "$DB_ARCHIVE"; then
      bad "cannot extract the advisory database archive"
    else
      DB_DIR="$(find "$TMP/db" -maxdepth 1 -mindepth 1 -type d | head -1)"
      COUNT="$(find "$DB_DIR" -name 'RUSTSEC-*.md' 2>/dev/null | wc -l)"
      echo "advisories: $COUNT"
      if [[ "$COUNT" -lt 1000 ]]; then
        bad "advisory database has only $COUNT entries"
      else
        ok "advisory database contains $COUNT entries"
        {
          echo "source: https://github.com/RustSec/advisory-db"
          echo "snapshot: RustSec/advisory-db main on 2026-11-10"
          echo "archive: $(basename "$DB_ARCHIVE")"
          echo "sha256: $ACTUAL"
          echo "advisory_files: $COUNT"
        } >"$OUT/db-snapshot.txt"
      fi
    fi
  fi
fi

# ---------------------------------------------------------------------------
# Cargo metadata and licenses

echo
echo "== cargo metadata =="
if cargo metadata --locked --format-version 1 >"$TMP/metadata.json" 2>"$TMP/metadata.err"; then
  ok "cargo metadata resolved the locked dependency graph"
else
  cat "$TMP/metadata.err" >&2
  bad "cargo metadata failed"
fi

echo
echo "== license allowlist =="
if [[ -s "$TMP/metadata.json" ]]; then
  if python3 scripts/supply_chain.py licenses \
    --metadata "$TMP/metadata.json" --out "$OUT/licenses.txt"; then
    ok "license allowlist"
  else
    bad "license allowlist"
  fi
  if python3 -m unittest scripts/test_supply_chain.py >"$OUT/license-policy-tests.log" 2>&1; then
    ok "license policy self-test"
  else
    bad "license policy self-test"
  fi
else
  notrun "license allowlist (no cargo metadata)"
fi

# ---------------------------------------------------------------------------
# cargo audit

echo
echo "== cargo audit =="
AUDIT_RC=0
if ! command -v cargo-audit >/dev/null 2>&1 && ! cargo audit --version >/dev/null 2>&1; then
  notrun "cargo audit (cargo-audit is not installed)"
elif [[ -z "$DB_DIR" ]]; then
  notrun "cargo audit (no local advisory database)"
else
  cargo audit --db "$DB_DIR" --no-fetch --json --file Cargo.lock \
    >"$OUT/cargo-audit.json" 2>"$OUT/cargo-audit.err"
  AUDIT_RC=$?
  cat "$OUT/cargo-audit.err" | head -20
  if [[ "$AUDIT_RC" -ne 0 && ! -s "$OUT/cargo-audit.json" ]]; then
    bad "cargo audit failed without a JSON report (exit $AUDIT_RC)"
  else
    python3 scripts/supply_chain.py audit \
      --report "$OUT/cargo-audit.json" --out "$OUT/cve-report.json"
    AUDIT_SUMMARY_RC=$?
    case "$AUDIT_SUMMARY_RC" in
      0) ok "cargo audit (no vulnerabilities)" ;;
      1) bad "cargo audit found known vulnerabilities" ;;
      *) notrun "cargo audit report missing" ;;
    esac
  fi

  if [[ "$SELF_TEST" -eq 1 ]]; then
    FIXTURE_DB="$TMP/fixture-db"
    rm -rf "$FIXTURE_DB"
    cp -a "$DB_DIR" "$FIXTURE_DB"
    mkdir -p "$FIXTURE_DB/crates/serde"
    cat >"$FIXTURE_DB/crates/serde/RUSTSEC-2026-9999.md" <<'EOF'
```toml
[advisory]
id = "RUSTSEC-2026-9999"
package = "serde"
date = "2026-11-10"
url = "https://example.invalid/w026-fixture"
categories = ["denial-of-service"]

[versions]
patched = [">= 999.0.0"]
```

# Fixture advisory

Temporary copy only.
EOF
    cargo audit --db "$FIXTURE_DB" --no-fetch --json --file Cargo.lock \
      >"$TMP/audit-fixture.json" 2>"$TMP/audit-fixture.err"
    FIXTURE_RC=$?
    FIXTURE_COUNT="$(python3 - <<'PY' "$TMP/audit-fixture.json"
import json, sys
try:
    data = json.load(open(sys.argv[1]))
except Exception:
    print(0)
else:
    print(data.get("vulnerabilities", {}).get("count", 0))
PY
)"
    if [[ "$FIXTURE_RC" -ne 0 && "$FIXTURE_COUNT" -ge 1 ]]; then
      ok "injected fixture advisory was detected ($FIXTURE_COUNT finding)"
    else
      bad "injected fixture advisory was not detected (exit $FIXTURE_RC, count $FIXTURE_COUNT)"
    fi
  fi
fi

# ---------------------------------------------------------------------------
# SBOM

echo
echo "== SBOM =="
DEB="${WRONE_SUPPLY_DEB:-}"
if [[ -z "$DEB" ]]; then
  for candidate in \
    "dist/wrone_${VERSION}_${ARCH}.deb" \
    "dist/wrone_0.2.0-preview.2_${ARCH}.deb"; do
    if [[ -f "$candidate" ]]; then
      DEB="$candidate"
      break
    fi
  done
fi
DEB_ROOT=""
NATIVE_DIR=""
if [[ -n "$DEB" && -f "$DEB" ]]; then
  mkdir -p "$TMP/deb-root"
  if dpkg-deb -x "$DEB" "$TMP/deb-root" >/dev/null 2>&1; then
    DEB_ROOT="$TMP/deb-root"
    echo "package: $DEB"
    echo "package_sha256: $(sha256sum "$DEB" | awk '{print $1}')"
  else
    bad "cannot extract package for native SBOM: $DEB"
  fi
elif [[ -n "${SHERPA_ONNX_LIB_DIR:-}" && -d "${SHERPA_ONNX_LIB_DIR:-}" ]]; then
  NATIVE_DIR="$SHERPA_ONNX_LIB_DIR"
  echo "native dir: $NATIVE_DIR"
fi

if [[ -s "$TMP/metadata.json" ]]; then
  if python3 scripts/supply_chain.py sbom \
    --metadata "$TMP/metadata.json" \
    --lockfile Cargo.lock \
    --native-manifest "$NATIVE_MANIFEST" \
    --deb-root "$DEB_ROOT" \
    --native-dir "$NATIVE_DIR" \
    --commit "$COMMIT" \
    --out "$OUT/sbom.cdx.json"; then
    if python3 - "$OUT/sbom.cdx.json" <<'PY'
import json, sys
sys.path.insert(0, "scripts")
from supply_chain import license_allowed

sbom = json.load(open(sys.argv[1]))
assert sbom["bomFormat"] == "CycloneDX"
assert sbom["specVersion"] == "1.5"
components = sbom["components"]
assert len(components) >= 100, len(components)
names = {component["name"] for component in components}
for required in ("sherpa-onnx", "onnxruntime", "llama.cpp"):
    assert required in names, required
for component in components:
    assert component.get("licenses"), component["name"]
    for entry in component["licenses"]:
        expression = entry.get("expression", "")
        allowed, reason = license_allowed(expression)
        assert allowed, f"{component['name']}: {expression}: {reason}"
PY
    then
      ok "SBOM structure and native components"
    else
      bad "SBOM structure or native components are incomplete"
    fi
    if grep -Fq '"wrone:hash-verified"' "$OUT/sbom.cdx.json"; then
      notrun "native library hashes were not verified against a package"
    fi
    if [[ -n "$DEB_ROOT" ]]; then
      for doc in \
        usr/share/doc/wrone/LICENSE-SHERPA-ONNX \
        usr/share/doc/wrone/LICENSE-ONNXRUNTIME; do
        if [[ -f "$DEB_ROOT/$doc" ]]; then
          ok "package contains $doc"
        else
          bad "package is missing $doc"
        fi
      done
    else
      notrun "native license texts (no package was extracted)"
    fi
  else
    bad "SBOM generation"
  fi
else
  notrun "SBOM (no cargo metadata)"
fi

# ---------------------------------------------------------------------------
# Gate integration

echo
echo "== release and CI integration =="
if grep -Fq 'verify-supply-chain.sh' scripts/release-check.sh; then
  ok "release-check.sh calls the supply-chain gate"
else
  bad "release-check.sh does not call the supply-chain gate"
fi
if grep -Fq 'verify-supply-chain.sh' .github/workflows/ci.yml; then
  ok "CI calls the supply-chain gate"
else
  bad "CI does not call the supply-chain gate"
fi

# A compact machine-readable summary for the card verifier.
python3 - "$OUT" "$PASS" "$FAIL" "$NOT_RUN" <<'PY'
import json, sys
from pathlib import Path
out = Path(sys.argv[1])
summary = {
    "schema": "wrone.supply-chain-gate.v1",
    "pass": int(sys.argv[2]),
    "fail": int(sys.argv[3]),
    "not_run": int(sys.argv[4]),
}
(out / "supply-chain-report.json").write_text(json.dumps(summary, indent=2) + "\n")
PY

echo
echo "RESULT PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
if [[ "$FAIL" -ne 0 ]]; then
  echo "W-026 supply-chain gate FAILED"
  exit 1
fi
if [[ "$NOT_RUN" -ne 0 && "$REQUIRE" -eq 1 ]]; then
  echo "W-026 supply-chain gate is blocked by NOT_RUN checks"
  exit 2
fi
echo "W-026 supply-chain gate PASSED (bounded assertions only)"
exit 0
