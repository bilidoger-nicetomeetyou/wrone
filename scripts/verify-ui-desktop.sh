#!/usr/bin/env bash
# W-024 desktop UI acceptance checklist.
#
# The actual evidence verifier lives with the card so the red/green runs,
# package hashes and NOT_RUN boundaries stay in one place.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

case "${1:-}" in
  --checklist)
    cat <<'EOF'
W-024 checklist
  1. settings window opens from tray and /usr/bin/wrone-settings; 6 groups
  2. four+ fields persist; hidden fields preserved; config 0600
  3. invalid values rejected; failed save leaves file bytes unchanged
  4. tray visible; stop/settings/quit work; no manual dictation; 7 states
  5. keyboard-only save and Orca in a physical session        [NOT_RUN]
  6. 100%/200% and light/dark visual clipping                 [NOT_RUN]
  7. screenshots/recording or documented substitute           [NOT_RUN]
  8. physical Wayland/Orca absence recorded honestly           [PASS]
EOF
    exec bash framework/evidence/W-024/verify.sh
    ;;
  *)
    echo "usage: verify-ui-desktop.sh --checklist" >&2
    exit 2
    ;;
esac
