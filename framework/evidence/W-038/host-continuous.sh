#!/usr/bin/env bash
# W-038 host check: two utterances in one focus, no refocus in between.
#
# Host: GNOME Wayland session with the user-local 1.0.1 install. The
# microphone is a PipeWire loopback fed with a fixed WAV clip, so the run is
# reproducible and does not capture room audio. IBus runs its own bus, so the
# harness eavesdrops there: CommitText proves each sentence reached the focused
# client, FocusIn proves whether a refocus happened. The daemon journal adds a
# privacy-safe `final_text_ready chars=N` line (no transcript text).
#
# Outputs: logs/host-continuous.log and logs/host-continuous-monitor.log
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
EVIDENCE="$ROOT/framework/evidence/W-038"
LOG="$EVIDENCE/logs/host-continuous.log"
MON="$EVIDENCE/logs/host-continuous-monitor.log"
CLIP="${WRONE_CLIP:-/home/user/wrone-vm-assets/media/speech.wav}"
FILE="/tmp/wrone-w038-continuous-$$.txt"
mkdir -p "$EVIDENCE/logs"

[[ -s "$CLIP" ]] || { echo "missing clip: $CLIP" >&2; exit 2; }
command -v gnome-text-editor >/dev/null || { echo "gnome-text-editor missing" >&2; exit 2; }

node_id() {
  python3 - "$1" <<'PY'
import json, subprocess, sys

name = sys.argv[1]
dump = subprocess.run(["pw-dump"], capture_output=True, text=True, check=False).stdout
for obj in json.loads(dump):
    props = (obj.get("info") or {}).get("props") or {}
    if props.get("node.name") == name:
        print(obj["id"])
        break
PY
}

default_name() {
  wpctl inspect "@DEFAULT_AUDIO_$1@" 2>/dev/null | sed -n 's/^  \* node.name = "\(.*\)"/\1/p'
}

prev_source_name="$(default_name SOURCE)"
prev_sink_name="$(default_name SINK)"
echo "previous defaults: source=${prev_source_name:-unknown} sink=${prev_sink_name:-unknown}"

cleanup() {
  if [[ -n "${MON_PID:-}" ]]; then kill "$MON_PID" 2>/dev/null || true; fi
  if [[ -n "${LOOP_PID:-}" ]]; then kill "$LOOP_PID" 2>/dev/null || true; fi
  if [[ "${EDITOR_STARTED:-0}" -eq 1 ]]; then
    pkill -f 'gnome-text-edit[o]r --gapplication-service' 2>/dev/null || true
  fi
  rm -f "$FILE"
  sleep 1
  # Restore by name: PipeWire recycles numeric ids once the loopback nodes
  # disappear, so a captured id could point at a different node by now.
  for pair in "SOURCE:$prev_source_name" "SINK:$prev_sink_name"; do
    kind="${pair%%:*}"; name="${pair#*:}"
    [[ -n "$name" ]] || continue
    id="$(node_id "$name")"
    [[ -n "$id" ]] && wpctl set-default "$id" >/dev/null 2>&1 || true
  done
}
trap cleanup EXIT

if ! wpctl status 2>/dev/null | grep -q 'wrone-test-mic'; then
  pw-loopback --name wrone-test-loopback \
    --capture-props='node.name=wrone-test-sink media.class=Audio/Sink' \
    --playback-props='node.name=wrone-test-mic media.class=Audio/Source' \
    >/dev/null 2>&1 &
  LOOP_PID=$!
  sleep 1
fi
mic_id="$(node_id wrone-test-mic)"
sink_id="$(node_id wrone-test-sink)"
[[ -n "$mic_id" ]] || { echo "wrone-test-mic node not found" >&2; exit 1; }
[[ -n "$sink_id" ]] || { echo "wrone-test-sink node not found" >&2; exit 1; }
wpctl set-default "$sink_id" >/dev/null
wpctl set-default "$mic_id" >/dev/null
wpctl set-volume "$sink_id" 0.9 >/dev/null 2>&1 || true
default_now="$(wpctl inspect @DEFAULT_AUDIO_SOURCE@ 2>/dev/null | sed -n 's/^id \([0-9]*\),.*/\1/p')"
echo "injection: source=$mic_id (wrone-test-mic) sink=$sink_id (wrone-test-sink) default_source=$default_now"
[[ "$default_now" == "$mic_id" ]] || { echo "FAIL default source is not the test microphone" >&2; exit 1; }

