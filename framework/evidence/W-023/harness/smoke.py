#!/usr/bin/env python3
"""Scripted W-023 smoke checks (non-matrix items).

Covers the acceptance items that are not part of the focus-switch matrix:
ASCII coexistence, Escape (idle + dictation), the 3 s silence timeout, a
focus-out cancel during finalization, and the ContentType exclusions
(PASSWORD / PIN / TERMINAL).

Requires the instrumented windows to be running:
  A (text), B (password), P (pin), T (terminal)

Writes one JSON object per check to $WRONE_EVIDENCE/logs/smoke.jsonl and exits
non-zero if any check fails.
"""
import json
import pathlib
import subprocess
import time

import wrone_harness as h
from stress import focus_window
OUT = h.LOG_DIR / "smoke.jsonl"
CLIP = pathlib.Path("/home/user/wrone-assets/media/speech.wav")
SINK = "wrone-vm-sink"

RESULTS: list[dict] = []


def status_state() -> str:
    output = subprocess.run(
        ["wrone", "status"], capture_output=True, text=True, check=False
    ).stdout
    for line in output.splitlines():
        if line.startswith("state:"):
            return line.split(":", 1)[1].strip()
    return "<unknown>"


def wait_state(expected: str, timeout: float) -> str:
    deadline = time.monotonic() + timeout
    state = status_state()
    while time.monotonic() < deadline and state != expected:
        time.sleep(0.1)
        state = status_state()
    return state


