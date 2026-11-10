#!/usr/bin/env bash
# W-025: user systemd enable/start, single-instance, permissions and kill -9.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
source "$HERE/lib.sh"
start_log systemd

info "date: $(date -Is)"
info "uid: $(id -u)"
info "package: $(dpkg-query -W -f='${Package} ${Version} ${Status}' wrone 2>/dev/null || echo missing)"
info "systemd: $(systemctl --user --version | head -1)"
info "unit hashes:"
sha256sum /usr/lib/systemd/user/wrone-daemon.service /usr/lib/systemd/user/wrone-tray.service || true

info
info "== enable and start =="
systemctl --user daemon-reload
if systemctl --user enable --now wrone-daemon.service wrone-tray.service; then
  ok "enable --now returned success"
else
  bad "enable --now returned failure"
fi
wait_active wrone-daemon.service || bad "daemon did not become active"
wait_active wrone-tray.service || bad "tray did not become active"
wait_socket || bad "daemon socket did not appear"
wait_status || bad "wrone status did not answer"

info
info "== enabled / active contract =="
for unit in wrone-daemon.service wrone-tray.service; do
  enabled="$(systemctl --user is-enabled "$unit" 2>&1 || true)"
  active="$(systemctl --user is-active "$unit" 2>&1 || true)"
  info "$unit is-enabled=$enabled is-active=$active"
  [[ "$enabled" == "enabled" ]] && ok "$unit is-enabled" || bad "$unit is-enabled=$enabled"
  [[ "$active" == "active" ]] && ok "$unit is-active" || bad "$unit is-active=$active"
done

info
info "== ownership, socket and instance count =="
daemon_pid="$(main_pid wrone-daemon.service)"
tray_pid="$(main_pid wrone-tray.service)"
info "daemon MainPID=$daemon_pid tray MainPID=$tray_pid"
if grep -qE '^Uid:[[:space:]]+1000[[:space:]]' "/proc/$daemon_pid/status" 2>/dev/null; then
  ok "daemon runs as uid 1000"
else
  bad "daemon uid is not 1000"
fi
if grep -qE '^Uid:[[:space:]]+1000[[:space:]]' "/proc/$tray_pid/status" 2>/dev/null; then
  ok "tray runs as uid 1000"
else
  bad "tray uid is not 1000"
fi
for path in /run/user/1000/wrone /run/user/1000/wrone/daemon.sock /run/user/1000/wrone/daemon.pid; do
  mode="$(file_mode "$path")"
  info "$path mode=$mode"
done
[[ "$(file_mode /run/user/1000/wrone)" == "700" ]] && ok "runtime dir is 0700" || bad "runtime dir is not 0700"
[[ "$(file_mode /run/user/1000/wrone/daemon.sock)" == "600" ]] && ok "socket is 0600" || bad "socket is not 0600"
[[ "$(file_mode /run/user/1000/wrone/daemon.pid)" == "600" ]] && ok "pid file is 0600" || bad "pid file is not 0600"
daemon_count="$(proc_count '^/usr/bin/wrone daemon --foreground$')"
tray_count="$(proc_count '^/usr/bin/wrone-tray$')"
info "daemon_count=$daemon_count tray_count=$tray_count"
[[ "$daemon_count" == "1" ]] && ok "one daemon instance" || bad "daemon instance count=$daemon_count"
[[ "$tray_count" == "1" ]] && ok "one tray instance" || bad "tray instance count=$tray_count"

info
info "== duplicate start is a no-op =="
before_daemon="$(main_pid wrone-daemon.service)"
before_tray="$(main_pid wrone-tray.service)"
systemctl --user start wrone-daemon.service wrone-tray.service || true
sleep 1
after_daemon="$(main_pid wrone-daemon.service)"
after_tray="$(main_pid wrone-tray.service)"
info "before_daemon=$before_daemon after_daemon=$after_daemon"
info "before_tray=$before_tray after_tray=$after_tray"
[[ "$before_daemon" == "$after_daemon" && "$before_tray" == "$after_tray" ]] \
  && ok "repeated start kept the same MainPIDs" \
  || bad "repeated start changed a MainPID"

info
info "== stop and start =="
stop_started="$(date +%s.%N)"
systemctl --user stop wrone-tray.service wrone-daemon.service
if systemctl --user is-active --quiet wrone-daemon.service; then
  bad "daemon stayed active after stop"
else
  ok "daemon stopped"
fi
stop_seconds="none"
for _ in $(seq 1 60); do
  if [[ "$(proc_count '^/usr/bin/wrone daemon --foreground$')" == "0" ]]; then
    stop_seconds="$(awk -v s="$stop_started" -v e="$(date +%s.%N)" 'BEGIN{printf "%.2f", e-s}')"
    break
  fi
  sleep 0.1
done
info "daemon_exit_seconds=$stop_seconds"
if [[ "$(proc_count '^/usr/bin/wrone daemon --foreground$')" == "0" ]]; then
  ok "no daemon process after stop"