# Preflight: prove the loopback actually carries the clip before asking the
# engine to record it. A silent loopback would look like "no speech" and
# would otherwise be misread as an engine bug.
timeout 12 pw-record --target "$mic_id" --rate 16000 --channels 1 /tmp/opencode/w038-preflight.wav >/dev/null 2>&1 &
REC_PID=$!
sleep 1
pw-play --volume 1.0 --target "$sink_id" "$CLIP" >/dev/null 2>&1 || true
kill "$REC_PID" 2>/dev/null || true
wait "$REC_PID" 2>/dev/null || true
python3 - <<'PY'
import struct, sys, wave

path = "/tmp/opencode/w038-preflight.wav"
try:
    w = wave.open(path)
except Exception as err:
    print(f"FAIL preflight recording missing: {err}")
    sys.exit(1)
frames = w.readframes(w.getnframes())
samples = struct.unpack(f"<{len(frames) // 2}h", frames)
peak = max((abs(s) for s in samples), default=0)
print(f"preflight loopback peak={peak}")
sys.exit(0 if peak > 1000 else 1)
PY
if [[ $? -ne 0 ]]; then
  echo "FAIL loopback preflight is silent; refusing to attribute it to the engine" >&2
  exit 1
fi

: > "$FILE"

start_iso="$(date -Is)"
ibus engine wrone >/dev/null 2>&1 || true
sleep 1
current_engine="$(ibus engine 2>/dev/null || echo unknown)"
echo "ibus engine: $current_engine"
[[ "$current_engine" == "wrone" ]] || { echo "FAIL cannot select the wrone IBus engine" >&2; exit 1; }
engine_pid="$(pgrep -f '/wrone-ibus --ibus' | head -1)"
if [[ -n "$engine_pid" ]]; then
  echo "engine pid=$engine_pid exe=$(readlink -f "/proc/$engine_pid/exe")"
fi
# A background launch has no activation token and GNOME keeps the terminal
# focused. The OpenURI portal launches the editor with the compositor's
# activation, so the text view really receives focus.
if ! pgrep -f 'gnome-text-edit[o]r --gapplication-service' >/dev/null; then
  EDITOR_STARTED=1
fi
# IBus runs its own bus, so the session bus monitor never sees engine traffic.
# Eavesdrop on the IBus bus instead: CommitText proves the text reached the
# focused client, FocusIn* proves whether a refocus happened.
IBUS_BUS="$(ibus address)"
: > "$MON"
env DBUS_SESSION_BUS_ADDRESS="$IBUS_BUS" dbus-monitor >"$MON" 2>&1 &
MON_PID=$!
sleep 1
: > "$MON"
gio open "$FILE" >/dev/null 2>&1 || { echo "FAIL cannot open $FILE" >&2; exit 1; }