def play(path: pathlib.Path) -> subprocess.Popen:
    return subprocess.Popen(
        ["pw-play", "--volume", "1.0", "--target", SINK, str(path)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def inserts_between(cursor: int) -> list[dict]:
    return [
        record
        for record in h.read_insert_log(cursor)
        if record.get("kind") == "insert"
    ]


def commit_times(cursor: int) -> list[float]:
    return [
        event["time"]
        for event in h.monitor_events(cursor)
        if event["member"] == "CommitText"
    ]


def content_types(cursor: int) -> list[dict]:
    return [
        {
            "time": event["time"],
            "uints": event["uints"],
        }
        for event in h.monitor_events(cursor)
        if event["member"] == "SetContentType"
    ]


def record(name: str, status: str, detail: dict) -> None:
    entry = {"check": name, "status": status, "detail": detail}
    RESULTS.append(entry)
    print(f"{status:3s} {name}: {json.dumps(detail, ensure_ascii=False)}", flush=True)
    OUT.parent.mkdir(parents=True, exist_ok=True)
    with OUT.open("a", buffering=1) as handle:
        handle.write(json.dumps(entry, ensure_ascii=False) + "\n")


def check_ascii() -> None:
    if not focus_window("A"):
        record("ascii_coexistence", "FAIL", {"reason": "cannot focus A"})
        return
    time.sleep(0.4)
    cursor = h.insert_log_size()
    h.send_keys(["h", "e", "l", "l", "o"])
    time.sleep(1.2)
    text = "".join(item["text"] for item in inserts_between(cursor))
    record(
        "ascii_coexistence",
        "PASS" if "hello" in text else "FAIL",
        {"inserted": text},
    )
    time.sleep(2.5)


def check_escape_idle() -> None:
    if not focus_window("A"):
        record("escape_idle", "FAIL", {"reason": "cannot focus A"})
        return
    time.sleep(3.4)  # let the focus session idle out first
    cursor = h.insert_log_size()
    monitor = h.monitor_size()
    h.send_key("esc")
    time.sleep(0.8)
    inserts = inserts_between(cursor)
    record(
        "escape_idle",
        "PASS" if not inserts else "FAIL",
        {"inserts": inserts, "commits": commit_times(monitor)},
    )


def check_escape_cancel() -> None:
    if not focus_window("A"):
        record("escape_cancel", "FAIL", {"reason": "cannot focus A"})
        return
    cursor = h.insert_log_size()
    monitor = h.monitor_size()
    playback = play(CLIP)
    time.sleep(1.0)
    h.send_key("esc")
    playback.wait()
    time.sleep(2.5)
    inserts = inserts_between(cursor)
    record(
        "escape_cancel",
        "PASS" if not inserts else "FAIL",
        {"inserts": inserts, "commits": commit_times(monitor)},
    )


def check_silence_timeout() -> None:
    if not focus_window("A"):
        record("silence_timeout", "FAIL", {"reason": "cannot focus A"})
        return
    cursor = h.insert_log_size()
    listening = wait_state("Listening", 1.5)
    time.sleep(0.2)
    idle = wait_state("Idle", 4.0)
    inserts = inserts_between(cursor)
    record(
        "silence_timeout",
        "PASS" if listing_ok(listening, idle) and not inserts else "FAIL",
        {"during": listening, "after": idle, "inserts": inserts},
    )


def listing_ok(listening: str, idle: str) -> bool:
    return listening == "Listening" and idle == "Idle"


def check_focusout_cancel() -> None:
    if not focus_window("A"):
        record("focusout_cancel", "FAIL", {"reason": "cannot focus A"})
        return
    cursor = h.insert_log_size()
    monitor = h.monitor_size()
    playback = play(CLIP)
    playback.wait()
    time.sleep(0.1)
    h.alt_tab()  # A -> B (password) right after speech end
    time.sleep(3.0)
    inserts = inserts_between(cursor)
    windows = sorted({item["window"] for item in inserts})
    focus_outs = [
        event["time"]
        for event in h.monitor_events(monitor)
        if event["member"] in ("FocusOut", "FocusOutId")
    ]
    focus_out = focus_outs[0] if focus_outs else None
    stale = focus_out is not None and any(
        item["window"] == "A" and item["ts"] > focus_out for item in inserts
    )
    cross = focus_out is not None and any(
        item["window"] == "B" and item["ts"] > focus_out for item in inserts
    )
    record(
        "focusout_cancel",
        "FAIL_CROSS_APP" if cross else "FAIL_STALE" if stale else "PASS",
        {
            "inserted_in": windows,
            "focus_out_time": focus_out,
            "wrote_a_after_focus_out": stale,
            "wrote_b_after_focus_out": cross,
            "commits": len(commit_times(monitor)),
        },
    )
    focus_window("A")


def restore_to_text() -> None:
    # Leave the excluded field through a normal text field so the next FocusIn
    # on the excluded field is a real transition (the card's re-focus case).
    focus_window("A")
    time.sleep(0.6)


def check_exclusion(name: str, kind: str) -> None:
    if not focus_window("A"):
        record(f"exclusion_{kind}", "FAIL", {"reason": "cannot focus A"})
        return
    time.sleep(0.6)
    cursor = h.insert_log_size()
    monitor = h.monitor_size()
    if not focus_window(name):
        record(f"exclusion_{kind}", "FAIL", {"reason": f"cannot focus {name}"})
        return
    playback = play(CLIP)
    time.sleep(1.5)
    during = status_state()
    playback.wait()
    time.sleep(2.5)
    inserts = inserts_between(cursor)

    # The card also requires the same field to stay excluded after leaving and
    # returning, when the client may not resend an identical ContentType.
    restore_to_text()
    refocus_cursor = h.insert_log_size()
    if not focus_window(name):
        during_again = "<cannot-refocus>"
        inserts_again = [{"reason": "cannot refocus"}]
    else:
        playback = play(CLIP)
        time.sleep(1.5)
        during_again = status_state()
        playback.wait()
        time.sleep(2.5)
        inserts_again = inserts_between(refocus_cursor)

    record(
        f"exclusion_{kind}",
        "PASS"
        if during == "Idle"
        and during_again == "Idle"
        and not inserts
        and not inserts_again
        else "FAIL",
        {
            "state_during_dictation_attempt": during,
            "state_after_refocus": during_again,
            "inserts": inserts,
            "inserts_after_refocus": inserts_again,
            "content_type_calls": content_types(monitor),
        },
    )
    focus_window("A")


def main() -> int:
    import argparse

    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--phase", choices=["core", "pin", "terminal"], default="core"
    )
    args = parser.parse_args()
    if args.phase == "core" and OUT.exists():
        OUT.unlink()
    if args.phase == "core":
        check_ascii()
        check_escape_idle()
        check_escape_cancel()
        check_silence_timeout()
        check_focusout_cancel()
        check_exclusion("B", "password")
    elif args.phase == "pin":
        check_exclusion("P", "pin")
    else:
        check_exclusion("T", "terminal")
    failures = [item for item in RESULTS if item["status"] != "PASS"]
    print(f"smoke[{args.phase}]: PASS={len(RESULTS) - len(failures)} FAIL={len(failures)}")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
