#!/usr/bin/env bash
# Install the W-024 package in a disposable VM and record the artifact identity.
# Usage: package-install.sh /path/to/wrone.deb [output-dir]
set -euo pipefail

DEB="${1:?usage: package-install.sh /path/to/wrone.deb [output-dir]}"
OUT="${2:-/tmp/w024/pkg}"
mkdir -p "$OUT"

sha256sum "$DEB" | tee "$OUT/deb.sha256"
sudo dpkg -r wrone >"$OUT/remove.log" 2>&1 || true
sudo dpkg -i "$DEB" >"$OUT/install.log" 2>&1
dpkg-query -W -f='${Package} ${Version} ${Status}\n' wrone | tee "$OUT/query.log"
dpkg -L wrone >"$OUT/files.log"
sha256sum /usr/bin/wrone /usr/bin/wrone-ibus /usr/bin/wrone-tray /usr/bin/wrone-settings \
  | tee "$OUT/binaries.sha256"
/usr/bin/wrone-settings --version | tee "$OUT/settings-version.log"

if dpkg -L wrone | grep -E 'desktop|applications'; then
  echo "desktop_entry=unexpected" >&2
  exit 1
fi
echo "desktop_entry=none" | tee "$OUT/desktop-entry.log"
