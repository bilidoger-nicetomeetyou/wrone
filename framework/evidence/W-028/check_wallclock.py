#!/usr/bin/env python3
"""Check that a soak was continuous wall-clock time, not a suspended run.

`scripts/soak.py` measures elapsed time with CLOCK_MONOTONIC, which does not
advance while the host is suspended. A suspended run can therefore look like a
full 2 h even though hours of wall clock passed. The daemon log carries real
RFC3339 timestamps; comparing its first/last timestamp with the recorded
duration catches suspend or a detached restart. ADR-017 sets a 300 s tolerance
for daemon start/stop overhead.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from datetime import datetime
from pathlib import Path

ANSI = re.compile(r"\x1b\[[0-9;]*m")
STAMP = re.compile(r"(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z)")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--json", type=Path, required=True)
    parser.add_argument("--daemon-log", type=Path, required=True)
    parser.add_argument("--tolerance", type=float, default=300.0)
    args = parser.parse_args()

    document = json.loads(args.json.read_text(encoding="utf-8"))
    recorded = float(document["duration_s"])
    stamps = []
    for line in ANSI.sub("", args.daemon_log.read_text(encoding="utf-8", errors="replace")).splitlines():
        match = STAMP.match(line.strip())
        if match:
            stamps.append(datetime.fromisoformat(match.group(1).replace("Z", "+00:00")))
    if len(stamps) < 2:
        print(f"FAIL: {args.daemon_log} has fewer than two RFC3339 timestamps")
        return 1
    wall = (stamps[-1] - stamps[0]).total_seconds()
    slack = wall - recorded
    print(f"daemon wall span: {wall:.1f}s, recorded duration: {recorded:.1f}s, slack: {slack:.1f}s")
    if slack < -5.0:
        print("FAIL: daemon wall span is shorter than the recorded duration")
        return 1
    if slack > args.tolerance:
        print(
            f"FAIL: wall span exceeds duration by {slack:.1f}s "
            f"(tolerance {args.tolerance:.0f}s); suspend or restart invalidates the run"
        )
        return 1
    print("PASS: continuous wall-clock run (no suspend gap)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
