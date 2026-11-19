#!/usr/bin/env bash
# W-030 release verification.
#
# Verifies the detached OpenPGP signatures first, then SHA256SUMS, the release
# manifest, provenance and SBOM, and finally the package itself. Any missing,
# modified or unsigned file exits non-zero.
#
# Usage:
#   bash scripts/verify-release.sh dist/wrone_1.0.0_amd64.deb \
#     --public-key dist/wrone-release-key.asc \
#     --fingerprint EEFCD0197069FF4C0EEE7A7590AA0E9B53319422
#
# For a release, pin the expected fingerprint. Without one, the script still
# verifies the signature cryptographically, but cannot prove which key should
# have signed the release.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

umask 022

DEB=""
DIST=""
PUBLIC_KEY=""
KEYRING=""
EXPECTED_FPR="${WRONE_RELEASE_FINGERPRINT:-}"
REQUIRE_REPRODUCIBLE=0

die() {
  echo "FAIL: $*" >&2
  exit 1
}

pass() {
  echo "PASS    $*"
}

usage() {
  cat <<'EOF'
usage: verify-release.sh <deb> [--public-key FILE] [--keyring FILE]
                         [--fingerprint FINGERPRINT] [--dist DIR]

  <deb>                  package to verify
  --public-key FILE      import this armored public key into a temporary
                         GnuPG home (recommended for offline verification)
  --keyring FILE         use this keyring with --no-default-keyring
  --fingerprint FPR      require the signatures to come from this fingerprint
                         (or set WRONE_RELEASE_FINGERPRINT)
  --require-reproducible fail unless provenance attests a reproducible build
  --dist DIR             release directory; default: the package directory

Required files next to the package:
  SHA256SUMS, SHA256SUMS.asc
  wrone-<version>-release-manifest.txt and .asc
  wrone-<version>-sbom.cdx.json
  wrone-<version>-provenance.json
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --public-key)
      [[ $# -ge 2 ]] || die "--public-key needs a value"
      PUBLIC_KEY="$2"; shift ;;
    --keyring)
      [[ $# -ge 2 ]] || die "--keyring needs a value"
      KEYRING="$2"; shift ;;
    --fingerprint)
      [[ $# -ge 2 ]] || die "--fingerprint needs a value"
      EXPECTED_FPR="$2"; shift ;;
    --require-reproducible) REQUIRE_REPRODUCIBLE=1 ;;
    --dist)
      [[ $# -ge 2 ]] || die "--dist needs a value"
      DIST="$2"; shift ;;
    -h|--help) usage; exit 0 ;;
    -*) die "unknown argument: $1" ;;
    *)
      [[ -z "$DEB" ]] || die "only one package may be verified"
      DEB="$1" ;;
  esac
  shift
done

[[ -n "$DEB" ]] || { usage >&2; exit 2; }
[[ -f "$DEB" ]] || die "package does not exist: $DEB"
case "$DEB" in
  /*) ;;
  *) DEB="$ROOT/$DEB" ;;
esac
[[ -f "$DEB" ]] || die "package does not exist: $DEB"

if [[ -z "$DIST" ]]; then
  DIST="$(dirname "$DEB")"
else
  case "$DIST" in
    /*) ;;
    *) DIST="$ROOT/$DIST" ;;
  esac
fi
[[ -d "$DIST" ]] || die "release directory does not exist: $DIST"
[[ -z "$PUBLIC_KEY" || -z "$KEYRING" ]] || die \
  "--public-key and --keyring are mutually exclusive"

for cmd in gpg dpkg-deb dpkg sha256sum readelf python3 tar; do
  command -v "$cmd" >/dev/null 2>&1 || die "$cmd is required"
done

VERSION="$(dpkg-deb --field "$DEB" Version)"
ARCH="$(dpkg-deb --field "$DEB" Architecture)"
DEB_BASE="$(basename "$DEB")"
MANIFEST="$DIST/wrone-${VERSION}-release-manifest.txt"
MANIFEST_BASE="$(basename "$MANIFEST")"
SBOM="$DIST/wrone-${VERSION}-sbom.cdx.json"
PROVENANCE="$DIST/wrone-${VERSION}-provenance.json"

case "$VERSION" in
  *+mock*) die "refusing to verify a mock package as a release: $VERSION" ;;
esac

for file in \
  "$DIST/SHA256SUMS" "$DIST/SHA256SUMS.asc" \
  "$MANIFEST" "$MANIFEST.asc" "$SBOM" "$PROVENANCE"; do
  [[ -f "$file" ]] || die "missing release file: $file"
done
[[ "$(dpkg-deb --field "$DEB" Package)" == "wrone" ]] \
  || die "wrong package name in $DEB"
[[ "$ARCH" == "$(dpkg --print-architecture)" ]] \
  || die "package architecture $ARCH does not match this host"

TMP_GNUPGHOME=""
cleanup() {
  [[ -z "$TMP_GNUPGHOME" ]] || rm -rf "$TMP_GNUPGHOME"
  [[ -z "${PKG_ROOT:-}" ]] || rm -rf "$PKG_ROOT"
}
trap cleanup EXIT

GPG_OPTS=(--batch --no-tty)
if [[ -n "$PUBLIC_KEY" ]]; then
  [[ -f "$PUBLIC_KEY" ]] || die "public key does not exist: $PUBLIC_KEY"
  TMP_GNUPGHOME="$(mktemp -d /tmp/opencode/wrone-verify.XXXXXX)"
  chmod 0700 "$TMP_GNUPGHOME"
  GNUPGHOME="$TMP_GNUPGHOME" gpg --batch --import "$PUBLIC_KEY" >/dev/null 2>&1 \
    || die "cannot import $PUBLIC_KEY"
  export GNUPGHOME="$TMP_GNUPGHOME"
elif [[ -n "$KEYRING" ]]; then
  [[ -f "$KEYRING" ]] || die "keyring does not exist: $KEYRING"
  GPG_OPTS+=(--no-default-keyring --keyring "$KEYRING")
fi

verify_signature() {
  local signature="$1" data="$2" label="$3" status fpr
  if ! status="$(gpg "${GPG_OPTS[@]}" --status-fd 1 \
    --verify "$signature" "$data" 2>/dev/null)"; then
    die "signature verification failed: $label"
  fi
  grep -q '^\[GNUPG:\] GOODSIG ' <<<"$status" \
    || die "no valid signature: $label"
  fpr="$(awk '/^\[GNUPG:\] VALIDSIG / { print $3; exit }' <<<"$status")"
  [[ -n "$fpr" ]] || die "no signing fingerprint: $label"
  if [[ -n "$EXPECTED_FPR" && "$fpr" != "$EXPECTED_FPR" ]]; then
    die "$label was signed by $fpr, expected $EXPECTED_FPR"
  fi
  SIGNER_FPR="$fpr"
  pass "signature $label ($fpr)"
}

echo "== signatures =="
verify_signature "$DIST/SHA256SUMS.asc" "$DIST/SHA256SUMS" "SHA256SUMS"
SUMS_SIGNER="$SIGNER_FPR"
verify_signature "$MANIFEST.asc" "$MANIFEST" "$MANIFEST_BASE"
[[ "$SIGNER_FPR" == "$SUMS_SIGNER" ]] \
  || die "SHA256SUMS and manifest were signed by different keys"
FPR="$SIGNER_FPR"

echo "== checksums =="
# Refuse path traversal and malformed entries before handing the file to
# sha256sum. The signed file is still untrusted input at this point.
while IFS= read -r line; do
  [[ -n "$line" ]] || continue
  [[ "$line" =~ ^[0-9a-f]{64}\ \ [A-Za-z0-9][A-Za-z0-9._+-]*$ ]] \
    || die "malformed SHA256SUMS entry: $line"
done <"$DIST/SHA256SUMS"
for required in "$DEB_BASE" "$MANIFEST_BASE" "$(basename "$SBOM")" \
  "$(basename "$PROVENANCE")"; do
  awk -v name="$required" '$2 == name { found = 1 } END { exit found ? 0 : 1 }' \
    "$DIST/SHA256SUMS" \
    || die "SHA256SUMS does not cover $required"
done
(cd "$DIST" && sha256sum --strict -c SHA256SUMS >/dev/null) \
  || die "SHA256SUMS verification failed"
pass "all files match SHA256SUMS"

DEB_SHA="$(sha256sum "$DEB" | awk '{print $1}')"
DEB_SIZE="$(stat -c %s "$DEB")"

echo "== manifest =="
manifest_get() {
  sed -n "s/^$1: //p" "$MANIFEST" | head -1
}
[[ "$(manifest_get schema)" == "wrone.release.v1" ]] \
  || die "unsupported manifest schema"
[[ "$(manifest_get version)" == "$VERSION" ]] \
  || die "manifest version does not match the package"
[[ "$(manifest_get package)" == "$DEB_BASE" ]] \
  || die "manifest package does not match $DEB_BASE"
[[ "$(manifest_get architecture)" == "$ARCH" ]] \
  || die "manifest architecture does not match the package"
[[ "$(manifest_get size_bytes)" == "$DEB_SIZE" ]] \
  || die "manifest size_bytes does not match the package"
[[ "$(manifest_get sha256)" == "$DEB_SHA" ]] \
  || die "manifest sha256 does not match the package"
[[ "$(manifest_get features)" == *sherpa* && "$(manifest_get features)" == *llama* ]] \
  || die "manifest does not declare the real sherpa,llama engine"
[[ "$(manifest_get commit)" =~ ^[0-9a-f]{40}$ ]] \
  || die "manifest has no valid source commit"
[[ -n "$(manifest_get commit_date)" ]] || die "manifest has no commit_date"
MANIFEST_EPOCH="$(manifest_get source_date_epoch)"
if [[ -n "$MANIFEST_EPOCH" && ! "$MANIFEST_EPOCH" =~ ^[0-9]+$ ]]; then
  die "manifest has an invalid source_date_epoch"
fi
pass "manifest $MANIFEST_BASE"

echo "== SBOM and provenance =="
python3 - "$SBOM" "$PROVENANCE" "$VERSION" "$DEB_SHA" "$DEB_SIZE" \
  "$(manifest_get commit)" "$FPR" "$DEB_BASE" "$MANIFEST_BASE" \
  "$REQUIRE_REPRODUCIBLE" "$MANIFEST_EPOCH" <<'PY'
import hashlib
import json
import sys
from pathlib import Path

(sbom_path, provenance_path, version, deb_sha, deb_size, commit, fpr, deb,
 manifest, require_reproducible, manifest_epoch) = sys.argv[1:]
require_reproducible = require_reproducible == "1"
sbom = json.loads(Path(sbom_path).read_text())
assert sbom["bomFormat"] == "CycloneDX"
assert sbom["specVersion"] == "1.5"
assert str(sbom["serialNumber"]).startswith("urn:uuid:")
app = sbom["metadata"]["component"]
assert app["name"] == "wrone"
assert app["version"] == version or version.startswith(app["version"] + "-")
components = sbom["components"]
assert len(components) >= 100, len(components)
names = {component["name"] for component in components}
for required in ("sherpa-onnx", "onnxruntime", "llama.cpp"):
    assert required in names, required

provenance = json.loads(Path(provenance_path).read_text())
assert provenance["schema"] == "wrone.provenance.v1"
assert provenance["package"] == deb
assert provenance["version"] == version
assert provenance["sha256"] == deb_sha
assert provenance["size_bytes"] == int(deb_size)
assert provenance["source_commit"] == commit
assert isinstance(provenance["source_date_epoch"], int)
assert provenance["source_date_epoch"] > 0
if manifest_epoch:
    assert provenance["source_date_epoch"] == int(manifest_epoch)
assert isinstance(provenance["build"]["reproducible"], bool)
if require_reproducible:
    assert provenance["build"]["reproducible"] is True
assert provenance["signing"]["key_fingerprint"] == fpr
assert set(provenance["signing"]["signed_files"]) == {"SHA256SUMS", manifest}
materials = {item["name"]: item["sha256"] for item in provenance["materials"]}
assert materials.get(deb) == deb_sha
print(
    "PASS    SBOM and provenance "
    f"(reproducible={provenance['build']['reproducible']})"
)
PY

echo "== package =="
CONTENTS="$(dpkg-deb --fsys-tarfile "$DEB" | tar -tf -)"
for path in \
  ./usr/bin/wrone \
  ./usr/bin/wrone-daemon \
  ./usr/bin/wrone-ibus \
  ./usr/bin/wrone-tray \
  ./usr/bin/wrone-settings \
  ./usr/lib/systemd/user/wrone-daemon.service \
  ./usr/lib/systemd/user/wrone-tray.service \
  ./usr/share/ibus/component/wrone-ibus.component.xml \
  ./usr/share/wrone/config.toml.example \
  ./usr/share/wrone/daemon.env.example \
  ./usr/share/wrone/models.toml \
  ./usr/lib/wrone/libsherpa-onnx-c-api.so \
  ./usr/lib/wrone/libonnxruntime.so; do
  grep -qxF "$path" <<<"$CONTENTS" || die "package is missing $path"
done
if grep -Eqi '\.(onnx|gguf|safetensors|pt|wav)$' <<<"$CONTENTS"; then
  die "package contains a model or audio asset"
fi

PKG_ROOT="$(mktemp -d /tmp/opencode/wrone-verify-pkg.XXXXXX)"
dpkg-deb -x "$DEB" "$PKG_ROOT"
readelf -d "$PKG_ROOT/usr/bin/wrone" | grep -Fq 'libsherpa-onnx-c-api' \
  || die "packaged wrone is not linked against sherpa-onnx"
RPATH="$(readelf -d "$PKG_ROOT/usr/bin/wrone" \
  | sed -n 's/.*\(RPATH\|RUNPATH\).*\[\(.*\)\]/\2/p')"
grep -Fq '$ORIGIN/../lib/wrone' <<<"$RPATH" \
  || die "packaged wrone has no relative RUNPATH: $RPATH"
for bin in wrone wrone-ibus wrone-tray wrone-settings; do
  bin_path="$PKG_ROOT/usr/bin/$bin"
  [[ -f "$bin_path" ]] || die "package is missing usr/bin/$bin"
  bin_rpath="$(readelf -d "$bin_path" \
    | sed -n 's/.*\(RPATH\|RUNPATH\).*\[\(.*\)\]/\2/p')"
  if tr ':' '\n' <<<"$bin_rpath" | grep -q '^/'; then
    die "package leaks an absolute RUNPATH in $bin: $bin_rpath"
  fi
done
pass "package metadata, engine, RUNPATH and no model assets"

echo
echo "PASS: verify-release $DEB_BASE ($DEB_SIZE bytes, sha256 $DEB_SHA)"
