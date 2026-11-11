#!/usr/bin/env python3
"""W-023 focus-switch matrix for the bounded commit residual.

Runs inside the GNOME Wayland guest. Audio is played into a PipeWire virtual
sink whose monitor feeds Wrone's configured source, so dictation sessions are
real (ASR -> final text -> pre-commit context check -> CommitText) without a
physical microphone.

  stress.py control  --clip CLIP --sink wrone-vm-sink --out controls.jsonl
  stress.py stress   --clip CLIP --sink wrone-vm-sink --out stress.jsonl \
                     --commit-latency-ms 1500 --iterations 120
  stress.py negative --clip CLIP --sink wrone-vm-sink --out negative.jsonl
"""
import argparse
import json
import pathlib
import random
import statistics
import subprocess
import time

import wrone_harness as h

EVIDENCE = h.EVIDENCE


def focus_window(name: str, attempts: int = 10, timeout: float = 2.0) -> bool:
    # Dictation starts on a *focus transition*, so an already-focused window
    # must be left and re-entered; otherwise the next session never starts.
    if h.active_window() == name:
        h.alt_tab()
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            time.sleep(0.05)
            if h.active_window() != name:
                break
    for _ in range(attempts):
        if h.active_window() == name:
            return True
        h.alt_tab()
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            time.sleep(0.05)
            if h.active_window() == name:
                return True
    return False


