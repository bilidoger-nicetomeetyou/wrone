#!/usr/bin/env bash
# W-025 GA extension: post-reboot autostart and permission check.
# Run inside the test VM after booting the newly installed 1.0.0 package.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
source "$HERE/lib.sh"
start_log reboot-autostart

info "date: $(date -Is)"
info "boot_id: $(cat /proc/sys/kernel/random/boot_id)"
info "uptime: $(uptime -p)"
info "session: $(loginctl show-user "$USER" -p Display --value 2>/dev/null || true)"
info "session_type: $(loginctl show-user "$USER" -p Type --value 2>/dev/null || true)"

for i in $(seq 1 120); do
  daemon_active="$(systemctl --user is-active wrone-daemon.service 2>/dev/null || true)"
  tray_active="$(systemctl --user is-active wrone-tray.service 2>/dev/null || true)"
  [[ "$daemon_active" == "active" && "$tray_active" == "active" ]] && break
  sleep 1
done

version="$(dpkg-query -W -f='${Version}' wrone 2>/dev/null || true)"
info "package_version: $version"
[[ "$version" == "1.0.0" ]] && ok "package version is 1.0.0" || bad "package version is $version"

/usr/bin/wrone --version 2>&1 | tee "$OUT/reboot-wrone-version.log" >/dev/null
grep -Fq "wrone 1.0.0" "$OUT/reboot-wrone-version.log" \
  && ok "installed binary reports wrone 1.0.0" \
  || bad "installed binary does not report wrone 1.0.0"

for unit in wrone-daemon.service wrone-tray.service; do
  enabled="$(systemctl --user is-enabled "$unit" 2>/dev/null || true)"
  active="$(systemctl --user is-active "$unit" 2>/dev/null || true)"
  pid="$(main_pid "$unit")"
  info "$unit enabled=$enabled active=$active MainPID=$pid"
  [[ "$enabled" == "enabled" ]] && ok "$unit is-enabled" || bad "$unit is not enabled"
  [[ "$active" == "active" ]] && ok "$unit is-active" || bad "$unit is not active"
  [[ -n "$pid" && "$pid" != "0" ]] && ok "$unit has a MainPID" || bad "$unit has no MainPID"
done

count="$(proc_count 'wrone daemon --foreground')"
info "daemon_processes=$count"
[[ "$count" == "1" ]] && ok "exactly one daemon process" || bad "daemon process count is $count"
count="$(proc_count 'wrone-tray')"
info "tray_processes=$count"
[[ "$count" == "1" ]] && ok "exactly one tray process" || bad "tray process count is $count"

runtime_mode="$(file_mode /run/user/1000/wrone)"
socket_mode="$(file_mode /run/user/1000/wrone/daemon.sock)"
pid_mode="$(file_mode /run/user/1000/wrone/daemon.pid)"
info "runtime_mode=$runtime_mode socket_mode=$socket_mode pid_mode=$pid_mode"
[[ "$runtime_mode" == "700" ]] && ok "runtime dir is 0700" || bad "runtime dir is $runtime_mode"
[[ "$socket_mode" == "600" ]] && ok "socket is 0600" || bad "socket is $socket_mode"
[[ "$pid_mode" == "600" ]] && ok "pid file is 0600" || bad "pid file is $pid_mode"

if wait_status; then
  ok "wrone status answered after boot"
else
  bad "wrone status did not answer after boot"
fi

summary
