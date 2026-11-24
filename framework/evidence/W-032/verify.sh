#!/usr/bin/env bash
# W-032 v1.0.0 GA readiness gate.
#
# This is the card-level completeness check. It does not replace
# `scripts/release-check.sh --ga`: it verifies that the candidate artifact,
# reproducibility evidence, ADR-017 accelerated soak, GA-package graphical
# run, W-025 GA upgrade matrix, W-009 CER, independent security review and GA
# signature are all present and internally consistent. A missing item is
# NOT_RUN and keeps the card open; it is never converted into PASS.
set -uo pipefail
umask 077

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

EVIDENCE="framework/evidence/W-032"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARTIFACT="dist/wrone_${VERSION}_amd64.deb"
PREVIEW_FPR="EEFCD0197069FF4C0EEE7A7590AA0E9B53319422"

PASS=0
FAIL=0
NOT_RUN=0
STATUS=0

pass() { echo "PASS    $*"; PASS=$((PASS + 1)); }
fail() { echo "FAIL    $*" >&2; FAIL=$((FAIL + 1)); STATUS=1; }
not_run() { echo "NOT_RUN $*"; NOT_RUN=$((NOT_RUN + 1)); }
section() { printf '\n== %s ==\n' "$*"; }

section "version and GA documents"
if [[ "$VERSION" == "1.0.0" ]]; then
  pass "workspace version is 1.0.0"
else
  fail "workspace version is ${VERSION:-missing}, expected 1.0.0"
fi
COMPONENT_VERSION="$(sed -n 's:.*<version>\(.*\)</version>.*:\1:p' \
  packaging/wrone-ibus.component.xml | head -1)"
if [[ "$COMPONENT_VERSION" == "$VERSION" ]]; then
  pass "IBus component version matches $VERSION"
else
  fail "IBus component version ${COMPONENT_VERSION:-missing} != $VERSION"
fi
if grep -Fq '<!-- wrone-release-channel: ga -->' RELEASE-NOTES.md; then
  pass "RELEASE-NOTES declares the GA channel"
else
  fail "RELEASE-NOTES is missing the GA channel marker"
fi
if grep -Fq "## [${VERSION}]" CHANGELOG.md; then
  pass "CHANGELOG has the ${VERSION} entry"
else
  fail "CHANGELOG is missing the ${VERSION} entry"
fi

section "release artifact"
DEB_SHA=""
if [[ -f "$ARTIFACT" ]]; then
  DEB_VERSION="$(dpkg-deb --field "$ARTIFACT" Version)"
  DEB_SHA="$(sha256sum "$ARTIFACT" | awk '{print $1}')"
  if [[ "$DEB_VERSION" == "$VERSION" ]]; then
    pass "$ARTIFACT version $VERSION sha256 $DEB_SHA"
  else
    fail "$ARTIFACT has version ${DEB_VERSION:-unknown}, expected $VERSION"
  fi
  CONTENTS="$(dpkg-deb --contents "$ARTIFACT")"
  if grep -Fq './usr/bin/wrone-ibus' <<<"$CONTENTS" \
    && grep -Fq './usr/bin/wrone' <<<"$CONTENTS"; then
    pass "package contains the daemon and IBus engine"
  else
    fail "package is missing usr/bin/wrone or usr/bin/wrone-ibus"
  fi
  if grep -Eq '\.(onnx|gguf|wav)( |$)' <<<"$CONTENTS"; then
    fail "package contains model or audio assets"
  else
    pass "package contains no model/audio assets"
  fi
  MANIFEST="dist/wrone-${VERSION}-release-manifest.txt"
  if [[ -f "$MANIFEST" ]]; then
    MANIFEST_CHANNEL="$(sed -n 's/^channel: //p' "$MANIFEST" | head -1)"
    MANIFEST_SHA="$(sed -n 's/^sha256: //p' "$MANIFEST" | head -1)"
    MANIFEST_COMMIT="$(sed -n 's/^commit: //p' "$MANIFEST" | head -1)"
    [[ "$MANIFEST_CHANNEL" == "ga" ]] \
      && pass "manifest channel is ga" \
      || fail "manifest channel is ${MANIFEST_CHANNEL:-missing}"
    [[ "$MANIFEST_SHA" == "$DEB_SHA" ]] \
      && pass "manifest sha256 matches the artifact" \
      || fail "manifest sha256 does not match the artifact"
    if [[ -n "$MANIFEST_COMMIT" ]] \
      && git merge-base --is-ancestor "$MANIFEST_COMMIT" HEAD 2>/dev/null; then
      # Evidence and narrative docs may be committed after the build. Anything
      # else can change the package (README.md is installed as documentation),
      # so it forces a rebuild instead of being silently attested.
      DELTA="$(git diff --name-only "$MANIFEST_COMMIT" HEAD \
        | grep -vE '^(framework/evidence/|framework/docs/|tasks/|framework/STATUS\.yaml$|CHANGELOG\.md$|RELEASE-NOTES\.md$|AGENTS\.md$|CAPABILITY_MAP\.md$)' \
        || true)"
      if [[ -z "$DELTA" ]]; then
        pass "manifest commit is an ancestor and release inputs are unchanged"
      else
        printf '%s\n' "$DELTA" >&2
        fail "release inputs changed after the manifest commit; rebuild the artifact"
      fi
    else
      fail "manifest commit ${MANIFEST_COMMIT:-missing} is not an ancestor of HEAD"
    fi
  else
    fail "release manifest is missing: $MANIFEST"
  fi
