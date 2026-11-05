#!/usr/bin/env bash
# W-021 release-candidate gate.
#
# Runs the full automated gate, rebuilds the real .deb, verifies an isolated
# no-sudo install/uninstall, re-runs the real performance baseline and the
# privacy/security audit, then emits checksums and a release manifest.
#
# Manual desktop checks are intentionally out of scope and are listed as GA
# blockers in RELEASE-NOTES.md. They must never be reported as PASS here.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec bash "$ROOT/scripts/verify-card.sh" W-021