else
  bad "daemon process survived stop"
fi
systemctl --user start wrone-daemon.service wrone-tray.service
wait_active wrone-daemon.service || bad "daemon did not restart"
wait_active wrone-tray.service || bad "tray did not restart"
wait_socket || bad "socket did not return after start"
wait_status || bad "wrone status did not answer after start"
[[ "$(proc_count '^/usr/bin/wrone daemon --foreground$')" == "1" ]] \
  && ok "one daemon after start" \
  || bad "daemon count after start is not 1"
[[ "$(proc_count '^/usr/bin/wrone-tray$')" == "1" ]] \
  && ok "one tray after start" \
  || bad "tray count after start is not 1"

info
info "== kill -9 daemon =="
old_pid="$(main_pid wrone-daemon.service)"
t0="$(date +%s.%N)"
kill -9 "$old_pid"
new_pid=""
process_seconds=""
ready_seconds=""
for _ in $(seq 1 200); do
  now="$(main_pid wrone-daemon.service)"
  if [[ -z "$new_pid" && -n "$now" && "$now" != "0" && "$now" != "$old_pid" ]] \
    && systemctl --user is-active --quiet wrone-daemon.service; then
    new_pid="$now"
    process_seconds="$(awk -v s="$t0" -v e="$(date +%s.%N)" 'BEGIN{printf "%.2f", e-s}')"
  fi
  if [[ -n "$new_pid" ]] && /usr/bin/wrone status >/dev/null 2>&1; then
    ready_seconds="$(awk -v s="$t0" -v e="$(date +%s.%N)" 'BEGIN{printf "%.2f", e-s}')"
    break
  fi
  sleep 0.1
done
info "old_pid=$old_pid new_pid=${new_pid:-none}"
info "process_restart_seconds=${process_seconds:-none}"
info "ipc_ready_seconds=${ready_seconds:-none}"
info "NRestarts=$(systemctl --user show -p NRestarts --value wrone-daemon.service)"
[[ -n "$new_pid" ]] && ok "systemd restarted the daemon after kill -9" || bad "daemon did not restart"
if [[ -n "$process_seconds" ]] && awk -v v="$process_seconds" 'BEGIN{exit !(v <= 5.0)}'; then
  ok "daemon process restarted within 5 s ($process_seconds s)"
else
  bad "daemon process restart took ${process_seconds:-unknown} s"
fi
[[ -n "$ready_seconds" ]] && ok "wrone status answered after restart ($ready_seconds s)" || bad "wrone status did not answer after restart"
[[ "$(file_mode /run/user/1000/wrone)" == "700" ]] && ok "runtime dir still 0700 after restart" || bad "runtime dir mode changed"
[[ "$(file_mode /run/user/1000/wrone/daemon.sock)" == "600" ]] && ok "socket still 0600 after restart" || bad "socket mode changed"

info
info "== kill -9 tray =="
old_tray="$(main_pid wrone-tray.service)"
t0="$(date +%s.%N)"
kill -9 "$old_tray"
new_tray=""
tray_seconds=""
for _ in $(seq 1 200); do
  now="$(main_pid wrone-tray.service)"
  if [[ -n "$now" && "$now" != "0" && "$now" != "$old_tray" ]] \
    && systemctl --user is-active --quiet wrone-tray.service; then
    new_tray="$now"
    tray_seconds="$(awk -v s="$t0" -v e="$(date +%s.%N)" 'BEGIN{printf "%.2f", e-s}')"
    break
  fi
  sleep 0.1
done
info "old_tray=$old_tray new_tray=${new_tray:-none} restart_seconds=${tray_seconds:-none}"
info "tray_NRestarts=$(systemctl --user show -p NRestarts --value wrone-tray.service)"
[[ -n "$new_tray" ]] && ok "systemd restarted the tray after kill -9" || bad "tray did not restart"
if [[ -n "$tray_seconds" ]] && awk -v v="$tray_seconds" 'BEGIN{exit !(v <= 5.0)}'; then
  ok "tray restarted within 5 s ($tray_seconds s)"
else
  bad "tray restart took ${tray_seconds:-unknown} s"
fi

info
info "== final contract =="
systemctl --user is-active wrone-daemon.service wrone-tray.service
/usr/bin/wrone status || bad "final wrone status failed"
[[ "$(proc_count '^/usr/bin/wrone daemon --foreground$')" == "1" ]] \
  && ok "final daemon count is 1" \
  || bad "final daemon count is not 1"
[[ "$(proc_count '^/usr/bin/wrone-tray$')" == "1" ]] \
  && ok "final tray count is 1" \
  || bad "final tray count is not 1"

notrun "physical logout/login and graphical-session.target auto-start (VM has no graphical login)"
notrun "real IBus focus-triggered dictation commit after recovery (belongs to W-023)"
summary
