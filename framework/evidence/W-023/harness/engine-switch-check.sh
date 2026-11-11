#!/usr/bin/env bash
# W-023: switching the IBus input method during dictation must cancel and must
# not commit, and switching back must restore focus-triggered dictation.
#
# Requires the instrumented A (text) and B (password) windows.
# Output: $WRONE_EVIDENCE/logs/engine-switch.txt
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
source "$ROOT/session-env.sh"

E="${WRONE_EVIDENCE:-$HOME/wrone-evidence}"
L="$E/logs"
mkdir -p "$L"
OUT="$L/engine-switch.txt"
: >"$OUT"

cd "$ROOT"
python3 - "$OUT" <<'PY' | tee -a "$OUT"
import subprocess
import sys
import time

import wrone_harness as h
from stress import focus_window

out = sys.argv[1]


def note(text: str) -> None:
    print(text)
    with open(out, "a") as handle:
        handle.write(text + "\n")


def state() -> str:
    output = subprocess.run(
        ["wrone", "status"], capture_output=True, text=True, check=False
    ).stdout
    for line in output.splitlines():
        if line.startswith("state:"):
            return line.split(":", 1)[1].strip()
    return "<unknown>"


def engine() -> str:
    return subprocess.run(
        ["ibus", "engine"], capture_output=True, text=True, check=False
    ).stdout.strip()


focus_window("B")
focus_window("A")
time.sleep(1.0)
note(f"before: engine={engine()} state={state()}")
if state() != "Listening":
    note("FAIL did not start listening on focus")
    raise SystemExit(1)

cursor = h.insert_log_size()
subprocess.Popen(
    ["pw-play", "--volume", "1.0", "--target", "wrone-vm-sink",
     "/home/user/wrone-assets/media/speech.wav"],
    stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL,
)
time.sleep(2.0)
subprocess.run(["ibus", "engine", "xkb:us::eng"], check=False)
switched = time.time()
note(f"switched to xkb at {switched:.3f}, engine={engine()}")
time.sleep(4.0)
inserts = [
    record
    for record in h.read_insert_log(cursor)
    if record.get("kind") == "insert"
]
late = [record for record in inserts if record["ts"] >= switched]
note(f"state after switch: {state()}")
note(f"inserts after switch: {len(late)}")
if late:
    note("FAIL committed after the input method was switched away")
    raise SystemExit(1)

subprocess.run(["ibus", "engine", "wrone"], check=False)
time.sleep(1.0)
focus_window("B")
focus_window("A")
time.sleep(1.0)
note(f"after switch back: engine={engine()} state={state()}")
ok = state() == "Listening"
if not ok:
    note("FAIL focus-triggered dictation did not resume after switching back")
raise SystemExit(0 if ok else 1)
PY

if grep -q '^FAIL' "$OUT"; then
  echo "engine-switch: FAIL"
  exit 1
fi
echo "PASS    engine switch cancels without commit and restores focus dictation" | tee -a "$OUT"
echo "engine-switch: PASS"
