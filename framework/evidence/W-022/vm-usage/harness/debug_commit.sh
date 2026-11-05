#!/usr/bin/env bash
# Focused diagnosis of the IBus CommitText path inside the VM.
# Runs under dbus-run-session. Keeps every log so we can tell whether the
# failure is engine-side (no signal) or GTK-side (signal but no entry text).
set -uo pipefail

R=/home/ubuntu/wrone-debug
rm -rf "$R"
mkdir -p "$R"
export DISPLAY=:99
export XDG_RUNTIME_DIR=/tmp/wrone-debug-runtime
rm -rf "$XDG_RUNTIME_DIR"
mkdir -p "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
export GTK_IM_MODULE=ibus
export QT_IM_MODULE=ibus
export XMODIFIERS=@im=ibus
export GDK_BACKEND=x11
export GSK_RENDERER=cairo
export LIBGL_ALWAYS_SOFTWARE=1
export NO_AT_BRIDGE=1
export LANG=C.UTF-8
export WRONE_ENTRY_OUT="$R/entry.txt"
WAV=/mnt/models/asr/streaming-zipformer-bilingual-zh-en-2023-02-20/test_wavs/0.wav
: >"$WRONE_ENTRY_OUT"
: >/tmp/wrone-engine.log
chmod 666 /tmp/wrone-engine.log 2>/dev/null || true

# Engine wrapper so IBus-spawned stderr is captured.
sudo tee /usr/local/bin/wrone-ibus-debug >/dev/null <<'EOF'
#!/bin/sh
exec /usr/bin/wrone-ibus --ibus --debug >>/tmp/wrone-engine.log 2>&1
EOF
sudo chmod 755 /usr/local/bin/wrone-ibus-debug
# Restore the packaged component first: a previous interrupted run may have
# left the debug wrapper installed, and that file must never be saved as the
# "original".
restore_component() {
  if [[ -f /usr/share/wrone/wrone-ibus.component.xml.in ]]; then
    sed 's|@WRONE_IBUS_BIN@|/usr/bin/wrone-ibus|' \
      /usr/share/wrone/wrone-ibus.component.xml.in \
      | sudo tee /usr/share/ibus/component/wrone-ibus.component.xml >/dev/null
  fi
}
restore_component
sudo cp /usr/share/ibus/component/wrone-ibus.component.xml "$R/component.orig.xml"
sudo sed -i 's#<exec>.*</exec>#<exec>/usr/local/bin/wrone-ibus-debug</exec>#' \
  /usr/share/ibus/component/wrone-ibus.component.xml
echo "component exec: $(grep '<exec>' /usr/share/ibus/component/wrone-ibus.component.xml)"

Xvfb :99 -screen 0 1440x900x24 -nolisten tcp >"$R/xvfb.log" 2>&1 &
XVFB_PID=$!
sleep 2
openbox >"$R/openbox.log" 2>&1 &
OPENBOX_PID=$!
sleep 1

pipewire >"$R/pipewire.log" 2>&1 &
PIPEWIRE_PID=$!
wireplumber >"$R/wireplumber.log" 2>&1 &
WIREPLUMBER_PID=$!
for _ in $(seq 1 40); do wpctl status >/dev/null 2>&1 && break; sleep 0.5; done
pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=wrone_clock node.description=WroneClock media.class=Audio/Sink object.linger=true audio.position=[FL FR] }' \
  >"$R/pw-clock.log" 2>&1
pw-loopback --name wrone-virtual-mic \
  --capture-props='media.class=Audio/Sink node.name=wrone_virtual_sink node.description=WroneVirtualSink' \
  --playback-props='media.class=Audio/Source node.name=wrone_virtual_mic node.description=WroneVirtualMic' \
  >"$R/pw-loopback.log" 2>&1 &
LOOPBACK_PID=$!
sleep 2
pw-dump >"$R/pw-dump.json" 2>&1

WRONE_LOG=debug wrone daemon --foreground --no-hotkeys >"$R/daemon.log" 2>&1 &
DAEMON_PID=$!
for _ in $(seq 1 120); do
  [[ -S "$XDG_RUNTIME_DIR/wrone/daemon.sock" ]] && break
  kill -0 "$DAEMON_PID" 2>/dev/null || { echo "daemon exited"; break; }
  sleep 1
done
echo "daemon socket: $(ls -l "$XDG_RUNTIME_DIR/wrone/daemon.sock" 2>&1)"

ibus write-cache >"$R/write-cache.log" 2>&1
ibus-daemon -v -r -x -p disable >"$R/ibus-daemon.log" 2>&1 &
IBUS_PID=$!
for _ in $(seq 1 40); do
  ibus list-engine 2>/dev/null | grep -q '^  wrone' && break
  sleep 0.5
done
ibus list-engine >"$R/list-engine.txt" 2>&1
grep -n 'wrone' "$R/list-engine.txt" | head -5
ibus engine wrone >"$R/set-engine.log" 2>&1
sleep 1
echo "current engine: $(ibus engine 2>&1)"

