#!/usr/bin/env bash
# W-030 acceptance gate: reproducible build, detached signatures, tamper tests.
#
# Default mode builds the real sherpa,llama package twice from clean target
# directories, compares the bytes, signs the bundle with the preview key and
# verifies it. `--artifact` skips the rebuild and signs/verifies an existing
# package (used by scripts/release-check.sh after the W-021 gate).
#
# The published preview.2 artifact is never rebuilt or overwritten: the
# default build uses a card-local version and writes to /tmp/opencode.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
export CARGO_TERM_COLOR=never

EVIDENCE="framework/evidence/W-030"
WORK="${WRONE_W030_DIR:-/tmp/opencode/w030-gate}"
MODE=full
ARTIFACT=""
REQUIRE_SIGNATURE=0
SBOM=""
SIGN_REPRODUCIBLE="${WRONE_REPRODUCIBLE:-0}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --artifact)
      [[ $# -ge 2 ]] || { echo "--artifact needs a value" >&2; exit 2; }
      MODE=artifact
      ARTIFACT="$2"
      shift
      ;;
    --sbom)
      [[ $# -ge 2 ]] || { echo "--sbom needs a value" >&2; exit 2; }
      SBOM="$2"
      shift
      ;;
    --require-signature) REQUIRE_SIGNATURE=1 ;;
    --reproducible) SIGN_REPRODUCIBLE=1 ;;
    -h|--help)
      cat <<'EOF'
usage: framework/evidence/W-030/verify.sh [--artifact FILE]
                                          [--sbom FILE]
                                          [--require-signature]
                                          [--reproducible]

  --artifact            sign and verify an existing package instead of
                        running the two clean reproducible builds
  --sbom                SBOM to publish (default: W-026 audit SBOM)
  --require-signature   fail when no signing key/signature is available
  --reproducible        attest a reproducible build in provenance (default
                        for the two-build mode)
EOF
      exit 0
      ;;
    *) echo "W-030 verify: unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

pass() {
  echo "PASS    $*"
}

for cmd in gpg dpkg-deb dpkg sha256sum readelf python3 git cargo; do
  command -v "$cmd" >/dev/null 2>&1 || fail "$cmd is required"
done

mkdir -p "$EVIDENCE" "$WORK"

# release-check can pin the epoch of an artifact that was built at an earlier
# commit. Committing evidence after the build must not change package bytes.
if [[ -n "${WRONE_SOURCE_DATE_EPOCH:-}" ]]; then
  export SOURCE_DATE_EPOCH="$WRONE_SOURCE_DATE_EPOCH"
fi

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[[ -n "$VERSION" ]] || fail "cannot read the workspace version"

# Match W-021: a bare version is GA, a preview/rc qualifier is not.
if [[ "$VERSION" == *preview* || "$VERSION" == *-rc* || "$VERSION" == *~rc* ]]; then
  CHANNEL=preview
else
  CHANNEL=ga
fi

# Pick the W-030 preview key unless the caller supplied one. The private key is
# never read or copied by this script; gpg only reports the fingerprint.
KEY="${WRONE_SIGNING_KEY:-}"
if [[ -z "$KEY" ]]; then
  KEY="$(gpg --list-secret-keys --with-colons 2>/dev/null | awk -F: '
    $1 == "sec" { in_sec = 1; fpr = "" }
    $1 == "fpr" && in_sec { fpr = $10 }
    $1 == "uid" && in_sec && $10 ~ /wrone@example\.invalid/ && fpr != "" {
      print fpr; exit
    }' || true)"
fi

# GA trust anchor must be pinned outside the signed bundle. The committed
# fingerprint is the out-of-band root; an environment override is allowed for
# the key ceremony, but W-032 requires the committed file before GA.
PINNED_FPR="${WRONE_RELEASE_FINGERPRINT:-}"
if [[ -z "$PINNED_FPR" && -f framework/evidence/W-030/ga-key.fingerprint ]]; then
  PINNED_FPR="$(tr -d '[:space:]' <framework/evidence/W-030/ga-key.fingerprint)"
fi

