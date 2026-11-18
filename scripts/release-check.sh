#!/usr/bin/env bash
# W-021 release gate (preview or GA), with the W-030 signature stage.
#
# The W-021 card script derives the channel from the workspace version:
# preview/rc versions retain the preview release-note contract, while a bare
# 1.0.0 requires the GA channel marker and writes channel: ga into the
# manifest. W-032 still owns the full GA acceptance gate.
#
# Runs the full automated gate (which builds the real .deb), then checks the
# freshly built artifact with the W-026 supply-chain gate. The supply-chain
# gate must run after W-021 because it inspects dist/wrone_${VERSION}_amd64.deb,
# including the native license texts that W-021 packages.
#
# W-030 signing runs after W-021/W-026 because both gates rewrite SHA256SUMS
# and the release manifest. Set WRONE_SIGNING_KEY to sign and verify the
# artifact; --require-signature makes a missing key a failure (GA). --ga also
# runs the two-clean-build reproducibility gate and requires a reproducible
# provenance record.
#
# release-check refuses to attest a stale artifact: if dist/ already has a
# manifest for the same bytes but a different source commit, rebuild the
# package first. --allow-historical-artifact exists only for inspecting a
# published preview and is rejected with --ga.
#
# Manual desktop checks are intentionally out of scope and are listed as GA
# blockers in RELEASE-NOTES.md. They must never be reported as PASS here.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

REQUIRE_SIGNATURE=0
GA=0
ALLOW_HISTORICAL=0
for arg in "$@"; do
  case "$arg" in
    --require-signature) REQUIRE_SIGNATURE=1 ;;
    --ga)
      GA=1
      REQUIRE_SIGNATURE=1
      ;;
    --allow-historical-artifact) ALLOW_HISTORICAL=1 ;;
    -h|--help)
      sed -n '2,24p' "$0"
      exit 0
      ;;
    *) echo "release-check: unknown argument: $arg" >&2; exit 2 ;;
  esac
done

if [[ "$GA" -eq 1 && "$ALLOW_HISTORICAL" -eq 1 ]]; then
  echo "release-check: --ga cannot be combined with --allow-historical-artifact" >&2
  exit 2
fi

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
ARCH="$(dpkg --print-architecture)"
DEB="$ROOT/dist/wrone_${VERSION}_${ARCH}.deb"
MANIFEST="$ROOT/dist/wrone-${VERSION}-release-manifest.txt"
if [[ ! -f "$DEB" ]]; then
  echo "release-check: expected release artifact is missing: $DEB" >&2
  exit 1
fi

# A manifest whose sha256 matches the artifact but whose commit differs from
# HEAD describes an older build. Running W-021 over it would rewrite the
# manifest with the current commit and create false provenance.
if [[ "$ALLOW_HISTORICAL" -eq 0 && -f "$MANIFEST" ]]; then
  DEB_SHA="$(sha256sum "$DEB" | awk '{print $1}')"
  MANIFEST_SHA="$(sed -n 's/^sha256: //p' "$MANIFEST" | head -1)"
  MANIFEST_COMMIT="$(sed -n 's/^commit: //p' "$MANIFEST" | head -1)"
  if [[ "$DEB_SHA" == "$MANIFEST_SHA" && "$MANIFEST_COMMIT" != "$(git -C "$ROOT" rev-parse HEAD)" ]]; then
    echo "release-check: the artifact is from commit $MANIFEST_COMMIT, not HEAD;" >&2
    echo "  rebuild it before attesting provenance, or pass --allow-historical-artifact" >&2
    echo "  for a published preview (never with --ga)" >&2
    exit 1
  fi
fi

echo "== W-021 release-candidate gate =="
bash "$ROOT/scripts/verify-card.sh" W-021

echo
echo "== W-026 supply-chain gate (fresh release artifact) =="
if ! WRONE_SUPPLY_DEB="$DEB" bash "$ROOT/scripts/verify-supply-chain.sh" --require; then
  echo "release-check: supply-chain gate did not pass" >&2
  exit 1
fi

echo
echo "== W-030 two-clean-build reproducibility gate =="
if [[ "$GA" -eq 1 ]]; then
  WRONE_REPRODUCIBLE=1 bash "$ROOT/framework/evidence/W-030/verify.sh" \
    --require-signature
else
  echo "NOT_RUN W-030 two-clean-build check (pass --ga for the GA release gate)"
fi

echo
echo "== W-030 release signatures =="
if [[ -n "${WRONE_SIGNING_KEY:-}" ]]; then
  W030_ARGS=(--artifact "$DEB" --require-signature)
  if [[ "$GA" -eq 1 || "${WRONE_REPRODUCIBLE:-0}" == "1" ]]; then
    W030_ARGS+=(--reproducible)
  fi
  bash "$ROOT/framework/evidence/W-030/verify.sh" "${W030_ARGS[@]}"
elif [[ "$REQUIRE_SIGNATURE" -eq 1 ]]; then
  echo "release-check: --require-signature requires WRONE_SIGNING_KEY" >&2
  exit 1
else
  echo "NOT_RUN W-030 release signatures (unsigned preview artifact; set WRONE_SIGNING_KEY or use --ga)"
fi

echo "release-check: PASS"
