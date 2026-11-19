#!/usr/bin/env bash
# W-021 release-candidate gate. Invoked by scripts/release-check.sh through
# scripts/verify-card.sh, so its full output is preserved in the card log.
set -euo pipefail
umask 077

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
export CARGO_TERM_COLOR=never

WORK="$(mktemp -d /tmp/opencode/w021-release.XXXXXX)"
trap 'rm -rf "$WORK"' EXIT

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

pass() {
  echo "PASS    $*"
}

section() {
  printf '\n== %s ==\n' "$*"
}

need() {
  command -v "$1" >/dev/null 2>&1 || fail "missing required command: $1"
}

for cmd in git cargo rustc dpkg dpkg-deb sha256sum jq python3 readelf; do
  need "$cmd"
done

section "release source tree"
# Evidence and build artifacts are allowed to change while the gate runs.
# Everything else must be committed so the manifest points at a real commit.
DIRTY="$(git status --porcelain --untracked-files=all \
  | grep -vE '^(.. )?(framework/evidence/|dist/)' || true)"
if [[ -n "$DIRTY" ]]; then
  printf '%s\n' "$DIRTY" >&2
  fail "source tree has uncommitted changes outside framework/evidence and dist"
fi
COMMIT="$(git rev-parse HEAD)"
COMMIT_DATE="$(git show -s --format=%cI "$COMMIT")"
SOURCE_DATE_EPOCH_VALUE="${WRONE_SOURCE_DATE_EPOCH:-$(git show -s --format=%ct "$COMMIT")}"
[[ "$SOURCE_DATE_EPOCH_VALUE" =~ ^[0-9]+$ ]] \
  || fail "invalid source_date_epoch: $SOURCE_DATE_EPOCH_VALUE"
pass "source commit $COMMIT ($COMMIT_DATE), reproducible epoch $SOURCE_DATE_EPOCH_VALUE"

section "version and release documents"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[[ -n "$VERSION" ]] || fail "cannot read the workspace version from Cargo.toml"
# Derive the channel from the workspace version. GA releases have no preview
# or rc qualifier; everything else keeps the preview contract below.
if [[ "$VERSION" == *preview* || "$VERSION" == *-rc* || "$VERSION" == *~rc* ]]; then
  CHANNEL=preview
else
  CHANNEL=ga
fi
for file in CHANGELOG.md RELEASE-NOTES.md \
  framework/docs/PROJECT-000/05-release-readiness.md; do
  [[ -s "$file" ]] || fail "missing release document: $file"
done
grep -Fq "## [$VERSION]" CHANGELOG.md \
  || fail "CHANGELOG.md has no entry for $VERSION"
grep -Fq "$VERSION" RELEASE-NOTES.md \
  || fail "RELEASE-NOTES.md does not mention $VERSION"
grep -Fq "已知限制" RELEASE-NOTES.md \
  || fail "RELEASE-NOTES.md has no known-limitations section"
if [[ "$CHANNEL" == preview ]]; then
  grep -Fq "preview" RELEASE-NOTES.md \
    || fail "RELEASE-NOTES.md does not declare the preview channel"
  grep -Fq "不是 GA 发布" RELEASE-NOTES.md \
    || fail "RELEASE-NOTES.md must explicitly say this is not a GA release"
  for id in W-003 W-005 W-009 W-013 W-016 W-017 W-020 W-022; do
    grep -Fq "$id" RELEASE-NOTES.md \
      || fail "RELEASE-NOTES.md does not record the $id limitation"
  done
else
  grep -Fq '<!-- wrone-release-channel: ga -->' RELEASE-NOTES.md \
    || fail "RELEASE-NOTES.md is missing the GA channel marker"
  if grep -Fq "不是 GA 发布" RELEASE-NOTES.md; then
    fail "RELEASE-NOTES.md still says this is not a GA release"
  fi
fi
pass "version $VERSION and $CHANNEL release notes are consistent"

section "full workspace gate"
if ! bash scripts/verify-all.sh 2>&1 | tee "$WORK/verify-all.log"; then
  fail "scripts/verify-all.sh failed"