else
  fail "release artifact is missing: $ARTIFACT"
fi

section "W-021 GA release gate"
W021_LOG="$(find framework/evidence/W-021 -maxdepth 1 -name 'verify-*.log' \
  -print 2>/dev/null | sort | tail -1)"
if [[ -n "$W021_LOG" ]] && grep -Fq 'release_channel=ga' "$W021_LOG" \
  && grep -Fq 'W-021 release check: PASS' "$W021_LOG"; then
  pass "latest W-021 log is a GA PASS ($W021_LOG)"
else
  not_run "no latest W-021 GA PASS log"
fi

section "W-026 supply-chain gate"
SBOM="framework/evidence/W-026/audit-latest/sbom.cdx.json"
REPORT="framework/evidence/W-026/audit-latest/supply-chain-report.json"
if [[ -f "$SBOM" && -f "$REPORT" ]] && python3 - "$SBOM" "$REPORT" <<'PY'
import json
import sys

sbom = json.load(open(sys.argv[1]))
report = json.load(open(sys.argv[2]))
version = (sbom.get("metadata") or {}).get("component", {}).get("version")
assert version == "1.0.0", version
assert report.get("pass", 0) >= 12, report
assert report.get("fail") == 0, report
assert report.get("not_run") == 0, report
print(f"SBOM {version}; supply chain PASS={report['pass']} FAIL=0 NOT_RUN=0")
PY
then
  pass "GA SBOM and supply-chain report"
else
  not_run "GA supply-chain evidence is missing or incomplete"
fi

section "reproducible GA build"
REPRO="$EVIDENCE/repro"
if [[ -f "$REPRO/build-1.sha256" && -f "$REPRO/build-2.sha256" \
  && -n "$DEB_SHA" ]]; then
  S1="$(awk '{print $1}' "$REPRO/build-1.sha256")"
  S2="$(awk '{print $1}' "$REPRO/build-2.sha256")"
  if [[ "$S1" == "$S2" && "$S1" == "$DEB_SHA" ]]; then
    pass "two clean builds and the release artifact are byte-identical ($S1)"
  else
    fail "reproducible-build hashes do not match the release artifact"
  fi
else
  not_run "PINNED_REPRO_NOT_RUN: no committed two-build hashes for this artifact"
fi

section "W-028 GA soak (8 h or ADR-017 accelerated)"
SOAK_JSON="$(find framework/evidence/W-028/soak-8h -maxdepth 1 \
  -name 'soak-*.json' -print 2>/dev/null | sort | tail -1)"
