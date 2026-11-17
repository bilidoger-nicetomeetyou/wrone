#!/usr/bin/env bash
# W-025: user systemd enable/start, single-instance, permissions and kill -9.
#
# --physical additionally proves logout/login autostart in a real graphical
# session. It must run inside that session (WAYLAND_DISPLAY + session bus).
# After logout the GDM greeter is driven through the QMP input bridge documented
# in framework/evidence/W-023/harness/input-bridge.py. The test-VM password is
# supplied as WRONE_VM_PASSWORD and is never written to the evidence log.
set -uo pipefail

PHYSICAL=0
for arg in "$@"; do
  case "$arg" in
    --physical) PHYSICAL=1 ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done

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

if [[ "$PHYSICAL" == "1" ]]; then
  info
  info "== physical session identity =="
  session_id="$(loginctl list-sessions --no-legend | awk -v u="$(id -un)" '$3==u && $4=="seat0" {print $1; exit}')"
  info "session_id=${session_id:-none}"
  if [[ -z "$session_id" ]]; then
    bad "no graphical seat0 session for $(id -un)"
  else
    loginctl show-session "$session_id" --no-pager | grep -E '^(Id|Type|Class|Active|State|Seat|TTY|Display)=' | tee "$OUT/session-before.txt"
    grep -q '^Type=wayland$' "$OUT/session-before.txt" && ok "session type is wayland" || bad "session is not wayland"
    grep -q '^Active=yes$' "$OUT/session-before.txt" && ok "session is active" || bad "session is not active"
    grep -q '^Class=user$' "$OUT/session-before.txt" && ok "session class is user" || bad "session class is not user"
  fi
  shell_pid="$(pgrep -u "$(id -u)" -f '^/usr/bin/gnome-shell --mode=ubuntu$' | head -1)"
  info "XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-unset} gnome_shell_pid=${shell_pid:-none}"
  [[ "${XDG_SESSION_TYPE:-}" == "wayland" ]] && ok "collector sees XDG_SESSION_TYPE=wayland" || bad "collector is not in the wayland session"
  if [[ -n "$shell_pid" && -S "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/wayland-0" ]]; then
    ok "live gnome-shell and Wayland socket are present"
  else
    bad "no live gnome-shell or Wayland socket"
  fi

  info
  info "== logout / login autostart =="
  old_daemon="$(main_pid wrone-daemon.service)"
  old_tray="$(main_pid wrone-tray.service)"
  info "before logout: session=${session_id:-none} daemon=$old_daemon tray=$old_tray"
  before_since="$(date -Is)"
  before_epoch="$(date +%s)"
  if ! command -v gnome-session-quit >/dev/null 2>&1; then
    bad "gnome-session-quit is not installed"
  else
    ( gnome-session-quit --logout --no-prompt >"$OUT/logout-command.log" 2>&1 & ) || true
    info "logout requested at $before_since"
  fi
  # Wait for the greeter, then type the test-VM password through QMP. This is a
  # physical greeter login: the keyboard events go through the emulated PS/2
  # keyboard, not through the guest session.
  bridge="${WRONE_INPUT_BRIDGE:-10.0.2.2:8877}"
  if [[ -z "${WRONE_VM_PASSWORD:-}" ]]; then
    bad "WRONE_VM_PASSWORD is not set; cannot drive the GDM greeter"
  else
    greeter=""
    for _ in $(seq 1 120); do
      greeter="$(loginctl list-sessions --no-legend 2>/dev/null | awk '$3=="gdm-greeter" && $6=="greeter" {print $1; exit}')"
      if [[ -n "$greeter" ]] && [[ "$(loginctl show-session "$greeter" -p Active --value 2>/dev/null)" == "yes" ]]; then
        break
      fi
      greeter=""
      sleep 0.5
    done
    info "greeter_session=${greeter:-none} input_bridge=$bridge"
    if [[ -n "$greeter" ]]; then
      ok "GDM greeter is active after logout"
      python3 - "$bridge" "$WRONE_VM_PASSWORD" >"$OUT/greeter-login.log" 2>&1 <<'PY'
import json
import socket
import sys
import time

host, port = sys.argv[1].rsplit(":", 1)


def send(keys, redact=False):
    with socket.create_connection((host, int(port)), timeout=10) as sock:
        sock.sendall((json.dumps({"cmd": "keys", "keys": keys}) + "\n").encode())
        reply = json.loads(sock.makefile("rb").readline())
    if not reply.get("ok"):
        detail = "<redacted-test-password>" if redact else keys
        raise SystemExit(f"input bridge rejected {detail}: {reply}")
    print("sent ['<redacted-test-password>']" if redact else f"sent {keys}", flush=True)


