#!/usr/bin/env bash
# Headless but real usage test inside the Ubuntu 26.04 VM.
# Runs the installed .deb, real ASR/TTS models, PipeWire, IBus and a GTK4 app.
set -uo pipefail

export DISPLAY=:99
export XDG_RUNTIME_DIR=/tmp/wrone-runtime
export GTK_IM_MODULE=ibus
export QT_IM_MODULE=ibus
export XMODIFIERS=@im=ibus
export GDK_BACKEND=x11
export GSK_RENDERER=cairo
export LIBGL_ALWAYS_SOFTWARE=1
export NO_AT_BRIDGE=1
export LANG=C.UTF-8
export WRONE_ENTRY_OUT=/tmp/wrone-entry.txt
export RUST_LOG=""

RESULTS=/home/ubuntu/wrone-vm-test/results
SUMMARY="$RESULTS/summary.txt"
COMMANDS="$RESULTS/commands.log"
CONFIG=/home/ubuntu/.config/wrone/config.toml
WAV=/mnt/models/asr/streaming-zipformer-bilingual-zh-en-2023-02-20/test_wavs/0.wav
MODELS=/home/ubuntu/.local/share/wrone/models

mkdir -p "$RESULTS" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
: >"$WRONE_ENTRY_OUT"
: >"$SUMMARY"
: >"$COMMANDS"

step() { printf '\n=== %s ===\n' "$*" | tee -a "$SUMMARY"; }
log() { printf '%s\n' "$*" | tee -a "$SUMMARY"; }
run() {
  local label="$1"
  shift
  printf '\n$ %s\n' "$*" >>"$COMMANDS"
  "$@" >>"$COMMANDS" 2>&1
  local rc=$?
  printf '%-46s rc=%d\n' "$label" "$rc" | tee -a "$SUMMARY"
  return 0
}

step "environment"
{
  echo "date=$(date -Is)"
  echo "user=$(id)"
  echo "DISPLAY=$DISPLAY XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR"
  echo "XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-unset}"
  uname -a
  dpkg-query -W -f='${Package} ${Version}\n' wrone
  wrone --version
  wrone-settings --version
  wpctl --version | head -1
} | tee -a "$SUMMARY"

step "installed package contents"
run "component exec line" grep -E '<exec>|<name>wrone</name>' /usr/share/ibus/component/wrone-ibus.component.xml
run "wrone-ibus executable" test -x /usr/bin/wrone-ibus
run "wrone-settings executable" test -x /usr/bin/wrone-settings
run "model manifest installed" test -f /usr/share/wrone/models.toml

step "PipeWire virtual microphone"
pipewire >"$RESULTS/pipewire.log" 2>&1 &
PIPEWIRE_PID=$!
wireplumber >"$RESULTS/wireplumber.log" 2>&1 &
WIREPLUMBER_PID=$!
for _ in $(seq 1 40); do
  pw-dump >/dev/null 2>&1 && break
  sleep 0.5
done
for _ in $(seq 1 40); do
  wpctl status >/dev/null 2>&1 && break
  sleep 0.5
done
pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=wrone_clock node.description=WroneClock media.class=Audio/Sink object.linger=true audio.position=[FL FR] }' \
  >"$RESULTS/pw-clock.log" 2>&1
sleep 1
pw-loopback --name wrone-virtual-mic \
  --capture-props='media.class=Audio/Sink node.name=wrone_virtual_sink node.description=WroneVirtualSink' \
  --playback-props='media.class=Audio/Source node.name=wrone_virtual_mic node.description=WroneVirtualMic' \
  >"$RESULTS/pw-loopback.log" 2>&1 &
LOOPBACK_PID=$!
for _ in $(seq 1 20); do
  if pw-dump 2>/dev/null | jq -e '.[] | select(.info.props["node.name"]=="wrone_virtual_mic")' >/dev/null; then
    break
  fi
  sleep 0.5
