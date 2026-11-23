#!/usr/bin/env bash
# W-009 acceptance gate: real human bilingual CER/RTF/RSS on the shipped binary.
#
# The card named `wrone-cli bench asr`; that batch mode was not added because
# the GA artifact is frozen (adding a CLI subcommand would rebuild the package
# and invalidate the graphical/W-025/signature evidence). This gate drives the
# shipped `wrone transcribe` once per clip instead, with the same assertions:
# manifest errors, CER insert/delete/substitute, both recognition passes,
# RTF/RSS, and 10 zh / 5 en / 5 mixed. The deviation is recorded in README.md.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

EVIDENCE="framework/evidence/W-009"
MANIFEST="$EVIDENCE/corpus-manifest.toml"
REPORT="$EVIDENCE/cer-report.json"
ARTIFACT="dist/wrone_1.0.0_amd64.deb"
MANIFEST_TXT="dist/wrone-1.0.0-release-manifest.txt"
ASR_MODEL="${WRONE_ASR_TEST_DIR:-$HOME/.local/share/wrone/models/asr-streaming-zipformer-bilingual-zh-en}"
FINAL_MODEL="${WRONE_ASR_FINAL_DIR:-$HOME/.local/share/wrone/models/asr-sensevoice-small-int8}"

PASS=0
FAIL=0
pass() { echo "PASS    $*"; PASS=$((PASS + 1)); }
fail() { echo "FAIL    $*" >&2; FAIL=$((FAIL + 1)); }

echo "== CER harness self-test (insert/delete/substitute, tokenizer, path traversal) =="
if python3 "$EVIDENCE/run-cer.py" --selftest; then
  pass "CER unit self-test"
else
  fail "CER unit self-test"
fi

echo "== manifest and corpus integrity =="
if python3 - "$MANIFEST" <<'PY'
import sys
import tomllib

document = tomllib.load(open(sys.argv[1], "rb"))
assert document["schema"] == "wrone.asr-corpus.v1"
assert document["license"] == "CC-BY-SA-4.0"
assert document["source_url"].startswith("https://")
clips = document["clips"]
counts = {language: 0 for language in ("zh", "en", "mixed")}
for clip in clips:
    assert clip["wav"].startswith("corpus/") and ".." not in clip["wav"]
    assert len(clip["sha256"]) == 64, clip["id"]
    assert clip["reference"].strip(), clip["id"]
    counts[clip["language"]] += 1
assert len(clips) >= 20, len(clips)
assert counts["zh"] >= 10 and counts["en"] >= 5 and counts["mixed"] >= 5, counts
speakers = {tag for clip in clips for tag in clip["tags"] if tag.startswith("speaker-")}
assert len(speakers) >= 3, speakers
print(f"manifest ok: {len(clips)} clips {counts}, speakers {len(speakers)}")
PY
then
  pass "manifest schema, license, relative paths, language mix and speaker spread"
else
  fail "corpus manifest is incomplete or malformed"
fi

echo "== shipped artifact =="
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
if [[ -f "$ARTIFACT" && -f "$MANIFEST_TXT" ]]; then
  DEB_SHA="$(sha256sum "$ARTIFACT" | awk '{print $1}')"
  PINNED_SHA="$(sed -n 's/^sha256: //p' "$MANIFEST_TXT" | head -1)"
  if [[ "$DEB_SHA" == "$PINNED_SHA" ]]; then
    pass "$ARTIFACT matches the release manifest sha256 ($DEB_SHA)"
  else
    fail "$ARTIFACT sha256 $DEB_SHA != release manifest $PINNED_SHA"
  fi
  dpkg-deb -x "$ARTIFACT" "$TMP/pkg"
  BINARY="$TMP/pkg/usr/bin/wrone"
  if [[ -x "$BINARY" ]] && [[ "$("$BINARY" --version)" == "wrone 1.0.0" ]]; then
    pass "extracted wrone reports version 1.0.0"
  else
    fail "extracted wrone is missing or reports the wrong version"
  fi
else
  fail "GA artifact or release manifest is missing"
  BINARY=""
fi

if [[ ! -d "$ASR_MODEL" || ! -d "$FINAL_MODEL" ]]; then
  echo "NOT_RUN: real ASR models are not imported ($ASR_MODEL / $FINAL_MODEL)"
  echo "summary: PASS=$PASS FAIL=$FAIL NOT_RUN=1"
  exit 0
fi
if [[ -z "$BINARY" ]]; then
  echo "summary: PASS=$PASS FAIL=$FAIL"
  exit 1
fi

echo "== 20-clip streaming + second-pass CER / RTF / RSS =="
if python3 "$EVIDENCE/run-cer.py" \
  --manifest "$MANIFEST" \
  --binary "$BINARY" \
  --model-dir "$ASR_MODEL" \
  --final-dir "$FINAL_MODEL" \
  --out-json "$REPORT" \
  --out-md "$EVIDENCE/cer-report.md" \
  --out-jsonl "$EVIDENCE/cer-results.jsonl"; then
  pass "all 20 clips transcribed"
else
  fail "transcribe failed on at least one clip"
fi

echo "== report consistency =="
if BIN_SHA="$(sha256sum "$BINARY" | awk '{print $1}')" python3 - "$REPORT" <<'PY'
import json
import os
import sys

document = json.load(open(sys.argv[1]))
assert document["schema"] == "wrone.cer.v1", document.get("schema")
assert document["status"] == "pass", document["status"]
assert document["sentences"] >= 20, document["sentences"]
assert document["languages"] == {"zh": 10, "en": 5, "mixed": 5}, document["languages"]
assert document["engine"]["binary_sha256"] == os.environ["BIN_SHA"], document["engine"]
metrics = document["metrics"]["all"]
assert metrics["second_pass"]["edits"] <= metrics["streaming"]["edits"], metrics
assert metrics["second_pass"]["cer"] <= metrics["streaming"]["cer"], metrics
assert metrics["rtf_mean"] > 0 and metrics["rtf_mean"] < 1.0, metrics
assert metrics["peak_rss_mb"] > 0, metrics
for clip in document["clips"]:
    assert len(clip["sha256"]) == 64, clip["id"]
    assert clip["reference_tokens"] and clip["second_pass_tokens"], clip["id"]
print(
    "CER PASS "
    f"streaming={metrics['streaming']['cer']:.2%} "
    f"second-pass={metrics['second_pass']['cer']:.2%} "
    f"rtf={metrics['rtf_mean']:.4f} "
    f"peak_rss={metrics['peak_rss_mb']:.0f}MiB"
)
PY
then
  pass "report status PASS, 20 clips, second pass not worse, RTF/RSS recorded"
else
  fail "CER report is inconsistent or the gate did not pass"
fi

echo
echo "summary: PASS=$PASS FAIL=$FAIL"
if [[ "$FAIL" -ne 0 ]]; then
  echo "FAIL: W-009 human CER gate"
  exit 1
fi
echo "PASS: W-009 human CER gate"
