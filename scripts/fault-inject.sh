#!/usr/bin/env bash
# W-028 fault injection entry point.
#
# Builds a default-feature binary and a real-engine binary, then runs every
# headless fault case in a private sandbox. Missing graphical-VM cases are
# reported as NOT_RUN and never as PASS; pass --graphical-evidence with a
# validated W-028 graphical run to count those four cases.
#
#   bash scripts/fault-inject.sh
#   bash scripts/fault-inject.sh --skip-build --out-dir /tmp/opencode/faults
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec python3 "$ROOT/scripts/fault_inject.py" "$@"
