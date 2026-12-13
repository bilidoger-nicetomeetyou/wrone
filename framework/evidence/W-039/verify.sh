#!/usr/bin/env bash
# W-039 gate: uninstaller self-test plus package wiring.
#
# Repo-local and repeatable. The destructive host cleanup lives in
# host-uninstall.sh and is recorded separately in logs/host-uninstall.log.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

fail=0
step() { echo; echo "== $* =="; }
ok() { echo "PASS: $*"; }
bad() { echo "FAIL: $*"; fail=1; }

step "1. uninstaller self-test (throwaway HOME)"
if bash scripts/test-uninstall-user.sh; then
  ok "uninstall-user self-test"
else
  bad "uninstall-user self-test"
fi

step "2. packaging wiring"
grep -Fq 'install -m 0755 scripts/uninstall-user.sh "$STAGE/usr/bin/wrone-uninstall"' \
  scripts/package-deb.sh && ok "deb installs /usr/bin/wrone-uninstall" \
  || bad "package-deb.sh does not install wrone-uninstall"
grep -Fq 'cat >"$STAGE/DEBIAN/postrm"' scripts/package-deb.sh \
  && ok "deb ships a postrm" || bad "package-deb.sh has no postrm"
grep -Fq './usr/bin/wrone-uninstall' scripts/package-deb.sh \
  && ok "contents self-check covers wrone-uninstall" \
  || bad "contents self-check misses wrone-uninstall"

step "3. built package"
DEB="dist/wrone_1.0.1_amd64.deb"
if [[ ! -f "$DEB" ]]; then
  bad "missing $DEB; run scripts/package-deb.sh --force --output $DEB"
else
  echo "package: $DEB"
  echo "sha256: $(sha256sum "$DEB" | cut -d' ' -f1)"
  if dpkg-deb --contents "$DEB" | grep -F './usr/bin/wrone-uninstall' >/dev/null; then
    ok "package contains wrone-uninstall"
  else
    bad "package lacks wrone-uninstall"
  fi
  control="$(mktemp -d /tmp/opencode/wrone-w039-control.XXXXXX)"
  dpkg-deb -e "$DEB" "$control"
  if [[ -f "$control/postrm" ]]; then
    ok "package control archive has postrm"
    if grep -Fq 'per-user state is not owned by apt' "$control/postrm"; then
      ok "postrm explains the per-user leftovers"
    else
      bad "postrm does not mention the per-user leftovers"
    fi
    if grep -Fq 'wrone-uninstall' "$control/postrm" || \
      grep -Fq 'apt remove wrone' "$control/postrm"; then
      ok "postrm names the uninstall path"
    else
      bad "postrm does not name the uninstall path"
    fi
  else
    bad "package control archive has no postrm"
  fi
  rm -rf "$control"
fi

echo
if [[ "$fail" -eq 0 ]]; then
  echo "PASS: W-039 uninstall completeness"
else
  echo "FAIL: W-039 has failing checks"
fi
exit "$fail"