done
pw-dump >"$RESULTS/pw-dump.json" 2>&1
jq -r '.[] | select((.info.props["node.name"] // "") | startswith("wrone")) | "\(.info.props["media.class"]) \(.info.props["node.name"]) id=\(.id) driver=\(.info.props["node.driver"])"' \
  "$RESULTS/pw-dump.json" | tee -a "$SUMMARY"

SINK_ID=$(jq -r '.[] | select(.info.props["node.name"]=="wrone_virtual_sink") | .id' "$RESULTS/pw-dump.json" | head -1)
SOURCE_ID=$(jq -r '.[] | select(.info.props["node.name"]=="wrone_virtual_mic") | .id' "$RESULTS/pw-dump.json" | head -1)
log "sink_id=${SINK_ID:-missing} source_id=${SOURCE_ID:-missing}"
if [[ -n "${SINK_ID:-}" && -n "${SOURCE_ID:-}" ]]; then
  run "set default sink" wpctl set-default "$SINK_ID"
  run "set default source" wpctl set-default "$SOURCE_ID"
  run "default sink volume" wpctl set-volume "$SINK_ID" 0.9
fi
wpctl status >"$RESULTS/wpctl-status.txt" 2>&1

step "virtual microphone sanity check (play 0.wav -> capture)"
timeout 7 pw-record --target wrone_virtual_mic --rate 16000 --channels 1 --format s16 \
  "$RESULTS/mic-check.wav" >"$RESULTS/mic-check.log" 2>&1 &
MIC_PID=$!
sleep 1
run "play ASR fixture into virtual sink" pw-play --target wrone_virtual_sink "$WAV"
wait "$MIC_PID"
python3 /home/ubuntu/wrone-vm-test/analyze_wav.py "$RESULTS/mic-check.wav" >"$RESULTS/mic-check-analysis.txt" 2>&1
cat "$RESULTS/mic-check-analysis.txt" | tee -a "$SUMMARY"

step "IBus registry and engine"
openbox >"$RESULTS/openbox.log" 2>&1 &
OPENBOX_PID=$!
sleep 1
sudo -n ibus write-cache >"$RESULTS/ibus-write-cache-root.log" 2>&1 || true
ibus write-cache >"$RESULTS/ibus-write-cache-user.log" 2>&1 || true
ibus-daemon -v -r -x -p disable >"$RESULTS/ibus-daemon.log" 2>&1 &
IBUS_PID=$!
sleep 3
ibus list-engine >"$RESULTS/ibus-list-engine.txt" 2>&1
grep -i 'wrone' "$RESULTS/ibus-list-engine.txt" | tee -a "$SUMMARY"
run "select wrone engine" ibus engine wrone
sleep 1
ibus engine >"$RESULTS/ibus-current-engine.txt" 2>&1
log "current engine: $(cat "$RESULTS/ibus-current-engine.txt" 2>/dev/null)"
IBUS_OK=FAIL
grep -qx 'wrone' "$RESULTS/ibus-current-engine.txt" && IBUS_OK=PASS
log "IBUS_ENGINE=$IBUS_OK"

step "wrone daemon with real models"
WRONE_LOG=debug wrone daemon --foreground --no-hotkeys >"$RESULTS/daemon.log" 2>&1 &
DAEMON_PID=$!
SOCKET_READY=FAIL
for _ in $(seq 1 120); do
  [[ -S "$XDG_RUNTIME_DIR/wrone/daemon.sock" ]] && SOCKET_READY=PASS && break
  if ! kill -0 "$DAEMON_PID" 2>/dev/null; then
    log "daemon exited early"
    break
  fi
  sleep 1
done
log "DAEMON_SOCKET=$SOCKET_READY"
wrone status >"$RESULTS/status.log" 2>&1
log "wrone status rc=$?"
cat "$RESULTS/status.log" | tee -a "$SUMMARY"
wrone doctor >"$RESULTS/doctor.log" 2>&1
log "wrone doctor rc=$?"
grep -E '^\s+\[' "$RESULTS/doctor.log" | tee -a "$SUMMARY" || true
wrone models list >"$RESULTS/models-list.log" 2>&1
log "wrone models list rc=$?"
cat "$RESULTS/models-list.log" | tee -a "$SUMMARY"
wrone config list >"$RESULTS/config-list.log" 2>&1
log "wrone config list rc=$?"
stat -c 'runtime-dir %a %n' "$XDG_RUNTIME_DIR/wrone" >>"$SUMMARY" 2>&1 || true
stat -c 'daemon-socket %a %n' "$XDG_RUNTIME_DIR/wrone/daemon.sock" >>"$SUMMARY" 2>&1 || true
run "daemon still running" test -d "/proc/$DAEMON_PID"