# The local preview key is not a GA trust anchor (B-009). Refuse it rather
# than producing a v1.0.0 artifact whose provenance claims GA with a preview
# identity.
KEY_FPR=""
if [[ "$CHANNEL" == ga && -n "$KEY" ]]; then
  KEY_UID="$(gpg --batch --with-colons --list-keys "$KEY" 2>/dev/null \
    | awk -F: '$1 == "uid" { print $10; exit }')"
  if [[ "$KEY_UID" == *"local preview"* || "$KEY_UID" == *"wrone@example.invalid"* ]]; then
    fail "GA signing requires a non-preview key (B-009); refusing: $KEY_UID"
  fi
  KEY_FPR="$(gpg --batch --with-colons --fingerprint "$KEY" 2>/dev/null \
    | awk -F: '$1 == "fpr" { print $10; exit }')"
  [[ -n "$KEY_FPR" ]] || fail "cannot resolve the signing key fingerprint: $KEY"
  [[ -n "$PINNED_FPR" ]] || fail \
    "GA signing requires a pinned release fingerprint (B-009); set WRONE_RELEASE_FINGERPRINT or commit framework/evidence/W-030/ga-key.fingerprint"
  [[ "$KEY_FPR" == "$PINNED_FPR" ]] || fail \
    "signing key $KEY_FPR does not match the pinned GA fingerprint $PINNED_FPR"
fi

sign_bundle() {
  local deb="$1"
  local dist
  local -a args verify_args
  dist="$(dirname "$deb")"
  args=(--deb "$deb" --key "$KEY" --channel "$CHANNEL")
  [[ -z "$SBOM" ]] || args+=(--sbom "$SBOM")
  if [[ "$SIGN_REPRODUCIBLE" -eq 1 ]]; then
    args+=(--reproducible)
  fi
  bash scripts/sign-release.sh "${args[@]}" >"$WORK/sign.log" 2>&1 \
    || { cat "$WORK/sign.log" >&2; fail "sign-release failed"; }
  local bundle_fpr expected_fpr
  bundle_fpr="$(cat "$dist/wrone-release-key.fingerprint")"
  expected_fpr="$bundle_fpr"
  if [[ "$CHANNEL" == ga ]]; then
    [[ -n "$PINNED_FPR" ]] || fail "GA verification requires a pinned fingerprint"
    [[ "$bundle_fpr" == "$PINNED_FPR" ]] || fail \
      "bundle key $bundle_fpr does not match the pinned GA fingerprint $PINNED_FPR"
    expected_fpr="$PINNED_FPR"
  fi
  verify_args=(--public-key "$dist/wrone-release-key.asc"
    --fingerprint "$expected_fpr")
  if [[ "$SIGN_REPRODUCIBLE" -eq 1 ]]; then
    verify_args+=(--require-reproducible)
  fi
  bash scripts/verify-release.sh "$deb" "${verify_args[@]}" \
    >"$WORK/verify-release.log" 2>&1 \
    || { cat "$WORK/verify-release.log" >&2; fail "verify-release failed"; }
  pass "signed and verified $(basename "$deb")"
}

prepare_manifest() {
  local deb="$1" dist="$2" version="$3"
  local sha size commit commit_date
  sha="$(sha256sum "$deb" | awk '{print $1}')"
  size="$(stat -c %s "$deb")"
  commit="$(git rev-parse HEAD)"
  commit_date="$(git log -1 --format=%cI)"
  cat >"$dist/wrone-${version}-release-manifest.txt" <<EOF
schema: wrone.release.v1
version: $version
channel: $CHANNEL
architecture: $(dpkg --print-architecture)
commit: $commit
commit_date: $commit_date
source_date_epoch: $SOURCE_DATE_EPOCH_VALUE
built_at: $(date -Is)
package: $(basename "$deb")
size_bytes: $size
sha256: $sha
features: sherpa,llama
rustc: $(rustc --version)
cargo: $(cargo --version)
EOF
}

tamper_deb() {
  python3 - "$PWD/wrone_${PKG_VERSION}_amd64.deb" <<'PY'
import sys
path = sys.argv[1]
data = bytearray(open(path, "rb").read())
index = len(data) // 2
data[index] ^= 0xFF
open(path, "wb").write(data)
PY
}

