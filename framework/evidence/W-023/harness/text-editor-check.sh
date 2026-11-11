#!/usr/bin/env bash
# W-023: the card names GNOME Text Editor as the real client. This scenario
# focuses a real editable buffer, proves focus-triggered dictation, waits for
# the commit, saves with Ctrl+S, and records the file contents plus the
# FocusIn -> Listening timeline.
#
# Run after the instrumented A/B/P/T windows are closed.
# Outputs: logs/text-editor.txt, logs/focus-order.txt, logs/text-editor.log
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
source "$ROOT/session-env.sh"

E="${WRONE_EVIDENCE:-$HOME/wrone-evidence}"
L="$E/logs"
mkdir -p "$L"

for p in $(pgrep -x python3); do
  cmd="$(tr '\0' ' ' </proc/"$p"/cmdline 2>/dev/null || true)"
  case "$cmd" in
    *"guest/app.py"*) kill "$p" ;;
  esac
done
pkill -x gnome-text-editor 2>/dev/null || true
sleep 1

rm -f /tmp/wrone-w023.txt

cd "$ROOT"
python3 - "$L" <<'PY' | tee "$L/text-editor.log"
import pathlib
import subprocess
import sys
import time

import wrone_harness as h

logs = pathlib.Path(sys.argv[1])
file_path = pathlib.Path("/tmp/wrone-w023.txt")


def state() -> str:
    output = subprocess.run(
        ["wrone", "status"], capture_output=True, text=True, check=False
    ).stdout
    for line in output.splitlines():
        if line.startswith("state:"):
            return line.split(":", 1)[1].strip()
    return "<unknown>"


cursor = h.monitor_size()
started_wall = time.time()
subprocess.Popen(
    ["gnome-text-editor", "-n", str(file_path)],
    stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL,
)
print("launched gnome-text-editor -n", file_path)

listening_at = None
deadline = time.monotonic() + 8
while time.monotonic() < deadline:
    time.sleep(0.2)
    if state() == "Listening":
        listening_at = time.time()
        break
print(f"state after focus: {state()} listening_at={listening_at}")
if listening_at is None:
    print("FAIL focus did not start dictation in the text editor")
    raise SystemExit(1)
print(f"focus->Listening after {1000 * (listening_at - started_wall):.0f} ms")

subprocess.run(
    ["pw-play", "--volume", "1.0", "--target", "wrone-vm-sink",
     "/home/user/wrone-assets/media/speech.wav"],
    check=False,
)

deadline = time.monotonic() + 25
while time.monotonic() < deadline:
    time.sleep(0.2)
    if state() == "Idle":
        break
print(f"state after commit: {state()}")

# Ctrl+S saves the buffer; the file is the observable commit target.
h.send_key("ctrl-s")
time.sleep(1.0)
text = file_path.read_text() if file_path.exists() else ""
print(f"file bytes: {len(text.encode())}")
print(f"file text: {text}")

events = [
    event
    for event in h.monitor_events(cursor)
    if event["member"] in ("FocusIn", "FocusInId", "CommitText")
]
lines = ["event sequence in dbus-monitor (FocusIn/FocusInId/CommitText):"]
for event in events:
    detail = event["strings"][0] if event["strings"] else ""
    lines.append(f"{event['time']:.3f}  {event['kind']}  {event['member']}  {detail}")
lines.append(f"state observed Listening at {listening_at:.3f}")
lines.append(f"session offset {1000 * (listening_at - started_wall):.0f} ms")
lines.append("no SetGlobalEngine call in this trace" if not any(
    event["member"] == "SetGlobalEngine" for event in h.monitor_events(cursor)
) else "UNEXPECTED SetGlobalEngine call")
(logs / "focus-order.txt").write_text("\n".join(lines) + "\n")
print("focus-order:", logs / "focus-order.txt")

if not text.strip():
    print("FAIL the text editor buffer is empty after Ctrl+S")
    raise SystemExit(1)
print("PASS committed into GNOME Text Editor")
PY

{
  echo "text editor: $(gnome-text-editor --version 2>/dev/null || true)"
  echo "state after save: $(wrone status 2>/dev/null | awk -F': ' '/^state:/ {print $2; exit}')"
  echo "file bytes: $(stat -c %s /tmp/wrone-w023.txt 2>/dev/null || echo missing)"
  cat /tmp/wrone-w023.txt 2>/dev/null || true
  echo
} >"$L/text-editor.txt"

echo "text-editor-check: done"