step "GTK4 IBus entry app"
python3 /home/ubuntu/wrone-vm-test/entry_app.py >"$RESULTS/entry-app.log" 2>&1 &
ENTRY_PID=$!
sleep 3
WINDOW_ID="$(timeout 15 xdotool search --name 'Wrone IBus Test' | head -1)"
log "entry window id: ${WINDOW_ID:-missing}"
if [[ -n "$WINDOW_ID" ]]; then
  xdotool windowactivate --sync "$WINDOW_ID" 2>>"$RESULTS/xdotool.log" || xdotool windowfocus "$WINDOW_ID" 2>>"$RESULTS/xdotool.log" || true
  xdotool mousemove --window "$WINDOW_ID" 120 100 click 1 2>>"$RESULTS/xdotool.log" || true
fi
sleep 1
import -display :99 -window root "$RESULTS/entry-before.png" 2>"$RESULTS/import-entry.log" || true

step "dictation: Ctrl+Alt+Space -> real streaming ASR + SenseVoice final -> IBus commit"
python3 /home/ubuntu/wrone-vm-test/ipc_client.py hello >"$RESULTS/ipc-hello.log" 2>&1
cat "$RESULTS/ipc-hello.log" | tee -a "$SUMMARY"
python3 /home/ubuntu/wrone-vm-test/ipc_client.py state >"$RESULTS/ipc-state.log" 2>&1
cat "$RESULTS/ipc-state.log" | tee -a "$SUMMARY"
log "current IBus engine: $(ibus engine 2>&1)"
log "pressing Ctrl+Alt+Space in the focused entry"
xdotool key --clearmodifiers ctrl+alt+space 2>>"$RESULTS/xdotool.log" || true
sleep 2
wrone status >"$RESULTS/status-during-dictation.log" 2>&1
grep -E '^state:' "$RESULTS/status-during-dictation.log" | tee -a "$SUMMARY" || true
( sleep 4; import -display :99 -window root "$RESULTS/dictation-partial.png" 2>"$RESULTS/import-partial.log" || true ) &
PARTIAL_PID=$!
run "play 0.wav into virtual microphone" pw-play --target wrone_virtual_sink "$WAV"
for _ in $(seq 1 45); do
  [[ -s "$WRONE_ENTRY_OUT" ]] && break
  sleep 1
done
wait "$PARTIAL_PID" 2>/dev/null || true
if [[ ! -s "$WRONE_ENTRY_OUT" ]]; then
  log "no commit text yet; daemon state: $(grep -E '^state:' "$RESULTS/status-during-dictation.log" 2>/dev/null)"
  python3 /home/ubuntu/wrone-vm-test/ipc_client.py stop >"$RESULTS/ipc-stop.log" 2>&1 || true
fi
sleep 3
cat "$RESULTS/ipc-state.log" | tee -a "$SUMMARY"
cp "$WRONE_ENTRY_OUT" "$RESULTS/entry.txt" 2>/dev/null || true
ENTRY_TEXT="$(cat "$WRONE_ENTRY_OUT" 2>/dev/null)"
log "entry text: $ENTRY_TEXT"
import -display :99 -window root "$RESULTS/entry-after.png" 2>"$RESULTS/import-entry-after.log" || true
DICTATION=FAIL
if printf '%s' "$ENTRY_TEXT" | grep -Eqi 'monday|today|星期|昨天'; then
  DICTATION=PASS
fi
log "DICTATION_COMMIT=$DICTATION"
IBUS_CRITICALS=$(grep -c 'should not be reached' "$RESULTS/ibus-daemon.log" 2>/dev/null || true)
log "IBUS_SERIALIZATION_CRITICALS=$IBUS_CRITICALS"

