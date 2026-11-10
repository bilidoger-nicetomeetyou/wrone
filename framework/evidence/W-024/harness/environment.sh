#!/usr/bin/env bash
# Record the VM environment and the installed package contract.
# This VM has no physical graphical login: XDG_SESSION_TYPE=tty is expected.
set -euo pipefail

OUT="${1:-/tmp/w024/pkg/doctor.log}"
mkdir -p "$(dirname "$OUT")"

{
  echo "== environment =="
  lsb_release -ds
  uname -r
  gnome-shell --version
  dpkg-query -W -f='ibus ${Version}\n' ibus
  echo "XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-<unset>}"
  echo "XDG_CURRENT_DESKTOP=${XDG_CURRENT_DESKTOP:-<unset>}"
  echo
  echo "== package =="
  sha256sum /tmp/wrone-w024.deb 2>/dev/null || true
  dpkg-query -W -f='${Package} ${Version} ${Status}\n' wrone
  echo
  echo "== desktop entry scan =="
  if dpkg -L wrone | grep -E 'desktop|applications'; then
    echo "desktop_entry=unexpected"
  else
    echo "desktop_entry=none"
  fi
  echo
  echo "== doctor =="
  timeout 60 /usr/bin/wrone doctor 2>&1
  echo "doctor_exit=$?"
  echo
  echo "== config list =="
  /usr/bin/wrone config list 2>&1
  echo "config_exit=$?"
  echo
  echo "== config file mode =="
  stat -c '%a %U:%G %n' /home/ubuntu/.config/wrone/config.toml
} >"$OUT" 2>&1

cat "$OUT"