send(["shift"])
time.sleep(1.0)
send(["esc"])
time.sleep(0.5)
send(["ret"])
time.sleep(2.5)
send(list(sys.argv[2]), redact=True)
time.sleep(0.5)
send(["ret"])
PY
      cat "$OUT/greeter-login.log"
      if ! grep -q '^sent ' "$OUT/greeter-login.log"; then
        bad "QMP login injection failed"
      else
        ok "QMP keyboard typed the greeter password"
      fi
    else
      bad "GDM greeter did not appear after logout"
    fi
  fi
  new_session=""
  login_seconds="none"
  wait_for_login() {
    local i candidate state class
    for i in $(seq 1 120); do
      candidate="$(loginctl list-sessions --no-legend 2>/dev/null | awk -v u="$(id -un)" '$3==u && $4=="seat0" {print $1; exit}')"
      if [[ -n "$candidate" && "$candidate" != "${session_id:-none}" ]]; then
        state="$(loginctl show-session "$candidate" -p State --value 2>/dev/null || true)"
        class="$(loginctl show-session "$candidate" -p Class --value 2>/dev/null || true)"
        if [[ "$state" == "active" && "$class" == "user" ]]; then
          new_session="$candidate"
          login_seconds="$(awk -v s="$before_epoch" -v e="$(date +%s)" 'BEGIN{printf "%.0f", e-s}')"
          return 0
        fi
      fi
      sleep 0.5
    done
    return 1
  }
  if ! wait_for_login; then
    info "first greeter login attempt did not start a session; retrying"
    if [[ -n "${WRONE_VM_PASSWORD:-}" ]]; then
      python3 - "$bridge" "$WRONE_VM_PASSWORD" >"$OUT/greeter-login-retry.log" 2>&1 <<'PY'
import json
import socket
import sys
import time

host, port = sys.argv[1].rsplit(":", 1)


def send(keys, redact=False):
    with socket.create_connection((host, int(port)), timeout=10) as sock:
        sock.sendall((json.dumps({"cmd": "keys", "keys": keys}) + "\n").encode())
        reply = json.loads(sock.makefile("rb").readline())
    if not reply.get("ok"):
        detail = "<redacted-test-password>" if redact else keys
        raise SystemExit(f"input bridge rejected {detail}: {reply}")
    print("sent ['<redacted-test-password>']" if redact else f"sent {keys}", flush=True)

send(["esc", "esc"])
time.sleep(1.0)
send(["ret"])
time.sleep(2.5)
send(list(sys.argv[2]), redact=True)
time.sleep(0.5)
send(["ret"])
PY
      cat "$OUT/greeter-login-retry.log"
      wait_for_login || true
    fi
  fi
  info "after login: session=${new_session:-none} login_seconds=$login_seconds"
  if [[ -n "$new_session" ]]; then
    ok "GDM autologin created a new graphical session ($login_seconds s)"
    loginctl show-session "$new_session" --no-pager | grep -E '^(Id|Type|Class|Active|State|Seat|TTY|Display)=' | tee "$OUT/session-after.txt"
    grep -q '^Type=wayland$' "$OUT/session-after.txt" && ok "new session type is wayland" || bad "new session is not wayland"
  else
    bad "no new graphical session appeared after logout"
  fi
  new_daemon=""
  autostart_seconds="none"
  for _ in $(seq 1 240); do
    if systemctl --user is-active --quiet wrone-daemon.service \
      && systemctl --user is-active --quiet wrone-tray.service \
      && /usr/bin/wrone status >/dev/null 2>&1; then
      new_daemon="$(main_pid wrone-daemon.service)"
      if [[ -n "$new_daemon" && "$new_daemon" != "0" && "$new_daemon" != "$old_daemon" ]]; then
        autostart_seconds="$(awk -v s="$before_epoch" -v e="$(date +%s)" 'BEGIN{printf "%.0f", e-s}')"
        break
      fi
    fi
    sleep 0.5
  done
  new_tray="$(main_pid wrone-tray.service)"
  info "after login: daemon=${new_daemon:-none} tray=${new_tray:-none} autostart_seconds=$autostart_seconds"
  info "graphical-session.target=$(systemctl --user is-active graphical-session.target 2>&1 || true)"
  systemctl --user is-active graphical-session.target >/dev/null 2>&1 \
    && ok "graphical-session.target is active after login" \
    || bad "graphical-session.target is inactive after login"
  if [[ -n "$new_daemon" && "$new_daemon" != "$old_daemon" ]]; then
    ok "new daemon PID differs from the pre-logout PID"
  else
    bad "daemon PID did not change across logout/login"
  fi
  if [[ -n "$new_tray" && "$new_tray" != "0" && "$new_tray" != "$old_tray" ]]; then
    ok "new tray PID differs from the pre-logout PID"
  else
    bad "tray PID did not change across logout/login"
  fi
  [[ "$(proc_count '^/usr/bin/wrone daemon --foreground$')" == "1" ]] \
    && ok "exactly one daemon after login" \
    || bad "daemon instance count after login is not 1"
  [[ "$(proc_count '^/usr/bin/wrone-tray$')" == "1" ]] \
    && ok "exactly one tray after login" \
    || bad "tray instance count after login is not 1"
  for unit in wrone-daemon.service wrone-tray.service; do
    enabled="$(systemctl --user is-enabled "$unit" 2>&1 || true)"
    info "$unit is-enabled=$enabled"
    [[ "$enabled" == "enabled" ]] && ok "$unit stayed enabled" || bad "$unit is-enabled=$enabled"
  done
  [[ "$(file_mode /run/user/1000/wrone)" == "700" ]] \
    && ok "runtime dir is 0700 after login" \
    || bad "runtime dir mode changed after login"
  [[ "$(file_mode /run/user/1000/wrone/daemon.sock)" == "600" ]] \
    && ok "socket is 0600 after login" \
    || bad "socket mode changed after login"
  notrun "real IBus focus-triggered dictation commit after recovery (belongs to W-023)"
else
  notrun "physical logout/login and graphical-session.target auto-start (VM has no graphical login)"
  notrun "real IBus focus-triggered dictation commit after recovery (belongs to W-023)"
fi
summary
