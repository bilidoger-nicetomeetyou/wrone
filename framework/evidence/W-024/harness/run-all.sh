#!/usr/bin/env bash
# Run every W-024 screencast case. Output is the machine-readable summary that
# belongs next to the webm/png artifacts.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
"$HERE/screencast.sh" light 1920x1080 light 1 settings
"$HERE/screencast.sh" dark 1920x1080 dark 1 settings
"$HERE/screencast.sh" scale2 2880x1800 light 2 settings
"$HERE/screencast.sh" dark2 2880x1800 dark 2 settings
"$HERE/screencast.sh" error 1920x1080 light 1 error