tamper_sums() {
  printf 'deadbeef  extra\n' >>SHA256SUMS
}

tamper_manifest() {
  printf 'tampered: yes\n' >>"wrone-${PKG_VERSION}-release-manifest.txt"
}

tamper_signature() {
  python3 - "$PWD/SHA256SUMS.asc" <<'PY'
import sys
path = sys.argv[1]
data = open(path, "rb").read()
start = data.index(b"\n\n") + 2
replacement = b"A" if data[start:start + 1] != b"A" else b"B"
open(path, "wb").write(data[:start] + replacement + data[start + 1:])
PY
}

tamper_sbom() {
  printf ' ' >>"wrone-${PKG_VERSION}-sbom.cdx.json"
}

tamper_provenance() {
  rm -f "wrone-${PKG_VERSION}-provenance.json"
}

tamper_case() {
  local name="$1" expected="$2" action="$3"
  local dir="$WORK/tamper/$name"
  rm -rf "$dir"
  mkdir -p "$dir"
  cp -a "$WORK/bundle/." "$dir/"
  ( cd "$dir" && "$action" )
  if bash scripts/verify-release.sh "$dir/wrone_${PKG_VERSION}_amd64.deb" \
    --public-key "$dir/wrone-release-key.asc" \
    --fingerprint "$(cat "$dir/wrone-release-key.fingerprint")" \
    >"$dir/verify.log" 2>&1; then
    fail "tamper case '$name' unexpectedly passed verification"
  fi
  grep -q "$expected" "$dir/verify.log" \
    || { cat "$dir/verify.log" >&2; fail "tamper case '$name' did not report $expected"; }
  echo "PASS    tamper: $name rejected ($expected)"
}

run_tamper_tests() {
  mkdir -p "$WORK/tamper"
  tamper_case deb-modified "SHA256SUMS verification failed" tamper_deb
  tamper_case sums-modified "signature verification failed" tamper_sums
  tamper_case manifest-modified "signature verification failed" tamper_manifest
  tamper_case signature-modified "signature verification failed" tamper_signature
  tamper_case sbom-modified "SHA256SUMS verification failed" tamper_sbom
  tamper_case provenance-missing "missing release file" tamper_provenance

  local wrong="$WORK/tamper/wrong-fingerprint"
  rm -rf "$wrong"
  mkdir -p "$wrong"
  cp -a "$WORK/bundle/." "$wrong/"
  if bash scripts/verify-release.sh "$wrong/wrone_${PKG_VERSION}_amd64.deb" \
    --public-key "$wrong/wrone-release-key.asc" \
    --fingerprint 0000000000000000000000000000000000000000 \
    >"$wrong/verify.log" 2>&1; then
    fail "wrong expected fingerprint unexpectedly passed verification"
  fi
  grep -q 'expected 0000000000000000000000000000000000000000' "$wrong/verify.log" \
    || { cat "$wrong/verify.log" >&2; fail "wrong fingerprint was not rejected"; }
  echo "PASS    tamper: wrong-fingerprint rejected"
}

