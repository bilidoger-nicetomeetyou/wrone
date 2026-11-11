#!/usr/bin/env bash
# W-021 release-candidate gate.
#
# Runs the full automated gate (which builds the real .deb), then checks the
# freshly built artifact with the W-026 supply-chain gate. The supply-chain
# gate must run after W-021 because it inspects dist/wrone_${VERSION}_amd64.deb,
# including the native license texts that W-021 packages.
#
# Manual desktop checks are intentionally out of scope and are listed as GA
# blockers in RELEASE-NOTES.md. They must never be reported as PASS here.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

echo "== W-021 release-candidate gate =="
bash "$ROOT/scripts/verify-card.sh" W-021

echo
echo "== W-026 supply-chain gate (fresh release artifact) =="
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
ARCH="$(dpkg --print-architecture)"
DEB="$ROOT/dist/wrone_${VERSION}_${ARCH}.deb"
if [[ ! -f "$DEB" ]]; then
  echo "release-check: expected release artifact is missing: $DEB" >&2
  exit 1
fi
if ! WRONE_SUPPLY_DEB="$DEB" bash "$ROOT/scripts/verify-supply-chain.sh" --require; then
  echo "release-check: supply-chain gate did not pass" >&2
  exit 1
fi
echo "release-check: PASS"