fi
VERIFY_SUMMARY="$(grep -E '^PASS=[0-9]+ FAIL=0 NOT_RUN=0$' "$WORK/verify-all.log" \
  | tail -n 1)"
[[ -n "$VERIFY_SUMMARY" ]] \
  || { tail -n 50 "$WORK/verify-all.log" >&2; fail "verify-all did not report a clean pass"; }
pass "verify-all passed with no NOT_RUN ($VERIFY_SUMMARY)"

section "package, isolated install and uninstall (W-018)"
if ! bash framework/evidence/W-018/verify.sh 2>&1 | tee "$WORK/w018.log"; then
  fail "W-018 package/install/uninstall gate failed"
fi
grep -Fq "PASS: W-018" "$WORK/w018.log" \
  || { tail -n 60 "$WORK/w018.log" >&2; fail "W-018 did not report PASS"; }
pass "W-018 real .deb, isolated install, reinstall and uninstall passed"

section "real performance baseline (W-019)"
if ! bash framework/evidence/W-019/verify.sh 2>&1 | tee "$WORK/w019.log"; then
  fail "W-019 performance gate failed"
fi
if grep -q '^NOT_RUN:' "$WORK/w019.log"; then
  grep '^NOT_RUN:' "$WORK/w019.log" >&2
  fail "W-019 has unmeasured performance metrics"
fi
grep -Fq "FAIL=0 NOT_RUN=0" "$WORK/w019.log" \
  || { tail -n 60 "$WORK/w019.log" >&2; fail "W-019 did not report a clean pass"; }
jq -e '
  .overall.status == "pass"
  and .overall.not_run == 0
  and .overall.failed == 0
  and .overall.measured == 7
' framework/evidence/W-019/bench-real.json >/dev/null \
  || fail "bench-real.json is not a complete 7/7 pass"
pass "W-019 default-tier performance is 7/7 with no unmeasured budget"

section "privacy and security audit (W-020)"
if ! bash framework/evidence/W-020/verify.sh 2>&1 | tee "$WORK/w020.log"; then
  fail "W-020 privacy/security audit failed"
fi
grep -Fq "PASS=20 FAIL=0 NOT_RUN=0" "$WORK/w020.log" \
  || { tail -n 60 "$WORK/w020.log" >&2; fail "W-020 audit was not 20/20"; }
grep -Fq "W-020 verify.sh: PASS" "$WORK/w020.log" \
  || fail "W-020 did not report PASS"
pass "W-020 privacy/security audit passed 20/20"

section "release artifact"
ARCH="$(dpkg --print-architecture)"
DEB="dist/wrone_${VERSION}_${ARCH}.deb"
[[ -f "$DEB" ]] || fail "missing release artifact: $DEB"
case "$DEB" in
  *+mock*) fail "release artifact is the mock package: $DEB" ;;
esac
[[ "$(dpkg-deb --field "$DEB" Package)" == "wrone" ]] \
  || fail "wrong package name in $DEB"
[[ "$(dpkg-deb --field "$DEB" Version)" == "$VERSION" ]] \
  || fail "wrong package version in $DEB"
[[ "$(dpkg-deb --field "$DEB" Architecture)" == "$ARCH" ]] \
  || fail "wrong package architecture in $DEB"

dpkg-deb --fsys-tarfile "$DEB" | tar -tf - >"$WORK/deb-files.txt"
if grep -Eqi '\.(onnx|gguf|safetensors|pt|wav)$' "$WORK/deb-files.txt"; then
  grep -Ei '\.(onnx|gguf|safetensors|pt|wav)$' "$WORK/deb-files.txt" >&2
  fail "release package contains a model or audio asset"
fi
rm -rf "$WORK/release-package"
dpkg-deb -x "$DEB" "$WORK/release-package"
PKG_BIN="$WORK/release-package/usr/bin/wrone"
readelf -d "$PKG_BIN" | grep -Fq 'libsherpa-onnx-c-api' \
  || fail "packaged binary is not linked against sherpa-onnx"
