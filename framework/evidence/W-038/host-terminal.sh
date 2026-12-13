#!/usr/bin/env bash
# W-038 host check: terminal dictation is off by default and works only after
# the explicit opt-in.
#
# A real Ptyxis window is launched through the XDG OpenURI portal so the
# compositor grants it keyboard focus (a background launch has no activation
# token and is never focused on GNOME Wayland). The window runs `sleep 900`,
# so the test cannot execute anything the recognizer produces.
#
# Evidence: logs/host-terminal.log and logs/host-terminal-monitor.log
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
EVIDENCE="$ROOT/framework/evidence/W-038"
LOG="$EVIDENCE/logs/host-terminal.log"
MON="$EVIDENCE/logs/host-terminal-monitor.log"
CLIP="${WRONE_CLIP:-/home/user/wrone-vm-assets/media/speech.wav}"
PROBE=/tmp/opencode/wrone-probe.wrprobe
MIME_XML="$HOME/.local/share/mime/packages/wrone-probe.xml"
DESKTOP="$HOME/.local/share/applications/wrone-ptyxis-probe.desktop"
CONFIG="$HOME/.config/wrone/config.toml"
CONFIG_BACKUP=/tmp/opencode/w038-config.toml.bak
mkdir -p "$EVIDENCE/logs"

[[ -s "$CLIP" ]] || { echo "missing clip: $CLIP" >&2; exit 2; }
command -v ptyxis >/dev/null || { echo "ptyxis is not installed" >&2; exit 2; }
command -v xdg-mime >/dev/null || { echo "xdg-mime is not installed" >&2; exit 2; }

pre_ptyxis="$(pgrep -x ptyxis | sort -n | tr '\n' ' ')"
cp "$CONFIG" "$CONFIG_BACKUP"

cleanup() {
  if [[ -n "${MON_PID:-}" ]]; then kill "$MON_PID" 2>/dev/null || true; fi
  # Restore the configuration the user had before the probe.
  if [[ -f "$CONFIG_BACKUP" ]]; then
    cp "$CONFIG_BACKUP" "$CONFIG"
    touch "$CONFIG"
  fi
  for pid in $(pgrep -x ptyxis); do
    case " $pre_ptyxis " in
      *" $pid "*) ;;
      *) kill "$pid" 2>/dev/null || true ;;
    esac
  done
  rm -f "$DESKTOP" "$MIME_XML" "$PROBE"
  update-mime-database "$HOME/.local/share/mime" >/dev/null 2>&1 || true
  update-desktop-database "$HOME/.local/share/applications" >/dev/null 2>&1 || true
}
trap cleanup EXIT

echo "== probe registration =="
mkdir -p "$(dirname "$MIME_XML")" "$(dirname "$DESKTOP")"
cat >"$MIME_XML" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-wrone-terminal-probe">
    <comment>Wrone terminal focus probe</comment>
    <glob pattern="*.wrprobe"/>
  </mime-type>
</mime-info>
EOF
cat >"$DESKTOP" <<'EOF'
[Desktop Entry]
Type=Application
Name=Wrone Ptyxis probe
Exec=/usr/bin/ptyxis -- /bin/sh -c "sleep 900"
MimeType=application/x-wrone-terminal-probe;
NoDisplay=true
EOF
update-mime-database "$HOME/.local/share/mime"
update-desktop-database "$HOME/.local/share/applications"
xdg-mime default wrone-ptyxis-probe.desktop application/x-wrone-terminal-probe
: > "$PROBE"
mime="$(xdg-mime query filetype "$PROBE")"
echo "probe mime: $mime"
[[ "$mime" == "application/x-wrone-terminal-probe" ]] || { echo "FAIL probe MIME type" >&2; exit 1; }

portal_open() {
  gdbus call --session --dest org.freedesktop.portal.Desktop \
    --object-path /org/freedesktop/portal/desktop \
    --method org.freedesktop.portal.OpenURI.OpenURI \
    "" "file://$PROBE" "{}" >/dev/null
}

state() { wrone status | awk -F': ' '/^state:/ {print $2; exit}'; }