SOAK_ADR="framework/docs/adr/ADR-017-accelerated-ga-soak.md"
if [[ -n "$SOAK_JSON" ]]; then
  if python3 framework/evidence/W-028/check_soak.py --min-duration 28800 \
    --min-cycles 200 "$SOAK_JSON"; then
    pass "8 h GA soak artifact satisfies the resource/lifecycle gate"
  else
    fail "8 h GA soak artifact violates the gate"
  fi
elif [[ -f "$SOAK_ADR" ]] \
  && git ls-files --error-unmatch "$SOAK_ADR" >/dev/null 2>&1 \
  && grep -Fq '状态：**Accepted**' "$SOAK_ADR" \
  && grep -Fq '24 770' "$SOAK_ADR" \
  && grep -Fq '2 h' "$SOAK_ADR"; then
  ACCEL_JSON="$(find framework/evidence/W-028/soak-accel -maxdepth 1 \
    -name 'soak-*.json' -print 2>/dev/null | sort | tail -1)"
  if [[ -n "$ACCEL_JSON" ]]; then
    ACCEL_LOG="framework/evidence/W-028/soak-accel/logs/$(basename "${ACCEL_JSON%.json}").daemon.log"
    if python3 framework/evidence/W-028/check_soak.py --min-duration 7200 \
      --min-cycles 24770 "$ACCEL_JSON" \
      && python3 framework/evidence/W-028/check_wallclock.py \
        --json "$ACCEL_JSON" --daemon-log "$ACCEL_LOG"; then
      pass "ADR-017 accelerated soak: 2 h wall clock, >=24,770 cycles, same resource/lifecycle gate"
    else
      fail "ADR-017 accelerated soak artifact violates the resource/cycle/wall-clock gate"
    fi
  else
    not_run "PINNED_SOAK_NOT_RUN: ADR-017 accepted but no completed accelerated soak artifact"
  fi
else
  not_run "PINNED_SOAK_NOT_RUN: no completed 8 h soak artifact and no accepted ADR-017"
fi

section "GA-package graphical VM run"
GJSON="$(find framework/evidence/W-028/graphical/runs -maxdepth 2 \
  -name 'graphical-*.json' -print 2>/dev/null | sort | tail -1)"
if [[ -n "$GJSON" ]] && python3 - "$GJSON" "$VERSION" <<'PY'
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
assert summary.get("pass") == 4 and summary.get("fail") == 0, summary
session = document["session"]
assert session["session_type"] == "wayland", session
assert session["lock_on_suspend"] == "false", session
assert session["wrone_version"] == f"wrone {sys.argv[2]}", session
for name in REQUIRED:
    scenario = document["scenarios"][name]
    assert scenario["status"] == "pass", (name, scenario["status"])
    assert scenario["checks"] and all(c["ok"] is True for c in scenario["checks"]), name
susp = document["scenarios"]["suspend_resume"]["detail"]
assert susp["sleep_s"] >= 2.0, susp["sleep_s"]
print(f"graphical {session['wrone_version']} 4/4, S3 {susp['sleep_s']:.2f}s")
PY
then
  pass "latest graphical run is a GA-package 4/4 PASS ($GJSON)"
else
  not_run "no GA-package graphical run in framework/evidence/W-028/graphical/runs"
fi

section "W-025 GA upgrade/rollback matrix"
W025_GA="framework/evidence/W-025/ga/run/upgrade-matrix.log"
W025_BOOT="framework/evidence/W-025/ga/run/reboot-autostart.log"
W025_JOURNAL="framework/evidence/W-025/ga/run/journal-redaction.log"
w025_ok=1
if [[ -f "$W025_GA" ]]; then
  for marker in \
    'RESULT PASS=' 'FAIL=0' \
    'after-upgrade package version is 1.0.0' \
    'after-downgrade package version is 0.2.0-preview.2' \
    'after-reupgrade package version is 1.0.0' \
    'after-reinstall package version is 1.0.0' \
    'PASS original config bytes restored'; do
    grep -Fq -- "$marker" "$W025_GA" || {
      fail "GA upgrade matrix is missing: $marker"
      w025_ok=0
    }
  done
