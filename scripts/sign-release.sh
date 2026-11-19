#!/usr/bin/env bash
# W-030 release signing.
#
# Prepares provenance, writes a deterministic SHA256SUMS covering the package,
# manifest, SBOM and provenance, then creates detached OpenPGP signatures for
# SHA256SUMS and the release manifest. The private key never leaves the user's
# GnuPG home; only the public key and its fingerprint are published.
#
# Usage:
#   bash scripts/sign-release.sh --deb dist/wrone_1.0.0_amd64.deb \
#     --sbom dist/wrone-1.0.0-sbom.cdx.json --key <fingerprint>
#
# The manifest must already exist (the W-021 release gate writes it). Set
# WRONE_SIGNING_KEY instead of --key to avoid putting the fingerprint in shell
# history. The public key is exported as wrone-release-key.asc next to the
# package; commit that file into framework/evidence/W-030/ for the repository.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

umask 022

DEB=""
DIST=""
SBOM=""
KEY="${WRONE_SIGNING_KEY:-}"
CHANNEL="${WRONE_RELEASE_CHANNEL:-}"
SOURCE_DATE_EPOCH_ARG="${WRONE_SOURCE_DATE_EPOCH:-}"
REPRODUCIBLE="${WRONE_REPRODUCIBLE:-0}"

