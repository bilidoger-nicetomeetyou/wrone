#!/usr/bin/env python3
"""Validate a Wrone soak artifact against the W-028 gate.

A short smoke never satisfies this check: `--min-duration` is compared with the
recorded wall-clock duration and the requested duration. The script exits 0
only when every resource, lifecycle and error assertion passes.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

RSS_LIMIT_PCT = 10.0
VRAM_LIMIT_PCT = 5.0
FD_DELTA_LIMIT = 8
THREAD_DELTA_LIMIT = 8


def fail(message: str) -> None:
    print(f"FAIL: {message}")


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="validate a Wrone soak JSON")
    parser.add_argument("artifact", type=Path)
    parser.add_argument("--min-duration", type=float, default=7200.0)
    parser.add_argument("--min-cycles", type=int, default=200)
    parser.add_argument("--require-vram", action="store_true")
    args = parser.parse_args(argv)

    try:
        document = json.loads(args.artifact.read_text())
    except (OSError, json.JSONDecodeError) as err:
        fail(f"cannot read {args.artifact}: {err}")
        return 1

    failures: list[str] = []

    def check(condition: bool, message: str) -> None:
        if not condition:
            failures.append(message)

    check(document.get("schema") == "wrone.soak.v1", "unexpected schema")
    requested = float(document.get("requested_duration_s") or 0.0)
    duration = float(document.get("duration_s") or 0.0)
    cycles = int(document.get("cycles") or 0)
    summary = document.get("summary") or {}
    lifecycle = document.get("lifecycle") or {}
    growth = summary.get("growth") or {}

    check(
        requested >= args.min_duration,
        f"requested duration {requested:.0f}s is below {args.min_duration:.0f}s",
    )
    check(
        duration >= args.min_duration,
        f"recorded duration {duration:.1f}s is below {args.min_duration:.0f}s",
    )
    check(cycles >= args.min_cycles, f"{cycles} cycles is below {args.min_cycles}")
    check(summary.get("status") == "pass", "soak summary is not PASS")
    check(summary.get("warmup_complete") is True, "warmup window did not complete")
    check(not document.get("errors"), "cycle errors were recorded")
    check(not summary.get("failures"), f"summary failures: {summary.get('failures')}")

    rss = growth.get("rss_pct")
    check(rss is not None, "RSS growth was not measurable")
    if rss is not None:
        check(rss <= RSS_LIMIT_PCT, f"RSS growth {rss:.2f}% exceeds {RSS_LIMIT_PCT}%")
    fd_delta = growth.get("fd_delta")
    check(fd_delta is not None, "fd delta was not measurable")
    if fd_delta is not None:
        check(abs(fd_delta) <= FD_DELTA_LIMIT, f"fd delta {fd_delta} exceeds {FD_DELTA_LIMIT}")
    thread_delta = growth.get("thread_delta")
    check(thread_delta is not None, "thread delta was not measurable")
    if thread_delta is not None:
        check(
            abs(thread_delta) <= THREAD_DELTA_LIMIT,
            f"thread delta {thread_delta} exceeds {THREAD_DELTA_LIMIT}",
        )

    vram_measured = summary.get("vram_measured") is True
    vram_required = bool(summary.get("vram_required")) or args.require_vram
    if vram_required:
        check(vram_measured, "VRAM was required but not measured")
    if vram_measured:
        vram = growth.get("vram_pct")
        check(vram is not None, "VRAM growth was not measurable")
        if vram is not None:
            check(
                vram <= VRAM_LIMIT_PCT,
                f"VRAM growth {vram:.2f}% exceeds {VRAM_LIMIT_PCT}%",
            )

    check(lifecycle.get("status") == "pass", "lifecycle result is not PASS")
    check(lifecycle.get("daemon_exit_status") == 0, "daemon did not exit 0")
    check(lifecycle.get("socket_removed") is True, "socket was not removed")
    check(lifecycle.get("pidfile_removed") is True, "pid file was not removed")
    check(
        not lifecycle.get("residual_children"),
        f"residual children: {lifecycle.get('residual_children')}",
    )

    print(f"artifact:   {args.artifact}")
    print(f"mode:       {document.get('mode')}")
    print(f"duration:   {duration:.1f}s (requested {requested:.0f}s)")
    print(f"cycles:     {cycles}")
    print(f"RSS growth: {rss if rss is not None else 'n/a'}%")
    print(f"VRAM:       {'measured' if vram_measured else 'not measured'}")
    print(
        "lifecycle:  "
        f"exit={lifecycle.get('daemon_exit_status')} "
        f"residual={len(lifecycle.get('residual_children') or [])}"
    )
    if failures:
        for message in failures:
            fail(message)
        return 1
    print("PASS: soak artifact satisfies the W-028 thresholds")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