{
  echo "date: $(date -Is)"
  echo "wrone: $(wrone --version)"

  python3 - "$CLIP" "wrone-test-sink" "$start_iso" "$MON" <<'PY'
import pathlib, subprocess, sys, time

clip, sink, since, monitor = (
    sys.argv[1],
    sys.argv[2],
    sys.argv[3],
    pathlib.Path(sys.argv[4]),
)
DAEMON = "wrone-daemon.service"


def journal(unit: str) -> str:
    return subprocess.run(
        ["journalctl", "--user", "-u", unit, "--since", since, "--no-pager"],
        capture_output=True,
        text=True,
    ).stdout


def count(unit: str, needle: str) -> int:
    return sum(1 for line in journal(unit).splitlines() if needle in line)


def monitor_count(needle: str) -> int:
    try:
        return sum(1 for line in monitor.read_text(errors="replace").splitlines() if needle in line)
    except FileNotFoundError:
        return 0


def state() -> str:
    out = subprocess.run(["wrone", "status"], capture_output=True, text=True).stdout
    for line in out.splitlines():
        if line.startswith("state:"):
            return line.split(":", 1)[1].strip()
    return "<unknown>"


def play() -> None:
    subprocess.run(
        ["pw-play", "--volume", "1.0", "--target", sink, clip],
        check=False,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


deadline = time.monotonic() + 120
while time.monotonic() < deadline and state() != "Listening":
    time.sleep(0.2)
if state() != "Listening":
    print(f"FAIL focus did not start dictation (state={state()})")
    raise SystemExit(1)
print("first focus->Listening: yes")

# The microphone is fed only while the daemon is Listening. Each Listening
# window is a focus-triggered session (or a continuous re-arm); one clip per
# window keeps the injected audio attributable to that window.
commits = 0
first_commit_focus = None
played = False
last_state = "<none>"
while time.monotonic() < deadline and commits < 2:
    current = state()
    if current == "Listening" and not played:
        play()
        played = True
        print(f"clip injected at commit={commits} state=Listening")
    elif current != "Listening":
        played = False
    if current != last_state:
        print(f"state={current} commits={commits}")
        last_state = current
    commits = monitor_count("member=CommitText")
    if commits >= 1 and first_commit_focus is None:
        first_commit_focus = monitor_count("member=FocusIn")
        print("first commit observed")
    time.sleep(0.2)

if commits < 2:
    print(f"FAIL expected two commits in one focus, saw {commits}")
    raise SystemExit(1)
second_commit_focus = monitor_count("member=FocusIn")
if first_commit_focus is None:
    first_commit_focus = second_commit_focus
focus_between = second_commit_focus - first_commit_focus
print(f"commits={commits}")
print(f"focus_in_between_commits={focus_between}")
print(f"focus_in_since_start={second_commit_focus}")
if second_commit_focus < 1:
    print("FAIL the IBus focus trace was not captured")
    raise SystemExit(1)
if focus_between != 0:
    print("FAIL a FocusIn arrived between the two commits")
    raise SystemExit(1)
print("no_refocus_between_commits=yes")
PY

  sleep 3
  echo "editor file bytes: $(stat -c %s "$FILE" 2>/dev/null || echo missing)"
  echo "state after run: $(wrone status | awk -F': ' '/^state:/ {print $2}')"
} 2>&1 | tee "$LOG"

end_iso="$(date -Is)"
sleep 1
echo "== daemon final_text_ready events (privacy-safe counts only) ==" | tee -a "$LOG"
journalctl --user -u wrone-daemon.service --since "$start_iso" --until "$end_iso" --no-pager 2>/dev/null \
  | grep 'final_text_ready' | tee -a "$LOG" || true
echo "== engine focus/rearm events (privacy-safe) ==" | tee -a "$LOG"
grep -E 'member=FocusIn|member=FocusOut' "$MON" 2>/dev/null | tee -a "$LOG" || true

final_count="$(journalctl --user -u wrone-daemon.service --since "$start_iso" --until "$end_iso" --no-pager 2>/dev/null | grep -c 'final_text_ready' || true)"
commit_count="$(grep -c 'member=CommitText' "$MON" 2>/dev/null || true)"
focus_count="$(grep -c 'member=FocusIn' "$MON" 2>/dev/null || true)"
echo "final_text_ready_count=$final_count" | tee -a "$LOG"
echo "commit_text_signals=$commit_count" | tee -a "$LOG"
echo "focus_in_signals=$focus_count" | tee -a "$LOG"

fail=0
[[ "$final_count" -ge 2 ]] || { echo "FAIL expected at least 2 recognitions" | tee -a "$LOG"; fail=1; }
[[ "$commit_count" -ge 2 ]] || { echo "FAIL expected at least 2 CommitText signals" | tee -a "$LOG"; fail=1; }
echo "continuous_commit_1=$([[ "$final_count" -ge 1 ]] && echo yes || echo no)" | tee -a "$LOG"
echo "continuous_commit_2=$([[ "$final_count" -ge 2 ]] && echo yes || echo no)" | tee -a "$LOG"
grep -Fq 'no_refocus_between_commits=yes' "$LOG" || { echo "FAIL refocus happened between commits" | tee -a "$LOG"; fail=1; }
[[ "$fail" -eq 0 ]] || exit 1
echo "PASS: two commits in one focus; microphone re-armed after the first" | tee -a "$LOG"