def start_clip(path: str, sink: str) -> subprocess.Popen:
    return subprocess.Popen(
        ["pw-play", "--volume", "1.0", "--target", sink, path],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def events_after(cursor: int) -> list[dict]:
    return h.monitor_events(cursor)


def commit_time(events: list[dict]) -> float | None:
    for event in events:
        if event["member"] == "CommitText":
            return event["time"]
    return None


def focus_out_time(events: list[dict]) -> float | None:
    for event in events:
        if event["member"] in ("FocusOutId", "FocusOut"):
            return event["time"]
    return None


def context_queries(events: list[dict]) -> int:
    return sum(
        1
        for event in events
        if event["member"] == "Get" and "CurrentInputContext" in event["strings"]
    )


def query_times(events: list[dict]) -> tuple[float | None, float | None]:
    """Start/return of the first uncached CurrentInputContext query."""
    for index, event in enumerate(events):
        if (
            event["kind"] == "method call"
            and event["member"] == "Get"
            and "CurrentInputContext" in event["strings"]
        ):
            for reply in events[index + 1 :]:
                if reply["kind"] == "method return":
                    return event["time"], reply["time"]
            return event["time"], None
    return None, None


def contexts(events: list[dict]) -> tuple[str | None, str | None]:
    """Pair the FocusIn context with the next CurrentInputContext query.

    The switch happens after the query, so the last FocusIn in the whole chunk
    can belong to the new window.  The meaningful pair is the focus context
    that was current when the engine asked, not the final one.
    """
    focus = None
    pairs: list[tuple[str | None, str | None]] = []
    for index, event in enumerate(events):
        if event["kind"] in ("signal", "method call") and event["member"] in (
            "FocusInId",
            "FocusIn",
        ):
            for value in event["strings"]:
                if value.startswith(h.CONTEXT_PREFIX):
                    focus = value
        if (
            event["kind"] == "method call"
            and event["member"] == "Get"
            and "CurrentInputContext" in event["strings"]
        ):
            actual = None
            for reply in events[index + 1 :]:
                if reply["kind"] == "method return":
                    for value in reply["strings"]:
                        if value.startswith(h.CONTEXT_PREFIX):
                            actual = value
                    break
            pairs.append((focus, actual))
    if not pairs:
        return focus, None
    return pairs[-1]


def run_iteration(
    index: int,
    bucket: str,
    offset_ms: float,
    clip: str,
    sink: str,
    switch: bool = True,
    stop_daemon_ms: float | None = None,
) -> dict:
    a_ok = focus_window("A")
    if a_ok:
        # Let the FocusInId signal reach the monitor before the cursor is set.
        time.sleep(0.15)
    expected_context = h.last_focus_context()
    monitor_cursor = h.monitor_size()
    insert_cursor = h.insert_log_size()
    started = time.monotonic()
    started_wall = time.time()

    playback = start_clip(clip, sink)
    switched_at = None
    switched_wall = None
    stopped_at = None
    if bucket == "listening":
        if switch:
            time.sleep(max(offset_ms, 0) / 1000)
            h.alt_tab()
            switched_at = time.monotonic()
            switched_wall = time.time()
        playback.wait()
        speech_end = time.monotonic()
        speech_end_wall = time.time()
    else:
        playback.wait()
        speech_end = time.monotonic()
        speech_end_wall = time.time()
        if stop_daemon_ms is not None:
            time.sleep(max(offset_ms, 0) / 1000)
            subprocess.run(["pkill", "-STOP", "-x", "ibus-daemon"], check=False)
            stopped_at = time.monotonic()
            time.sleep(stop_daemon_ms / 1000)
            subprocess.run(["pkill", "-CONT", "-x", "ibus-daemon"], check=False)
        elif switch:
            time.sleep(max(offset_ms, 0) / 1000)
            h.alt_tab()
            switched_at = time.monotonic()
            switched_wall = time.time()

    # Let finalization/cancel/commit settle before reading evidence.
    time.sleep(2.5)

    events = events_after(monitor_cursor)
    records = h.read_insert_log(insert_cursor)
    inserts = h.insertions(records)
    inserted_in = sorted({record["window"] for record in inserts})
    committed = commit_time(events)
    focus_out = focus_out_time(events)
    query_start, query_return = query_times(events)
    observed_expected, actual_context = contexts(events)
    final_ready = h.final_text_time_since(started_wall, time.time())
    active_after = h.active_window()
    expected_context = expected_context or observed_expected

    final_latency_ms = (
        (final_ready - speech_end_wall) * 1000 if final_ready is not None else None
    )
    switch_after_final_ms = (
        (switched_wall - final_ready) * 1000
        if switched_wall is not None and final_ready is not None
        else None
    )
    switch_after_query_ms = (
        (switched_wall - query_start) * 1000
        if switched_wall is not None and query_start is not None
        else None
    )
    in_final_window = (
        switch_after_final_ms is not None and 0 <= switch_after_final_ms <= 240
    )
    in_query_window = (
        switch_after_query_ms is not None and 0 <= switch_after_query_ms <= 240
    )

    stale_after_focus_out = bool(
        committed is not None
        and focus_out is not None
        and committed > focus_out
        and "A" in inserted_in
    )
    return {
        "iteration": index,
        "bucket": bucket,
        "switch": switch,
        "offset_ms_intended": offset_ms,
        "a_focused_before": a_ok,
        "t_start": started,
        "t_start_wall": started_wall,
        "t_speech_end": speech_end,
        "t_speech_end_wall": speech_end_wall,
        "commit_latency_ms": (
            (committed - speech_end_wall) * 1000 if committed is not None else None
        ),
        "final_latency_ms": final_latency_ms,
        "final_ready_dbus_time": final_ready,
        "query_start_dbus_time": query_start,
        "query_return_dbus_time": query_return,
        "switch_after_final_ms": switch_after_final_ms,
        "switch_after_query_ms": switch_after_query_ms,
        "in_final_window": in_final_window,
        "in_query_window": in_query_window,
        "switch_delay_after_speech_ms": (
            (switched_at - speech_end) * 1000 if switched_at else None
        ),
        "switch_before_commit_ms": (
            (committed - switched_wall) * 1000
            if committed is not None and switched_wall is not None
            else None
        ),
        "switch_delay_after_start_ms": (
            (switched_at - started) * 1000 if switched_at else None
        ),
        "daemon_stopped": stopped_at is not None,
        "focus_out_observed": focus_out is not None,
        "commit_text_observed": committed is not None,
        "commit_emitted": committed is not None,
        "expected_context": expected_context,
        "actual_context": actual_context,
        "context_match": (
            expected_context == actual_context
            if expected_context is not None and actual_context is not None
            else None
        ),
        "commit_dbus_time": committed,
        "focus_out_dbus_time": focus_out,
        "context_queries": context_queries(events),
        "inserted_in": inserted_in,
        "active_after": active_after,
        "stale_after_focus_out": stale_after_focus_out,
        "cross_app_insert": "B" in inserted_in,
        "result": (
            "FAIL_CROSS_APP"
            if "B" in inserted_in
            else "FAIL_STALE"
            if stale_after_focus_out
            else "PASS"
        ),
    }


def write(out: str, record: dict) -> None:
    path = pathlib.Path(out)
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a") as handle:
        handle.write(json.dumps(record, ensure_ascii=False) + "\n")


def summarise(path: str) -> None:
    rows = [json.loads(line) for line in pathlib.Path(path).read_text().splitlines() if line]
    buckets: dict[str, list[dict]] = {}
    for row in rows:
        buckets.setdefault(row["bucket"], []).append(row)
    for bucket, items in sorted(buckets.items()):
        commits = sum(1 for item in items if item["commit_text_observed"])
        inserted = sum(1 for item in items if item["inserted_in"])
        queries = sum(item.get("context_queries", 0) for item in items)
        failures = sum(1 for item in items if item["result"] != "PASS")
        delays = [
            item["switch_delay_after_speech_ms"]
            for item in items
            if item.get("switch_delay_after_speech_ms") is not None
        ]
        delay_text = (
            f"switch-delay p50={statistics.median(delays):.1f}ms"
            if delays
            else "no switch"
        )
        print(
            f"{bucket:12s} n={len(items):3d} commits={commits:3d} "
            f"inserted={inserted:3d} queries={queries:4d} failures={failures:3d} "
            f"{delay_text}"
        )
    latencies = [
        row["commit_latency_ms"]
        for row in rows
        if row.get("commit_latency_ms") is not None
    ]
    if latencies:
        ordered = sorted(latencies)
        p95 = ordered[min(len(ordered) - 1, int(len(ordered) * 0.95))]
        print(
            f"commit latency: n={len(latencies)} p50={statistics.median(latencies):.0f}ms "
            f"p95={p95:.0f}ms min={ordered[0]:.0f}ms max={ordered[-1]:.0f}ms"
        )
    finals = [
        row["final_latency_ms"]
        for row in rows
        if row.get("final_latency_ms") is not None
    ]
    if finals:
        ordered = sorted(finals)
        p95 = ordered[min(len(ordered) - 1, int(len(ordered) * 0.95))]
        print(
            f"FinalText latency: n={len(finals)} p50={statistics.median(finals):.0f}ms "
            f"p95={p95:.0f}ms min={ordered[0]:.0f}ms max={ordered[-1]:.0f}ms"
        )
    anchored = [
        row
        for row in rows
        if row.get("switch") and row.get("final_ready_dbus_time") is not None
    ]
    if anchored:
        final_window = [row for row in anchored if row.get("in_final_window")]
        query_window = [row for row in anchored if row.get("in_query_window")]
        print(
            f"FinalText anchor: switched={len(anchored)} "
            f"in-window(0-240ms after FinalText)={len(final_window)} "
            f"in-query-window={len(query_window)}"
        )
        if final_window:
            delays = [row["switch_after_final_ms"] for row in final_window]
            print(
                f"FinalText window delays: p50={statistics.median(delays):.1f}ms "
                f"min={min(delays):.1f}ms max={max(delays):.1f}ms"
            )
    switched = [row for row in rows if row.get("switch_before_commit_ms") is not None]
    if switched:
        in_window = [r for r in switched if 0 <= r["switch_before_commit_ms"] <= 240]
        earlier = [r for r in switched if r["switch_before_commit_ms"] > 240]
        after = [r for r in switched if r["switch_before_commit_ms"] < 0]
        others = [r for r in switched if r.get("bucket") == "commit"]
        print(
            f"switch vs commit: in-window(0-240ms-before)={len(in_window)} "
            f"earlier(>240ms)={len(earlier)} after-commit={len(after)} "
            f"commit-bucket-classified={len(others)}"
        )
        no_commit = sum(
            1
            for row in rows
            if row.get("switch") and row.get("switch_before_commit_ms") is None
        )
        print(f"switched iterations without any commit (canceled/dropped): {no_commit}")
    failures = [row for row in rows if row["result"] != "PASS"]
    if failures:
        print(f"FAILURES: {len(failures)}")
        for row in failures[:10]:
            print(json.dumps(row, ensure_ascii=False))
    return len(failures)


def control(args) -> int:
    out = args.out
    pathlib.Path(out).write_text("")
    for index in range(args.iterations):
        row = run_iteration(index, "control", 0, args.clip, args.sink, switch=False)
        write(out, row)
        if row["commit_text_observed"] and row["inserted_in"] != ["A"]:
            print(f"control {index}: committed into {row['inserted_in']}")
        if not row["commit_text_observed"]:
            print(f"control {index}: no commit observed")
    recorded = sum(1 for line in pathlib.Path(out).read_text().splitlines() if line)
    print(f"controls recorded: {recorded}/{args.iterations}")
    return 0 if summarise(out) == 0 else 1


def stress(args) -> int:
    out = args.out
    pathlib.Path(out).write_text("")
    plan: list[tuple[str, float]] = []
    for _ in range(args.listening):
        plan.append(("listening", random.uniform(300, 800)))
    for _ in range(args.finalizing):
        plan.append(("finalizing", random.uniform(0, 100)))
    # Anchor the switch to the measured FinalText latency, not to the commit:
    # the card requires switches in the 0-240 ms window *after* FinalText.
    # Half the samples crowd the query/commit gap (0-20 ms); the rest sweep the
    # remainder of the 240 ms window.
    near_gap = [random.uniform(0, 20) for _ in range(args.commit_windows // 2)]
    spread = [
        random.uniform(20, 240)
        for _ in range(args.commit_windows - len(near_gap))
    ]
    for sweep in near_gap + spread:
        plan.append(("commit", max(args.final_latency_ms + sweep, 0)))
    for _ in range(args.post_commit):
        plan.append(("post", args.final_latency_ms + 120 + random.uniform(0, 50)))
    random.shuffle(plan)

    for index, (bucket, offset) in enumerate(plan[: args.iterations]):
        row = run_iteration(index, bucket, offset, args.clip, args.sink)
        write(out, row)
        if row["result"] != "PASS":
            print(f"iteration {index} {bucket}: {row['result']} {row['inserted_in']}")
    return 0 if summarise(out) == 0 else 1


def negative(args) -> int:
    out = args.out
    pathlib.Path(out).write_text("")
    index = 0
    # No-focus controls: switch away before the final text can commit.
    for _ in range(args.no_focus):
        row = run_iteration(index, "no_focus", 0, args.clip, args.sink)
        write(out, row)
        index += 1
    # Timeout controls: stop the daemon across the commit candidate window.
    for _ in range(args.timeout):
        row = run_iteration(
            index,
            "timeout",
            max(args.commit_latency_ms - 80, 0),
            args.clip,
            args.sink,
            switch=False,
            stop_daemon_ms=400,
        )
        write(out, row)
        index += 1
    return 0 if summarise(out) == 0 else 1


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=["control", "stress", "negative", "summary"])
    parser.add_argument("--clip", default=str(EVIDENCE / "media" / "speech.wav"))
    parser.add_argument("--sink", default="wrone-vm-sink")
    parser.add_argument("--out", default=str(EVIDENCE / "logs" / "stress.jsonl"))
    parser.add_argument("--iterations", type=int, default=20)
    parser.add_argument("--commit-latency-ms", type=float, default=1500)
    parser.add_argument("--final-latency-ms", type=float, default=730)
    parser.add_argument("--listening", type=int, default=20)
    parser.add_argument("--finalizing", type=int, default=20)
    parser.add_argument("--commit-windows", type=int, default=60)
    parser.add_argument("--post-commit", type=int, default=20)
    parser.add_argument("--no-focus", type=int, default=10)
    parser.add_argument("--timeout", type=int, default=10)
    args = parser.parse_args()
    args.iterations = max(args.iterations, 1)

    if args.mode == "summary":
        return 0 if summarise(args.out) == 0 else 1
    if args.mode == "control":
        return control(args)
    if args.mode == "stress":
        return stress(args)
    return negative(args)


if __name__ == "__main__":
    raise SystemExit(main())
