#!/usr/bin/env python3
"""Deterministic `pw-record` stand-in for the W-015 real-engine E2E.

The daemon spawns `audio.capture_command` with pw-record-compatible arguments
and reads raw 16 kHz mono s16le from stdout. This script ignores those arguments
and replays the PCM of `WRONE_FAKE_WAV` in real time, looping until killed.

Only used by `framework/evidence/W-015/verify.sh`; never installed.
"""

import os
import sys
import time
import wave

WAV = os.environ.get("WRONE_FAKE_WAV")
if not WAV:
    print("WRONE_FAKE_WAV is not set", file=sys.stderr)
    sys.exit(2)

with wave.open(WAV, "rb") as source:
    if source.getnchannels() != 1 or source.getsampwidth() != 2:
        print("expected mono s16le WAV", file=sys.stderr)
        sys.exit(2)
    rate = source.getframerate()
    pcm = source.readframes(source.getnframes())

if rate != 16_000:
    print(f"expected 16 kHz WAV, got {rate}", file=sys.stderr)
    sys.exit(2)

frame = 2  # s16le mono
step = 320 * frame  # 20 ms
out = sys.stdout.buffer
try:
    while True:
        for offset in range(0, len(pcm), step):
            out.write(pcm[offset : offset + step])
            out.flush()
            time.sleep(0.02)
except (BrokenPipeError, KeyboardInterrupt):
    pass
