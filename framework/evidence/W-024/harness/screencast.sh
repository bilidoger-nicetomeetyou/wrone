#!/usr/bin/env bash
# W-024 nested-shell screencast harness (run inside wrone-vm).
#
# Usage: screencast.sh <name> <WxH> <light|dark> <1|2> [error]
#
# Starts a headless GNOME Shell on a private D-Bus session, optionally applies
# a *real* compositor scale through org.gnome.Mutter.DisplayConfig (GDK_SCALE
# only scales one client and is not evidence), launches the packaged
# wrone-settings, and records a short webm with org.gnome.Shell.Screencast.
# `org.gnome.Shell.Screenshot` is denied in this environment, so video frames
# are extracted on the host with ffmpeg.
set -u
NAME="${1:?usage: screencast.sh <name> <WxH> <light|dark> <1|2> [error]}"
GEOM="${2:?geometry, for example 2880x1800}"
THEME="${3:-light}"
SCALE="${4:-1}"
MODE="${5:-settings}"
CONFIG="/home/ubuntu/.config/wrone/config.toml"
OUT="/tmp/w024-media"
mkdir -p "$OUT"
export XDG_RUNTIME_DIR=/run/user/1000
export LIBGL_ALWAYS_SOFTWARE=1

if [[ "$MODE" == "error" ]]; then
  CONFIG="$OUT/$NAME-invalid.toml"
  printf 'this is not [ valid toml\n' >"$CONFIG"
fi

cat >"$OUT/displayconfig.js" <<'EOF'
const { Gio, GLib } = imports.gi;

const bus = Gio.bus_get_sync(Gio.BusType.SESSION, null);
const proxy = Gio.DBusProxy.new_sync(
  bus, Gio.DBusProxyFlags.NONE, null,
  'org.gnome.Mutter.DisplayConfig', '/org/gnome/Mutter/DisplayConfig',
  'org.gnome.Mutter.DisplayConfig', null);

let [serial, monitors, logical] = proxy.call_sync(
  'GetCurrentState', null, Gio.DBusCallFlags.NONE, -1, null).deep_unpack();

const mode = ARGV[0] || 'print';
const wanted = parseFloat(ARGV[1] || '1');
if (mode === 'apply') {
  const currentMode = (connector) => {
    for (const mon of monitors) {
      const [ids, modes] = mon;
      if (ids[0] !== connector) continue;
      for (const m of modes) {
        if (m[6] && m[6]['is-current']) return m[0];
      }
      if (modes.length) return modes[0][0];
    }
    return null;
  };
  const newLogical = logical.map((m) => {
    const [x, y, _s, transform, primary, mons, _props] = m;
    const specs = mons.map((mon) => [mon[0], currentMode(mon[0]), {}]);
    return [x, y, wanted, transform, primary, specs, {}];
  });
  const args = new GLib.Variant('(uua(iiduba(ssa{sv}))a{sv})', [
    serial, 3, newLogical, {},
  ]);
  proxy.call_sync('ApplyMonitorsConfig', args, Gio.DBusCallFlags.NONE, -1, null);
}
let [s2, m2, l2] = proxy.call_sync(
  'GetCurrentState', null, Gio.DBusCallFlags.NONE, -1, null).deep_unpack();
print('scale=' + l2[0][2]);
EOF

cat >"$OUT/rd.js" <<'EOF'
const { Gio, GLib } = imports.gi;
const bus = Gio.bus_get_sync(Gio.BusType.SESSION, null);
const remote = Gio.DBusProxy.new_sync(
  bus, Gio.DBusProxyFlags.NONE, null,
  'org.gnome.Mutter.RemoteDesktop', '/org/gnome/Mutter/RemoteDesktop',
  'org.gnome.Mutter.RemoteDesktop', null);