if [[ "$MODE" == "artifact" ]]; then
  [[ -n "$ARTIFACT" ]] || fail "--artifact requires a package"
  case "$ARTIFACT" in
    /*) DEB="$ARTIFACT" ;;
    *) DEB="$ROOT/$ARTIFACT" ;;
  esac
  [[ -f "$DEB" ]] || fail "package does not exist: $DEB"
  PKG_VERSION="$(dpkg-deb --field "$DEB" Version)"
  BUNDLE="$(dirname "$DEB")"
  if [[ -z "$SBOM" ]]; then
    SBOM="framework/evidence/W-026/audit-latest/sbom.cdx.json"
  fi
  if [[ ! -f "$BUNDLE/wrone-${PKG_VERSION}-release-manifest.txt" ]]; then
    fail "release manifest is missing for $PKG_VERSION (run the W-021 gate first)"
  fi
  if [[ -z "$KEY" ]]; then
    if [[ -f "$BUNDLE/SHA256SUMS.asc" && -f "$BUNDLE/wrone-release-key.asc" ]]; then
      EXPECTED_FPR="$(cat "$BUNDLE/wrone-release-key.fingerprint")"
      if [[ "$CHANNEL" == ga ]]; then
        [[ -n "$PINNED_FPR" ]] || fail \
          "GA verification requires a pinned fingerprint (B-009)"
        [[ "$EXPECTED_FPR" == "$PINNED_FPR" ]] || fail \
          "bundle key $EXPECTED_FPR does not match the pinned GA fingerprint $PINNED_FPR"
        EXPECTED_FPR="$PINNED_FPR"
      fi
      bash scripts/verify-release.sh "$DEB" \
        --public-key "$BUNDLE/wrone-release-key.asc" \
        --fingerprint "$EXPECTED_FPR" \
        | tee "$EVIDENCE/verify-release.log"
      pass "existing signatures verified"
      exit 0
    fi
    if [[ "$REQUIRE_SIGNATURE" -eq 1 ]]; then
      fail "no signing key and no existing signatures"
    fi
    echo "NOT_RUN: release signatures (unsigned artifact; set WRONE_SIGNING_KEY or use --require-signature for GA)"
    exit 0
  fi
  sign_bundle "$DEB"
  cp "$WORK/sign.log" "$EVIDENCE/sign.log"
  cp "$WORK/verify-release.log" "$EVIDENCE/verify-release.log"
  exit 0
fi

PKG_VERSION="${WRONE_VERSION:-${VERSION}-w030-local}"
if [[ "$CHANNEL" == ga ]]; then
  # In GA mode the two clean builds must use the release version so their
  # bytes can be compared with the artifact that release-check will sign.
  PKG_VERSION="$VERSION"
fi
SOURCE_DATE_EPOCH_VALUE="${WRONE_SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}"
[[ "$SOURCE_DATE_EPOCH_VALUE" =~ ^[0-9]+$ ]] \
  || fail "invalid source_date_epoch: $SOURCE_DATE_EPOCH_VALUE"
export SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH_VALUE"
export WRONE_SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH_VALUE"
SIGN_REPRODUCIBLE=1

echo "== environment =="
{
  echo "date: $(date -Is)"
  echo "commit: $(git rev-parse HEAD)"
  echo "version: $VERSION"
  echo "package_version: $PKG_VERSION"
  echo "source_date_epoch: $SOURCE_DATE_EPOCH_VALUE"
  echo "rustc: $(rustc --version)"
  echo "cargo: $(cargo --version)"
  echo "dpkg-deb: $(dpkg-deb --version | head -1)"
  echo "gpg: $(gpg --version | head -1)"
  echo "key: ${KEY:-<none>}"
} | tee "$EVIDENCE/environment.txt"

echo "== reproducible clean build 1 =="
rm -rf "$WORK/target1" "$WORK/target2" "$WORK/bundle" "$WORK/build1.deb" "$WORK/build2.deb"
WRONE_VERSION="$PKG_VERSION" bash scripts/package-deb.sh --reproducible --clean \
  --target-dir "$WORK/target1" --output "$WORK/build1.deb" \
  >"$WORK/build1.log" 2>&1 \
  || { tail -80 "$WORK/build1.log" >&2; fail "clean build 1 failed"; }
tail -5 "$WORK/build1.log"

echo "== reproducible clean build 2 =="
WRONE_VERSION="$PKG_VERSION" bash scripts/package-deb.sh --reproducible --clean \
  --target-dir "$WORK/target2" --output "$WORK/build2.deb" \
  >"$WORK/build2.log" 2>&1 \
  || { tail -80 "$WORK/build2.log" >&2; fail "clean build 2 failed"; }
tail -5 "$WORK/build2.log"

SHA1="$(sha256sum "$WORK/build1.deb" | awk '{print $1}')"
SHA2="$(sha256sum "$WORK/build2.deb" | awk '{print $1}')"
printf '%s  wrone_%s_amd64.deb\n' "$SHA1" "$PKG_VERSION" \
  | tee "$EVIDENCE/build-1.sha256"
printf '%s  wrone_%s_amd64.deb\n' "$SHA2" "$PKG_VERSION" \
  | tee "$EVIDENCE/build-2.sha256"
[[ "$SHA1" == "$SHA2" ]] || fail "the two clean builds are not byte-identical"
cmp -s "$WORK/build1.deb" "$WORK/build2.deb" || fail "build1 and build2 differ"
pass "two clean builds are byte-identical ($SHA1)"

if [[ "$CHANNEL" == ga ]]; then
  RELEASE_DEB="$ROOT/dist/wrone_${VERSION}_amd64.deb"
  [[ -f "$RELEASE_DEB" ]] || fail \
    "GA release artifact is missing: $RELEASE_DEB (build it with scripts/package-deb.sh --reproducible --force)"
  RELEASE_SHA="$(sha256sum "$RELEASE_DEB" | awk '{print $1}')"
  [[ "$RELEASE_SHA" == "$SHA1" ]] || fail \
    "release artifact $RELEASE_DEB ($RELEASE_SHA) is not the reproducible build ($SHA1); rebuild it with --reproducible"
  pass "release artifact matches the reproducible build ($RELEASE_SHA)"
fi

echo "== sign and verify bundle =="
mkdir -p "$WORK/bundle"
cp "$WORK/build1.deb" "$WORK/bundle/wrone_${PKG_VERSION}_amd64.deb"
DEB="$WORK/bundle/wrone_${PKG_VERSION}_amd64.deb"
prepare_manifest "$DEB" "$WORK/bundle" "$PKG_VERSION"
if [[ -z "$SBOM" ]]; then
  SBOM="framework/evidence/W-026/audit-latest/sbom.cdx.json"
fi
cp "$SBOM" "$WORK/bundle/wrone-${PKG_VERSION}-sbom.cdx.json"
if [[ -z "$KEY" ]]; then
  if [[ "$REQUIRE_SIGNATURE" -eq 1 ]]; then
    fail "no signing key; set WRONE_SIGNING_KEY"
  fi
  echo "NOT_RUN: release signatures (no signing key in this GnuPG home)"
else
  sign_bundle "$DEB"
  run_tamper_tests | tee "$WORK/tamper.log"
  cp "$WORK/sign.log" "$EVIDENCE/sign.log"
  cp "$WORK/verify-release.log" "$EVIDENCE/verify-release.log"
  cp "$WORK/tamper.log" "$EVIDENCE/tamper.log"
  mkdir -p "$EVIDENCE/bundle"
  cp "$WORK/bundle/wrone-${PKG_VERSION}-release-manifest.txt" "$EVIDENCE/bundle/"
  cp "$WORK/bundle/wrone-${PKG_VERSION}-provenance.json" "$EVIDENCE/bundle/"
  cp "$WORK/bundle/wrone-${PKG_VERSION}-sbom.cdx.json" "$EVIDENCE/bundle/"
  cp "$WORK/bundle/SHA256SUMS" "$WORK/bundle/SHA256SUMS.asc" "$EVIDENCE/bundle/"
  cp "$WORK/bundle/wrone-${PKG_VERSION}-release-manifest.txt.asc" "$EVIDENCE/bundle/"
  cp "$WORK/bundle/wrone-release-key.asc" "$EVIDENCE/bundle/"
  cp "$WORK/bundle/wrone-release-key.fingerprint" "$EVIDENCE/bundle/"
  pass "evidence bundle copied to $EVIDENCE/bundle"
fi

echo "== private key never enters the repository =="
PRIVATE_KEY_PATTERN="-----BEGIN PGP ""PRIVATE KEY BLOCK-----"
if grep -rIl -e "$PRIVATE_KEY_PATTERN" --exclude-dir=.git --exclude-dir=target \
  --exclude-dir=dist "$ROOT" >"$WORK/private-key-scan.txt" 2>/dev/null; then
  cat "$WORK/private-key-scan.txt" >&2
  fail "a private key block was found in the repository"
fi
pass "no private key block in the repository or evidence"

echo
echo "W-030 verify: PASS"
