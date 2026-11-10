#!/usr/bin/env bash
# W-025: record the VM, package and systemd environment for the matrix.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
source "$HERE/lib.sh"
start_log environment

info "date: $(date -Is)"
info "host: $(hostname)"
info "os: $(lsb_release -ds 2>/dev/null || true)"
info "kernel: $(uname -r)"
info "uid: $(id -u) ($(id -un))"
info "session: XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-<unset>} XDG_CURRENT_DESKTOP=${XDG_CURRENT_DESKTOP:-<unset>}"
info "systemd user manager: $(systemctl --user --version | head -1)"
info "systemd user state: $(systemctl --user is-system-running 2>&1 || true)"
info
info "== package =="
dpkg-query -W -f='${Package} ${Version} ${Status}\n' wrone 2>&1 || true
dpkg -L wrone | grep -E 'systemd/user|/usr/bin/' || true
info
info "== units =="
cat /usr/lib/systemd/user/wrone-daemon.service
info ---
cat /usr/lib/systemd/user/wrone-tray.service
info
info "== config and models =="
stat -c '%a %U:%G %s %n' "$HOME/.config/wrone/config.toml" 2>&1 || true
readlink -f "$HOME/.local/share/wrone/models"/* 2>&1 || true
info
info "== doctor =="
timeout 60 /usr/bin/wrone doctor 2>&1 || true
info "doctor_exit=$?"
info
info "== config list =="
/usr/bin/wrone config list 2>&1 || true
info "config_exit=$?"

summary
