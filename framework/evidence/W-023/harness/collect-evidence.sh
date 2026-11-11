#!/usr/bin/env bash
# Pack the W-023 evidence that lives inside the GNOME Wayland guest.
# Run after the smoke/stress/negative matrices. Screenshots are captured from
# the QMP console separately and copied into media/ on the host.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
source "$ROOT/session-env.sh"

E="${WRONE_EVIDENCE:-$HOME/wrone-evidence}"
L="$E/logs"
M="$E/media"
mkdir -p "$L" "$M"

SESSION_ID=""
for id in $(loginctl list-sessions --no-legend | awk -v u="$(id -un)" '$3==u {print $1}'); do
  type="$(loginctl show-session "$id" -p Type --value 2>/dev/null || true)"
  active="$(loginctl show-session "$id" -p Active --value 2>/dev/null || true)"
  if [[ "$type" == "wayland" && "$active" == "yes" ]]; then
    SESSION_ID="$id"
    break
  fi
done

{
  echo "date: $(date -Is)"
  echo "host: $(hostname)"
  echo "virt: $(systemd-detect-virt 2>/dev/null || echo unknown)"
  uname -a
  echo
  loginctl list-sessions
  if [[ -n "$SESSION_ID" ]]; then
    loginctl show-session "$SESSION_ID" -p Type -p Active -p Seat -p TTY
  fi
  echo
  gnome-shell --version
  ibus version
  echo "XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-unset}"
  echo "WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-unset}"
} >"$L/session.txt"

{
  echo "version: $(dpkg-query -W -f='${Version}' wrone)"
  echo "commit: ${WRONE_COMMIT:-unknown}"
  echo "deb: $HOME/wrone-assets/deb/wrone_0.2.0-preview.2-w023d_amd64.deb"
  sha256sum "$HOME/wrone-assets/deb/wrone_0.2.0-preview.2-w023d_amd64.deb"
  echo
  echo "installed binaries:"
  sha256sum /usr/bin/wrone /usr/bin/wrone-ibus /usr/bin/wrone-tray 2>/dev/null || true
} >"$L/artifact.txt"

{
  echo "ibus engine: $(ibus engine 2>&1 || true)"
  echo "input-sources: $(gsettings get org.gnome.desktop.input-sources sources 2>/dev/null || true)"
  echo "use-global-engine: $(gsettings get org.freedesktop.ibus.general use-global-engine 2>/dev/null || true)"
  echo "engines:"
  ibus list-engine 2>/dev/null | grep -i -A2 -B1 wrone || true
} >"$L/engine.txt"

{
  echo "== dconf dev.wrone.Wrone =="
  dconf dump / 2>/dev/null | grep 'dev\.wrone\.Wrone' || true
  echo "== global-shortcuts applications =="
  gsettings get org.gnome.settings-daemon.global-shortcuts applications 2>/dev/null || true
  echo "== package .desktop entries =="
  dpkg -L wrone 2>/dev/null | grep -E 'applications/.*\.desktop' || true
  echo "== daemon GlobalShortcuts references (6h) =="
  journalctl --user -u wrone-daemon --since '-6 hours' --no-pager 2>/dev/null \
    | grep -i 'GlobalShortcuts' || true
} >"$L/no-global-shortcuts.txt"

journalctl --user -u wrone-daemon --since '-6 hours' --no-pager \
  >"$L/daemon.log" 2>&1 || true
journalctl --user -u wrone-tray --since '-6 hours' --no-pager \
  >"$L/tray.log" 2>&1 || true
# ibus-daemon is spawned by gnome-shell (--panel disable), so its stderr lands
# in the user journal under gnome-shell. GNOME's Wayland text-input
# translate_purpose criticals are expected for PIN/TERMINAL probes and are not
# IBus serialization failures; count everything else.
journalctl --user --since '-6 hours' --no-pager 2>/dev/null \
  | grep 'should not be reached' >"$L/serialization-criticals.txt" || true
{
  echo "total_should_not_be_reached=$(wc -l <"$L/serialization-criticals.txt")"
  echo "gnome_translate_purpose=$(grep -c translate_purpose "$L/serialization-criticals.txt" || true)"
  echo "IBUS_SERIALIZATION_CRITICALS=$(grep -vc translate_purpose "$L/serialization-criticals.txt" || true)"
  echo "source: journalctl --user 'should not be reached', excluding GNOME translate_purpose"
} >"$L/ibus-criticals.txt"

# Keep the raw trace compressed; it is large after 160+ dictation sessions.
if [[ -s "$L/dbus-monitor.log" ]]; then
  gzip -c "$L/dbus-monitor.log" >"$L/dbus-monitor.log.gz"
fi
cp -f "$L/app-insert.jsonl" "$L/app-insert.jsonl" 2>/dev/null || true

echo "evidence packed in $E"
ls -lh "$L" | tail -20