const [path] = remote.call_sync('CreateSession', null, Gio.DBusCallFlags.NONE, -1, null).deep_unpack();
const session = Gio.DBusProxy.new_sync(
  bus, Gio.DBusProxyFlags.NONE, null,
  'org.gnome.Mutter.RemoteDesktop', path,
  'org.gnome.Mutter.RemoteDesktop.Session', null);
session.call_sync('Start', null, Gio.DBusCallFlags.NONE, -1, null);
const send = (down) => session.call_sync(
  'NotifyKeyboardKeycode', new GLib.Variant('(ub)', [1, down]),
  Gio.DBusCallFlags.NONE, -1, null);
send(true);
GLib.usleep(50000);
send(false);
EOF

dbus-run-session -- bash -c '
  set -u
  NAME="$1"; GEOM="$2"; THEME="$3"; SCALE="$4"; CONFIG="$5"; MODE="$6"
  OUT=/tmp/w024-media
  if [ "$THEME" = dark ]; then
    gsettings set org.gnome.desktop.interface color-scheme prefer-dark 2>/dev/null || true
  else
    gsettings set org.gnome.desktop.interface color-scheme default 2>/dev/null || true
  fi

  gnome-shell --headless --virtual-monitor "$GEOM" --wayland-display=wayland-wrone --no-x11 \
    >"$OUT/$NAME-shell.log" 2>&1 &
  spid=$!
  for i in $(seq 1 150); do [ -S "$XDG_RUNTIME_DIR/wayland-wrone" ] && break; sleep 0.2; done
  export WAYLAND_DISPLAY=wayland-wrone
  sleep 2

  before=$(gjs "$OUT/displayconfig.js" print 2>&1 | tail -1)
  if [ "$SCALE" != 1 ]; then
    gjs "$OUT/displayconfig.js" apply "$SCALE" >"$OUT/$NAME-scale.log" 2>&1 || true
    after=$(gjs "$OUT/displayconfig.js" print 2>&1 | tail -1)
  else
    after=$before
  fi

  if [ "$THEME" = dark ]; then
    GTK_THEME=Adwaita:dark /usr/bin/wrone-settings --config "$CONFIG" \
      >"$OUT/$NAME-settings.log" 2>&1 &
  else
    /usr/bin/wrone-settings --config "$CONFIG" >"$OUT/$NAME-settings.log" 2>&1 &
  fi
  wpid=$!
  sleep 5

  # A headless shell starts in the overview. Escape (through the real
  # RemoteDesktop input path) returns to the desktop so the recording contains
  # the settings window rather than a workspace thumbnail.
  gjs "$OUT/rd.js" >"$OUT/$NAME-escape.log" 2>&1
  escape_rc=$?
  sleep 1

  call=$(gdbus call --session --dest org.gnome.Shell.Screencast \
    --object-path /org/gnome/Shell/Screencast \
    --method org.gnome.Shell.Screencast.Screencast "$OUT/$NAME" "{}" 2>&1)
  sleep 3
  gdbus call --session --dest org.gnome.Shell.Screencast \
    --object-path /org/gnome/Shell/Screencast \
    --method org.gnome.Shell.Screencast.StopScreencast >/dev/null 2>&1
  sleep 1

  echo "case=$NAME geometry=$GEOM theme=$THEME requested_scale=$SCALE mode=$MODE"
  echo "display_before=$before"
  echo "display_after=$after"
  echo "settings_alive=$(kill -0 $wpid 2>/dev/null && echo yes || echo no)"
  echo "escape_rc=$escape_rc"
  echo "screencast=$call"
  if [ -f "$OUT/$NAME.webm" ]; then
    echo "webm_bytes=$(stat -c %s "$OUT/$NAME.webm")"
  else
    echo "webm_bytes=0"
  fi
  kill $wpid $spid 2>/dev/null || true
  wait 2>/dev/null || true
' _ "$NAME" "$GEOM" "$THEME" "$SCALE" "$CONFIG" "$MODE" 2>&1 \
  | grep -E "case=|display_before=|display_after=|settings_alive=|screencast=|webm_bytes="