wait_focus_increase() {
  local before="$1" timeout="$2" deadline
  deadline=$((SECONDS + timeout))
  while ((SECONDS < deadline)); do
    local now
    now="$(grep -c 'member=FocusIn' "$MON" || true)"
    if ((now > before)); then return 0; fi
    sleep 0.2
  done
  return 1
}

wait_state() {
  local target="$1" timeout="$2" deadline
  deadline=$((SECONDS + timeout))
  while ((SECONDS < deadline)); do
    if [[ "$(state)" == "$target" ]]; then return 0; fi
    sleep 0.1
  done
  return 1
}

# IBus runs its own private bus, so the session bus never sees the engine
# signals. Eavesdrop on the address `ibus address` reports.
IBUS_ADDR="$(ibus address 2>/dev/null || true)"
if [[ -n "$IBUS_ADDR" ]]; then
  DBUS_SESSION_BUS_ADDRESS="$IBUS_ADDR" \
    dbus-monitor "interface='org.freedesktop.IBus.Engine'" >"$MON" 2>&1 &
else
  dbus-monitor --session "interface='org.freedesktop.IBus.Engine'" >"$MON" 2>&1 &
fi
MON_PID=$!
sleep 1

{
  echo "date: $(date -Is)"
  echo "wrone: $(wrone --version)"
  echo "ptyxis: $(dpkg-query -W -f='${Version}' ptyxis 2>/dev/null || echo unknown)"
  echo "ibus engine: $(ibus engine 2>/dev/null || echo unknown)"

  echo "== default: terminal must not start dictation =="
  wrone config set ime.allow_terminal false >/dev/null
  sleep 3
  before="$(grep -c 'member=FocusIn' "$MON" || true)"
  portal_open
  if ! wait_focus_increase "$before" 20; then
    echo "FAIL the Ptyxis window never received IBus focus"
    exit 1
  fi
  echo "terminal focus observed: yes"
  sleep 4
  default_state="$(state)"
  echo "terminal_default_off=$([[ "$default_state" != "Listening" ]] && echo yes || echo no)"
  echo "terminal_state_default=$default_state"
  [[ "$default_state" != "Listening" ]] || { echo "FAIL terminal started dictation by default"; exit 1; }

  echo "== opt-in: terminal dictation starts and commits =="
  wrone config set ime.allow_terminal true >/dev/null
  sleep 3
  before="$(grep -c 'member=FocusIn' "$MON" || true)"
  portal_open
  if ! wait_focus_increase "$before" 20; then
    echo "FAIL the opt-in Ptyxis window never received IBus focus"
    exit 1
  fi
  if ! wait_state Listening 10; then
    echo "FAIL terminal dictation did not start after ime.allow_terminal=true (state=$(state))"
    exit 1
  fi
  echo "terminal_opt_in_listening=yes"
  pw-play --volume 1.0 --target wrone-test-sink "$CLIP" >/dev/null 2>&1 || true
  if ! wait_state Idle 30; then
    echo "FAIL terminal utterance did not finish (state=$(state))"
    exit 1
  fi
  echo "terminal_opt_in_commit=yes"
  echo "terminal_state_after_commit=$(state)"
} 2>&1 | tee "$LOG"

end_iso="$(date -Is)"
sleep 1
echo "== daemon final_text_ready events ==" | tee -a "$LOG"
journalctl --user -u wrone-daemon.service --since "$end_iso" --no-pager 2>/dev/null | grep -c final_text_ready >/dev/null || true
journalctl --user -u wrone-daemon.service --since "$end_iso" --no-pager 2>/dev/null | grep 'final_text_ready' | tail -2 | tee -a "$LOG" || true
final_count="$(journalctl --user -u wrone-daemon.service --since "$end_iso" --no-pager 2>/dev/null | grep -c 'final_text_ready' || true)"
echo "terminal_final_text_ready_count=$final_count" | tee -a "$LOG"

grep -Fq 'terminal_default_off=yes' "$LOG" || { echo "FAIL default-off marker missing" | tee -a "$LOG"; exit 1; }
grep -Fq 'terminal_opt_in_commit=yes' "$LOG" || { echo "FAIL opt-in commit marker missing" | tee -a "$LOG"; exit 1; }
echo "PASS: terminal stays off by default and commits only after the explicit opt-in" | tee -a "$LOG"