PKG_RPATH="$(readelf -d "$PKG_BIN" \
  | sed -n 's/.*\(RPATH\|RUNPATH\).*\[\(.*\)\]/\2/p')"
grep -Fq '$ORIGIN/../lib/wrone' <<<"$PKG_RPATH" \
  || fail "packaged binary has no relative RUNPATH for bundled libraries: $PKG_RPATH"
for bin in wrone wrone-ibus wrone-tray wrone-settings; do
  path="$WORK/release-package/usr/bin/$bin"
  [[ -f "$path" ]] || fail "release package is missing usr/bin/$bin"
  rpath="$(readelf -d "$path" \
    | sed -n 's/.*\(RPATH\|RUNPATH\).*\[\(.*\)\]/\2/p')"
  if tr ':' '\n' <<<"$rpath" | grep -q '^/'; then
    fail "release package leaks an absolute RUNPATH in $bin: $rpath"
  fi
done
pass "release package uses only relative RUNPATHs"

(cd dist && sha256sum "$(basename "$DEB")" >SHA256SUMS)
(cd dist && sha256sum -c SHA256SUMS >/dev/null) \
  || fail "SHA256SUMS verification failed"
SHA256="$(sha256sum "$DEB" | awk '{print $1}')"
SIZE_BYTES="$(stat -c %s "$DEB")"
MANIFEST="dist/wrone-${VERSION}-release-manifest.txt"
{
  echo "schema: wrone.release.v1"
  echo "version: $VERSION"
  echo "channel: $CHANNEL"
  echo "architecture: $ARCH"
  echo "commit: $COMMIT"
  echo "commit_date: $COMMIT_DATE"
  echo "source_date_epoch: $SOURCE_DATE_EPOCH_VALUE"
  echo "built_at: $(date -Is)"
  echo "package: $(basename "$DEB")"
  echo "size_bytes: $SIZE_BYTES"
  echo "sha256: $SHA256"
  echo "features: sherpa,llama"
  echo "rustc: $(rustc --version)"
  echo "cargo: $(cargo --version)"
} >"$MANIFEST"
grep -Fq "sha256: $SHA256" "$MANIFEST" \
  || fail "release manifest checksum does not match"
pass "real-engine package $(basename "$DEB") ($SIZE_BYTES bytes, sha256 $SHA256)"

section "release evidence"
EVIDENCE="framework/evidence/W-021"
mkdir -p "$EVIDENCE"
cp dist/SHA256SUMS "$EVIDENCE/SHA256SUMS-$VERSION.txt"
cp "$MANIFEST" "$EVIDENCE/release-manifest-$VERSION.txt"
dpkg-deb --info "$DEB" >"$EVIDENCE/deb-info-$VERSION.txt"
cp "$WORK/deb-files.txt" "$EVIDENCE/deb-files-$VERSION.txt"
pass "checksums, manifest, package metadata and file list copied to $EVIDENCE"

section "GA blockers (out of scope for this automated gate)"
if [[ "$CHANNEL" == preview ]]; then
  cat <<'EOF'
GA_BLOCKER W-003 physical portal hotkey has not been replayed on the real desktop
GA_BLOCKER W-005 real-application IBus commit has not been manually confirmed
GA_BLOCKER W-009 real human CER corpus is missing
GA_BLOCKER W-013 HQ TTS first packet is 8.4-10.4 s, above the 2 s budget
GA_BLOCKER W-022 GTK settings window has no real GNOME Wayland visual/interaction review
GA_BLOCKER W-017 tray screenshot is unavailable under GNOME restrictions
GA_BLOCKER W-020 dependency CVE scan and penetration test are not part of the audit
EOF
else
  echo "GA residual risk and approved NOT_RUN items are owned by W-032"
  echo "W-032 must pass before the v1.0.0 tag; this stage does not attest GA."
fi

echo
echo "release_channel=$CHANNEL"
if [[ "$CHANNEL" == preview ]]; then
  echo "W-021 release check: PASS (preview release candidate, not GA)"
else
  echo "W-021 release check: PASS (GA release build; W-032 still owns the GA gate)"
fi
