#!/usr/bin/env bash
# W-032: pin the two-clean-build reproducibility evidence for the release
# artifact and prove that `dist/wrone_<version>_amd64.deb` is that build.
#
# The release artifact is built at the source/docs commit recorded in the
# release manifest. Evidence-only commits may follow; they must not change
# packaged inputs. This script rebuilds twice from the current tree with the
# manifest's pinned SOURCE_DATE_EPOCH, so committing evidence does not move
# the package bytes. Run it AFTER the final source/docs commit (and after the
# artifact was built at that commit) and BEFORE `release-check.sh --ga`.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARTIFACT="dist/wrone_${VERSION}_amd64.deb"
MANIFEST="dist/wrone-${VERSION}-release-manifest.txt"
OUT="${WRONE_W032_REPRO_DIR:-/tmp/opencode/w032-repro-final}"
EVIDENCE="framework/evidence/W-032/repro"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

[[ -f "$ARTIFACT" ]] || fail \
  "missing $ARTIFACT; build it with scripts/package-deb.sh --reproducible --force"
[[ -f "$MANIFEST" ]] || fail \
  "missing $MANIFEST; run the W-021 release gate after building the artifact"

MANIFEST_COMMIT="$(sed -n 's/^commit: //p' "$MANIFEST" | head -1)"
MANIFEST_SHA="$(sed -n 's/^sha256: //p' "$MANIFEST" | head -1)"
MANIFEST_EPOCH="$(sed -n 's/^source_date_epoch: //p' "$MANIFEST" | head -1)"
[[ "$MANIFEST_COMMIT" =~ ^[0-9a-f]{40}$ ]] || fail \
  "manifest has no valid commit: $MANIFEST_COMMIT"
if [[ -z "$MANIFEST_EPOCH" ]]; then
  MANIFEST_EPOCH="$(git log -1 --format=%ct "$MANIFEST_COMMIT" 2>/dev/null || true)"
fi
[[ "$MANIFEST_EPOCH" =~ ^[0-9]+$ ]] || fail \
  "cannot determine the reproducible build epoch"
export WRONE_SOURCE_DATE_EPOCH="$MANIFEST_EPOCH"
export SOURCE_DATE_EPOCH="$MANIFEST_EPOCH"

ARTIFACT_SHA="$(sha256sum "$ARTIFACT" | awk '{print $1}')"
[[ "$ARTIFACT_SHA" == "$MANIFEST_SHA" ]] || fail \
  "$MANIFEST describes $MANIFEST_SHA but $ARTIFACT is $ARTIFACT_SHA"

git merge-base --is-ancestor "$MANIFEST_COMMIT" HEAD 2>/dev/null \
  || fail "manifest commit $MANIFEST_COMMIT is not an ancestor of HEAD"
DELTA="$(git diff --name-only "$MANIFEST_COMMIT" HEAD \
  | grep -vE '^(framework/evidence/|framework/docs/|tasks/|framework/STATUS\.yaml$|CHANGELOG\.md$|RELEASE-NOTES\.md$|AGENTS\.md$|CAPABILITY_MAP\.md$)' \
  || true)"
if [[ -n "$DELTA" ]]; then
  printf '%s\n' "$DELTA" >&2
  fail "release inputs changed after $MANIFEST_COMMIT; rebuild the artifact"
fi

# dist and framework/evidence may be dirty; the build tree may not.
DIRTY="$(git status --porcelain --untracked-files=all \
  | grep -vE '^(.. )?(framework/evidence/|dist/)' || true)"
if [[ -n "$DIRTY" ]]; then
  printf '%s\n' "$DIRTY" >&2
  fail "product tree is dirty; commit the final source before capture-repro"
fi

COMMIT="$(git rev-parse HEAD)"
rm -rf "$OUT"
mkdir -p "$OUT" "$EVIDENCE"

echo "== manifest commit $MANIFEST_COMMIT, HEAD $COMMIT, version $VERSION =="
echo "== SOURCE_DATE_EPOCH $MANIFEST_EPOCH =="
for n in 1 2; do
  bash scripts/package-deb.sh --reproducible --clean \
    --target-dir "$OUT/target$n" --output "$OUT/build$n.deb" \
    >"$OUT/build$n.log" 2>&1
  tail -3 "$OUT/build$n.log"
done

S1="$(sha256sum "$OUT/build1.deb" | awk '{print $1}')"
S2="$(sha256sum "$OUT/build2.deb" | awk '{print $1}')"
[[ "$S1" == "$S2" ]] || fail "clean builds differ: $S1 vs $S2"
[[ "$S1" == "$ARTIFACT_SHA" ]] || fail \
  "release artifact $ARTIFACT_SHA is not the reproducible build $S1"

printf '%s  wrone_%s_amd64.deb\n' "$S1" "$VERSION" | tee "$EVIDENCE/build-1.sha256"
printf '%s  wrone_%s_amd64.deb\n' "$S2" "$VERSION" | tee "$EVIDENCE/build-2.sha256"
printf '%s  wrone_%s_amd64.deb\n' "$ARTIFACT_SHA" "$VERSION" | tee "$EVIDENCE/artifact.sha256"
cp "$OUT/build1.log" "$OUT/build2.log" "$EVIDENCE/"
{
  echo "date: $(date -Is)"
  echo "manifest_commit: $MANIFEST_COMMIT"
  echo "head_at_capture: $COMMIT"
  echo "version: $VERSION"
  echo "source_date_epoch: $MANIFEST_EPOCH"
  echo "build1_sha256: $S1"
  echo "build2_sha256: $S2"
  echo "artifact_sha256: $ARTIFACT_SHA"
  echo "rustc: $(rustc --version)"
  echo "cargo: $(cargo --version)"
  echo "package_script: scripts/package-deb.sh --reproducible --clean"
} | tee "$EVIDENCE/environment.txt"

echo "PASS: two clean builds are byte-identical and match $ARTIFACT ($ARTIFACT_SHA)"