python3 /home/ubuntu/wrone-vm-test/entry_app.py >"$R/entry-app.log" 2>&1 &
ENTRY_PID=$!
sleep 3
WID=$(timeout 15 xdotool search --name 'Wrone IBus Test' | head -1)
echo "entry window: ${WID:-missing}"
if [[ -n "${WID:-}" ]]; then
  xdotool windowactivate --sync "$WID" 2>>"$R/xdotool.log" || xdotool windowfocus "$WID" 2>>"$R/xdotool.log" || true
  xdotool mousemove --window "$WID" 120 100 click 1 2>>"$R/xdotool.log" || true
fi
sleep 1
echo '--- engine processes ---'
pgrep -a wrone-ibus || echo 'no wrone-ibus process'
ENGINE_PID=$(pgrep -f '/usr/bin/wrone-ibus|wrone-ibus-debug' | head -1)
if [[ -n "${ENGINE_PID:-}" ]]; then
  echo "engine pid=$ENGINE_PID"
  tr '\0' '\n' <"/proc/$ENGINE_PID/environ" | grep -E 'XDG_RUNTIME_DIR|DISPLAY|IBUS_ADDRESS|HOME=' || true
  ls -l "/proc/$ENGINE_PID/fd" 2>&1 | head -20
fi
echo '--- entry app loaded im modules ---'
grep -i 'im-ibus\|immodules' "/proc/$ENTRY_PID/maps" 2>&1 || echo 'libim-ibus.so NOT loaded'
echo '--- socket connections ---'
ss -xp 2>/dev/null | grep -E 'daemon.sock|wrone' || echo 'no wrone socket connection'

ADDR=$(grep -h '^IBUS_ADDRESS=' "$HOME/.config/ibus/bus/"* 2>/dev/null | tail -1 | cut -d= -f2-)
echo "ibus address: $ADDR"
DBUS_SESSION_BUS_ADDRESS="$ADDR" timeout 70 dbus-monitor \
  "type='signal',interface='org.freedesktop.IBus.Engine'" >"$R/ibus-signals.log" 2>&1 &
MONITOR_PID=$!

echo '--- dictation ---'
if [[ "${WRONE_DICTATION_MODE:-ipc}" == "key" ]]; then
  echo 'starting dictation with Ctrl+Alt+Space'
  xdotool key --clearmodifiers ctrl+alt+space 2>>"$R/xdotool.log"
  sleep 1
  timeout 40 pw-play --target wrone_virtual_sink "$WAV" >"$R/play.log" 2>&1
  sleep 6
  import -display :99 -window root "$R/partial.png" 2>"$R/import-partial.log" || true
  for _ in $(seq 1 45); do
    [[ -s "$WRONE_ENTRY_OUT" ]] && break
    sleep 1
  done
  sleep 2
else
  python3 /home/ubuntu/wrone-vm-test/ipc_client.py start --wait-final --timeout 90 >"$R/dictation.log" 2>&1 &
  IPC_PID=$!
  sleep 2
  timeout 40 pw-play --target wrone_virtual_sink "$WAV" >"$R/play.log" 2>&1
  sleep 6
  import -display :99 -window root "$R/partial.png" 2>"$R/import-partial.log" || true
  sleep 6
  if ! grep -q '^FINAL ' "$R/dictation.log"; then
    echo 'dictation not final yet; waiting'
  fi
  wait "$IPC_PID"
  sleep 3
fi
import -display :99 -window root "$R/final.png" 2>"$R/import-final.log" || true
[[ -f "$R/dictation.log" ]] && cat "$R/dictation.log"
echo "entry text: $(cat "$WRONE_ENTRY_OUT" 2>/dev/null)"

echo '--- IBus engine signals (CommitText/UpdatePreedit) ---'
grep -E 'member=(CommitText|UpdatePreeditText|HidePreeditText)' "$R/ibus-signals.log" | head -40 || echo 'no engine signals'
grep -c 'member=CommitText' "$R/ibus-signals.log" 2>/dev/null || true

echo '--- engine log ---'
tail -80 /tmp/wrone-engine.log 2>&1

echo '--- ibus daemon log tail ---'
tail -40 "$R/ibus-daemon.log" 2>&1

kill "$MONITOR_PID" "$ENTRY_PID" "$IBUS_PID" "$DAEMON_PID" "$LOOPBACK_PID" \
  "$WIREPLUMBER_PID" "$PIPEWIRE_PID" "$OPENBOX_PID" 2>/dev/null || true
sleep 1
pkill -x wrone-ibus 2>/dev/null || true
kill -9 "$WIREPLUMBER_PID" "$PIPEWIRE_PID" 2>/dev/null || true
kill "$XVFB_PID" 2>/dev/null || true

# Restore the packaged component so later runs are not affected.
sudo cp "$R/component.orig.xml" /usr/share/ibus/component/wrone-ibus.component.xml
sudo rm -f /usr/local/bin/wrone-ibus-debug
echo '--- done ---'