die() {
  echo "sign-release: $*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
usage: sign-release.sh --deb FILE [--sbom FILE] [--key FINGERPRINT]
                       [--dist DIR] [--channel preview|ga]
                       [--source-date-epoch UNIX]

  --deb                 release .deb to sign (required)
  --sbom                CycloneDX SBOM to publish; default: look for
                        <dist>/wrone-<version>-sbom.cdx.json
  --key                 signing key fingerprint or key id; default:
                        $WRONE_SIGNING_KEY
  --dist                release directory; default: the package directory
  --channel             release channel; default: manifest channel or preview
  --source-date-epoch   reproducible-build epoch; default: $SOURCE_DATE_EPOCH
                        or the source commit timestamp
  --reproducible        attest that the package came from a reproducible build
                        (default: false; set WRONE_REPRODUCIBLE=1 instead)

environment:
  WRONE_SIGNING_KEY       signing key fingerprint/key id
  WRONE_RELEASE_CHANNEL   release channel
  WRONE_SOURCE_DATE_EPOCH reproducible-build epoch
  GNUPGHOME               GnuPG home (default: ~/.gnupg)

The script writes:
  <dist>/SHA256SUMS
  <dist>/SHA256SUMS.asc
  <dist>/<manifest>.asc
  <dist>/wrone-<version>-provenance.json
  <dist>/wrone-release-key.asc
  <dist>/wrone-release-key.fingerprint
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --deb)
      [[ $# -ge 2 ]] || die "--deb needs a value"
      DEB="$2"; shift ;;
    --sbom)
      [[ $# -ge 2 ]] || die "--sbom needs a value"
      SBOM="$2"; shift ;;
    --key)
      [[ $# -ge 2 ]] || die "--key needs a value"
      KEY="$2"; shift ;;
    --dist)
      [[ $# -ge 2 ]] || die "--dist needs a value"
      DIST="$2"; shift ;;
    --channel)
      [[ $# -ge 2 ]] || die "--channel needs a value"
      CHANNEL="$2"; shift ;;
    --source-date-epoch)
      [[ $# -ge 2 ]] || die "--source-date-epoch needs a value"
      SOURCE_DATE_EPOCH_ARG="$2"; shift ;;
    --reproducible) REPRODUCIBLE=1 ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
  shift
done

command -v gpg >/dev/null 2>&1 || die "gpg is required"
command -v dpkg-deb >/dev/null 2>&1 || die "dpkg-deb is required"
command -v python3 >/dev/null 2>&1 || die "python3 is required"

[[ -n "$DEB" ]] || die "--deb is required"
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

VERSION="$(dpkg-deb --field "$DEB" Version)"
[[ -n "$VERSION" ]] || die "cannot read the package version"
case "$VERSION" in
  *+mock*) die "refusing to sign a mock package: $VERSION" ;;
esac

DEB_BASE="$(basename "$DEB")"
MANIFEST="$DIST/wrone-${VERSION}-release-manifest.txt"
[[ -f "$MANIFEST" ]] || die \
  "release manifest is missing: $MANIFEST (run the W-021 release gate first)"
MANIFEST_BASE="$(basename "$MANIFEST")"

if [[ -z "$SBOM" ]]; then
  SBOM="$DIST/wrone-${VERSION}-sbom.cdx.json"
else
  case "$SBOM" in
    /*) ;;
    *) SBOM="$ROOT/$SBOM" ;;
  esac
fi
[[ -f "$SBOM" ]] || die \
  "SBOM is missing: $SBOM (pass --sbom or copy the W-026 SBOM into $DIST)"
SBOM_BASE="wrone-${VERSION}-sbom.cdx.json"
if [[ "$(cd "$(dirname "$SBOM")" && pwd)/$(basename "$SBOM")" != "$(cd "$DIST" && pwd)/$SBOM_BASE" ]]; then
  cp -f "$SBOM" "$DIST/$SBOM_BASE"
fi
SBOM="$DIST/$SBOM_BASE"

[[ -n "$KEY" ]] || die \
  "no signing key; pass --key or set WRONE_SIGNING_KEY (see README)"

# Resolve the primary-key fingerprint before writing anything, so a typo or a
# missing secret key fails without leaving a half-signed bundle.
FPR="$(gpg --batch --with-colons --fingerprint "$KEY" 2>/dev/null \
  | awk -F: '$1 == "fpr" { print $10; exit }')"
[[ -n "$FPR" ]] || die "cannot resolve signing key: $KEY"
if ! gpg --batch --list-secret-keys "$FPR" >/dev/null 2>&1; then
  die "the private key for $FPR is not available in this GnuPG home"
fi

COMMIT="$(sed -n 's/^commit: //p' "$MANIFEST" | head -1)"
[[ "$COMMIT" =~ ^[0-9a-f]{40}$ ]] || die "manifest has no valid commit: $COMMIT"
COMMIT_DATE="$(sed -n 's/^commit_date: //p' "$MANIFEST" | head -1)"
[[ -n "$COMMIT_DATE" ]] || die "manifest has no commit_date"
MANIFEST_CHANNEL="$(sed -n 's/^channel: //p' "$MANIFEST" | head -1)"
if [[ -z "$CHANNEL" ]]; then
  CHANNEL="${MANIFEST_CHANNEL:-preview}"
fi

if [[ -z "$SOURCE_DATE_EPOCH_ARG" && -n "${SOURCE_DATE_EPOCH:-}" ]]; then
  SOURCE_DATE_EPOCH_ARG="$SOURCE_DATE_EPOCH"
fi
if [[ -z "$SOURCE_DATE_EPOCH_ARG" ]]; then
  # A manifest written after an evidence-only commit records the epoch of the
  # commit the package was built from, not the manifest commit's timestamp.
  SOURCE_DATE_EPOCH_ARG="$(sed -n 's/^source_date_epoch: //p' "$MANIFEST" | head -1)"
fi
if [[ -z "$SOURCE_DATE_EPOCH_ARG" ]]; then
  SOURCE_DATE_EPOCH_ARG="$(git -C "$ROOT" log -1 --format=%ct "$COMMIT" 2>/dev/null || true)"
fi
[[ "$SOURCE_DATE_EPOCH_ARG" =~ ^[0-9]+$ ]] || die \
  "cannot determine SOURCE_DATE_EPOCH; pass --source-date-epoch"
export SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH_ARG"
export TZ=UTC

PROVENANCE="$DIST/wrone-${VERSION}-provenance.json"
PROVENANCE_BASE="$(basename "$PROVENANCE")"

echo "== provenance: $PROVENANCE_BASE =="
python3 - "$DEB" "$MANIFEST" "$SBOM" "$PROVENANCE" "$FPR" \
  "$SOURCE_DATE_EPOCH_ARG" "$CHANNEL" "$REPRODUCIBLE" <<'PY'
import hashlib
import json
import os
import re
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

deb, manifest, sbom, out, fingerprint, epoch, channel, reproducible = sys.argv[1:]
epoch = int(epoch)
reproducible = reproducible == "1"
package = Path(deb)
manifest_path = Path(manifest)
sbom_path = Path(sbom)


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def field(name: str) -> str:
    match = re.search(rf"^{re.escape(name)}: (.*)$", manifest_path.read_text(), re.M)
    return match.group(1).strip() if match else ""


def version(text: str) -> str:
    try:
        return subprocess.check_output(
            [text, "--version"], text=True, stderr=subprocess.DEVNULL
        ).splitlines()[0]
    except Exception:
        return "unknown"


target = "unknown"
try:
    for line in subprocess.check_output(
        ["rustc", "-vV"], text=True, stderr=subprocess.DEVNULL
    ).splitlines():
        if line.startswith("host: "):
            target = line[len("host: "):]
            break
except Exception:
    pass

materials = [
    {"name": package.name, "sha256": sha256(package)},
    {"name": manifest_path.name, "sha256": sha256(manifest_path)},
    {"name": sbom_path.name, "sha256": sha256(sbom_path)},
]
for extra in ("Cargo.lock", "framework/freeze/FROZEN-baseline.yaml"):
    path = Path(extra)
    if path.is_file():
        materials.append({"name": extra, "sha256": sha256(path)})

data = {
    "schema": "wrone.provenance.v1",
    "package": package.name,
    "version": field("version"),
    "architecture": field("architecture"),
    "sha256": sha256(package),
    "size_bytes": package.stat().st_size,
    "channel": channel,
    "source_commit": field("commit"),
    "commit_date": field("commit_date"),
    "source_date_epoch": epoch,
    "generated_at": datetime.fromtimestamp(epoch, tz=timezone.utc)
    .isoformat()
    .replace("+00:00", "Z"),
    "build": {
        "reproducible": reproducible,
        "command": (
            "scripts/package-deb.sh --reproducible"
            if reproducible
            else "scripts/package-deb.sh"
        ),
        "target": target,
        "path_remap": os.environ.get("WRONE_REMAP_ROOT", "/wrone"),
        "rustc": version("rustc"),
        "cargo": version("cargo"),
        "dpkg_deb": version("dpkg-deb"),
    },
    "materials": sorted(materials, key=lambda item: item["name"]),
    "signing": {
        "scheme": "openpgp-detached-armored",
        "signed_files": ["SHA256SUMS", manifest_path.name],
        "key_fingerprint": fingerprint,
    },
}
out_path = Path(out)
out_path.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n")
print(f"ok: {out_path.name} sha256={sha256(out_path)}")
PY

echo "== checksums: SHA256SUMS =="
(
  cd "$DIST"
  sha256sum -- "$DEB_BASE" "$MANIFEST_BASE" "$SBOM_BASE" "$PROVENANCE_BASE" \
    | sort -k2 >SHA256SUMS
)
grep -Fq "  $DEB_BASE" "$DIST/SHA256SUMS" || die "SHA256SUMS does not cover $DEB_BASE"

echo "== detached signatures =="
gpg --batch --yes --local-user "$FPR" --armor --detach-sign \
  --output "$DIST/SHA256SUMS.asc" "$DIST/SHA256SUMS"
gpg --batch --yes --local-user "$FPR" --armor --detach-sign \
  --output "$MANIFEST.asc" "$MANIFEST"
gpg --batch --armor --export "$FPR" >"$DIST/wrone-release-key.asc"
printf '%s\n' "$FPR" >"$DIST/wrone-release-key.fingerprint"
chmod 0644 "$DIST/SHA256SUMS" "$DIST/SHA256SUMS.asc" "$MANIFEST.asc" \
  "$DIST/wrone-release-key.asc" "$DIST/wrone-release-key.fingerprint" \
  "$PROVENANCE"

echo "== verify with an isolated public keyring =="
TMP_GNUPGHOME="$(mktemp -d "${TMPDIR:-/tmp}/wrone-sign-verify.XXXXXX")"
trap 'rm -rf "$TMP_GNUPGHOME"' EXIT
chmod 0700 "$TMP_GNUPGHOME"
GNUPGHOME="$TMP_GNUPGHOME" gpg --batch --import "$DIST/wrone-release-key.asc" >/dev/null 2>&1
GNUPGHOME="$TMP_GNUPGHOME" gpg --batch --verify \
  "$DIST/SHA256SUMS.asc" "$DIST/SHA256SUMS" >/dev/null 2>&1
GNUPGHOME="$TMP_GNUPGHOME" gpg --batch --verify \
  "$MANIFEST.asc" "$MANIFEST" >/dev/null 2>&1
(cd "$DIST" && sha256sum --strict -c SHA256SUMS >/dev/null)

echo "PASS: signed $DEB_BASE"
echo "fingerprint: $FPR"
echo "public key: $DIST/wrone-release-key.asc"