step "TTS playback into the virtual microphone"
timeout 25 pw-record --target wrone_virtual_mic --rate 24000 --channels 1 --format s16 \
  "$RESULTS/tts.wav" >"$RESULTS/pw-record-tts.log" 2>&1 &
REC_PID=$!
sleep 1
python3 /home/ubuntu/wrone-vm-test/ipc_client.py speak --text "你好，世界。这是 Wrone 语音测试。" \
  >"$RESULTS/ipc-speak.log" 2>&1
cat "$RESULTS/ipc-speak.log" | tee -a "$SUMMARY"
sleep 14
wait "$REC_PID"
python3 /home/ubuntu/wrone-vm-test/analyze_wav.py "$RESULTS/tts.wav" >"$RESULTS/tts-analysis.txt" 2>&1
cat "$RESULTS/tts-analysis.txt" | tee -a "$SUMMARY"
TTS=FAIL
if python3 - "$RESULTS/tts-analysis.txt" <<'PY'
import re, sys
text = open(sys.argv[1]).read()
m = re.search(r"duration=([0-9.]+)s .*normalized_rms=([0-9.]+)", text)
if not m:
    raise SystemExit(1)
duration, rms = float(m.group(1)), float(m.group(2))
print(f"parsed duration={duration} rms={rms}")
raise SystemExit(0 if duration > 1.0 and rms > 0.001 else 1)
PY
then TTS=PASS; fi
log "TTS_AUDIO=$TTS"

step "GTK4 settings window in the VM"
wrone-settings --smoke-test --config "$CONFIG" >"$RESULTS/settings-smoke.log" 2>&1
SMOKE_RC=$?
log "settings --smoke-test rc=$SMOKE_RC"
GDK_BACKEND=x11 GSK_RENDERER=cairo wrone-settings --config "$CONFIG" >"$RESULTS/settings.log" 2>&1 &
SETTINGS_PID=$!
sleep 5
SETTINGS_WINDOW="$(timeout 15 xdotool search --name 'Wrone Settings' | head -1)"
log "settings window id: ${SETTINGS_WINDOW:-missing}"
if [[ -n "$SETTINGS_WINDOW" ]]; then
  xdotool windowactivate --sync "$SETTINGS_WINDOW" 2>>"$RESULTS/xdotool.log" || true
  xdotool getwindowgeometry --shell "$SETTINGS_WINDOW" 2>>"$RESULTS/xdotool.log" | tee -a "$SUMMARY" || true
fi
import -display :99 -window root "$RESULTS/settings.png" 2>"$RESULTS/import-settings.log" || true
kill "$SETTINGS_PID" 2>/dev/null || true
SETTINGS=FAIL
if [[ "$SMOKE_RC" -eq 0 && -n "$SETTINGS_WINDOW" ]]; then SETTINGS=PASS; fi
log "SETTINGS_GUI=$SETTINGS"

step "privacy and cleanup"
log "transcript matches in daemon log: $(grep -Eic 'monday|today|星期|昨天' "$RESULTS/daemon.log" 2>/dev/null || true)"
log "daemon log size: $(stat -c %s "$RESULTS/daemon.log" 2>/dev/null || echo missing)"
tail -30 "$RESULTS/daemon.log" | tee -a "$SUMMARY"
kill "$ENTRY_PID" "$SETTINGS_PID" "$DAEMON_PID" "$IBUS_PID" "$LOOPBACK_PID" 2>/dev/null || true
sleep 1
pkill -x wrone-ibus 2>/dev/null || true
kill "$WIREPLUMBER_PID" "$PIPEWIRE_PID" "$OPENBOX_PID" 2>/dev/null || true

if [[ "$DICTATION" == PASS && "$TTS" == PASS && "$IBUS_OK" == PASS && "$SETTINGS" == PASS && "$SOCKET_READY" == PASS && "$IBUS_CRITICALS" == "0" ]]; then
  log "OVERALL=PASS"
  exit 0
fi
log "OVERALL=FAIL"
exit 1