else
  w025_ok=0
fi
if [[ -f "$W025_BOOT" ]]; then
  grep -Fq 'RESULT PASS=' "$W025_BOOT" && grep -Fq 'FAIL=0' "$W025_BOOT" \
    && grep -Fq 'PASS package version is 1.0.0' "$W025_BOOT" \
    || { fail "GA reboot-autostart evidence is incomplete"; w025_ok=0; }
else
  w025_ok=0
fi
if [[ -f "$W025_JOURNAL" ]]; then
  grep -Fq 'RESULT PASS=' "$W025_JOURNAL" && grep -Fq 'FAIL=0' "$W025_JOURNAL" \
    && grep -Fq 'journal_count[你好]=0' "$W025_JOURNAL" \
    || { fail "GA journal-redaction evidence is incomplete"; w025_ok=0; }
else
  w025_ok=0
fi
if [[ "$w025_ok" -eq 1 ]]; then
  pass "GA upgrade/rollback, reboot-autostart and journal evidence PASS"
else
  not_run "PINNED_W025_NOT_RUN: GA 1.0.0 upgrade/reboot/journal evidence is missing"
fi

section "W-009 human CER"
CER="framework/evidence/W-009/cer-report.json"
CER_ADR="framework/docs/adr/ADR-016-ga-without-human-cer.md"
CER_BIN_SHA=""
if [[ -f "$ARTIFACT" ]]; then
  CER_BIN_SHA="$(dpkg-deb --fsys-tarfile "$ARTIFACT" \
    | tar -xOf - ./usr/bin/wrone 2>/dev/null | sha256sum | awk '{print $1}')"
fi
if [[ -f "$CER" ]] && python3 - "$CER" "$VERSION" "$CER_BIN_SHA" <<'PY'
import json
import sys

report = json.load(open(sys.argv[1]))
assert report.get("schema") == "wrone.cer.v1", report.get("schema")
assert report.get("status") == "pass", report
assert int(report.get("sentences", 0)) >= 20, report
languages = report.get("languages") or {}
assert languages.get("zh", 0) >= 10, languages
assert languages.get("en", 0) >= 5, languages
assert languages.get("mixed", 0) >= 5, languages
metrics = report["metrics"]["all"]
assert metrics["second_pass"]["cer"] <= metrics["streaming"]["cer"], metrics
assert metrics["rtf_mean"] > 0 and metrics["rtf_mean"] < 1.0, metrics
assert metrics["peak_rss_mb"] > 0, metrics
assert report["engine"]["version"] == f"wrone {sys.argv[2]}", report["engine"]
if sys.argv[3]:
    assert report["engine"]["binary_sha256"] == sys.argv[3], report["engine"]
assert report["corpus"]["license"] == "CC-BY-SA-4.0", report["corpus"]
print(
    "human CER report: 20 sentences, "
    f"streaming={metrics['streaming']['cer']:.2%}, "
    f"second-pass={metrics['second_pass']['cer']:.2%}, "
    f"rtf={metrics['rtf_mean']:.4f}, rss={metrics['peak_rss_mb']:.0f}MiB"
)
PY
then
  pass "human bilingual CER report is PASS and matches the GA binary"
elif [[ -f "$CER_ADR" ]] \
  && git ls-files --error-unmatch "$CER_ADR" >/dev/null 2>&1 \
  && grep -Fq '状态：**Accepted**' "$CER_ADR" \
  && grep -Fq '不声称' "$CER_ADR" \
  && grep -Fq 'W-009' "$CER_ADR"; then
  # The ADR is a scope exception, not a CER measurement. Keep the difference
  # explicit so `NOT_RUN` is never reported as a CER PASS.
  pass "ADR-accepted: W-009 remains NOT_RUN and no human CER is claimed (ADR-016)"
else
  not_run "PINNED_CER_NOT_RUN: no 20-sentence human CER report and no accepted ADR-016 exception"
fi

section "independent security review"
SEC_REVIEW="$EVIDENCE/sec-review.md"
SEC_DECISION="$EVIDENCE/sec-review-decision.md"
if [[ -f "$SEC_REVIEW" && -f "$SEC_DECISION" ]]; then
  if grep -Eq '^GA-BLOCKING: *none *$' "$SEC_DECISION"; then
    pass "independent review report and ARCH decision are present"
  else
    fail "ARCH decision does not declare GA-BLOCKING: none"
  fi
elif [[ -f "$SEC_REVIEW" ]]; then
  not_run "independent review report exists but the ARCH decision is missing"
else
  not_run "PINNED_SEC_REVIEW_NOT_RUN: no independent review report"
fi

section "GA signature"
PINNED_FILE="framework/evidence/W-030/ga-key.fingerprint"
PINNED_FPR=""
if [[ -f "$PINNED_FILE" ]]; then
  PINNED_FPR="$(tr -d '[:space:]' <"$PINNED_FILE")"
fi
if [[ -f dist/SHA256SUMS.asc && -f dist/wrone-release-key.asc \
  && -f dist/wrone-release-key.fingerprint ]]; then
  FPR="$(cat dist/wrone-release-key.fingerprint)"
  KEY_UID="$(gpg --batch --with-colons --show-keys dist/wrone-release-key.asc \
    2>/dev/null | awk -F: '$1 == "uid" { print $10; exit }')"
  if [[ -z "$PINNED_FPR" ]]; then
    not_run "PINNED_GA_FINGERPRINT_NOT_RUN: no committed $PINNED_FILE (B-009)"
  elif ! git ls-files --error-unmatch "$PINNED_FILE" >/dev/null 2>&1; then
    not_run "PINNED_GA_FINGERPRINT_NOT_RUN: $PINNED_FILE is not committed"
  elif [[ ! "$PINNED_FPR" =~ ^[0-9A-Fa-f]{40}$ ]]; then
    fail "pinned GA fingerprint is not a 40-hex fingerprint: $PINNED_FPR"
  elif [[ "$FPR" != "$PINNED_FPR" ]]; then
    fail "bundle key $FPR does not match the pinned GA fingerprint $PINNED_FPR"
  elif [[ "$FPR" == "$PREVIEW_FPR" || "$KEY_UID" == *"local preview"* ]]; then
    fail "GA artifact is signed with the preview key (B-009)"
  elif bash scripts/verify-release.sh "$ARTIFACT" \
    --public-key dist/wrone-release-key.asc --fingerprint "$PINNED_FPR" \
    --require-reproducible >"$EVIDENCE/verify-release.log" 2>&1; then
    pass "GA signature and provenance verify against the pinned key ($PINNED_FPR)"
    if bash scripts/verify-release.sh "$ARTIFACT" \
      --public-key dist/wrone-release-key.asc --fingerprint "$PREVIEW_FPR" \
      --require-reproducible >"$EVIDENCE/negative-fingerprint.log" 2>&1; then
      fail "negative test: bundle verified against the preview fingerprint"
    else
      pass "negative test: a different (preview) fingerprint is rejected"
    fi
  else
    fail "GA signature verification failed; see $EVIDENCE/verify-release.log"
  fi
else
  not_run "PINNED_SIGNATURE_NOT_RUN: no GA-signed SHA256SUMS/provenance bundle"
fi

echo
echo "summary: PASS=$PASS FAIL=$FAIL NOT_RUN=$NOT_RUN"
if [[ "$STATUS" -ne 0 ]]; then
  echo "FAIL: W-032 GA gate (see failures above)"
  exit 1
fi
if [[ "$NOT_RUN" -ne 0 ]]; then
  echo "NOT_RUN: W-032 GA gate is not complete; not a GA pass"
  exit 1
fi
echo "PASS: W-032 GA gate"
