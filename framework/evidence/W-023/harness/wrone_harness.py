#!/usr/bin/env python3
"""Shared helpers for the W-023 Wayland acceptance harness."""
import json
import os
import pathlib
import re
import socket
import subprocess
import time
from datetime import datetime

EVIDENCE = pathlib.Path(os.environ.get("WRONE_EVIDENCE", "/home/user/wrone-evidence"))
LOG_DIR = EVIDENCE / "logs"
INSERT_LOG = LOG_DIR / "app-insert.jsonl"
MONITOR_LOG = LOG_DIR / "dbus-monitor.log"

HEADER = re.compile(r"^(signal|method call|method return) time=([0-9.]+)(.*)$")
MEMBER = re.compile(r"member=([A-Za-z_]+)")
PATH = re.compile(r"path=(/[^; ]+)")
STRING_ARG = re.compile(r'(?:string|object path) "(.*)"')
UINT_ARG = re.compile(r"uint(?:32|64)? (\d+)")
CONTEXT_PREFIX = "/org/freedesktop/IBus/InputContext"


def ibus_address() -> str:
    return subprocess.check_output(["ibus", "address"], text=True).strip()


def start_monitor() -> subprocess.Popen:
    LOG_DIR.mkdir(parents=True, exist_ok=True)
    handle = MONITOR_LOG.open("ab")
    # stdout is a file, so dbus-monitor would otherwise buffer several KiB and
    # the harness would read an incomplete trace.
    proc = subprocess.Popen(
        ["stdbuf", "-oL", "-eL", "dbus-monitor", "--address", ibus_address()],
        stdout=handle,
        stderr=subprocess.STDOUT,
    )
    proc._handle = handle  # type: ignore[attr-defined]
    return proc


def _parse_events(text: str) -> list[dict]:
    events = []
    current = None
    for line in text.splitlines():
        match = HEADER.match(line.strip())
        if match:
            if current:
                events.append(current)
            member = MEMBER.search(match.group(3))
            path = PATH.search(match.group(3))
            current = {
                "kind": match.group(1),
                "time": float(match.group(2)),
                "member": member.group(1) if member else None,
                "path": path.group(1) if path else None,
                "strings": [],
                "uints": [],
            }
        elif current and '"' in line:
            found = STRING_ARG.search(line.strip())
            if found:
                current["strings"].append(found.group(1))
        elif current:
            found_uint = UINT_ARG.search(line.strip())
            if found_uint:
                current["uints"].append(int(found_uint.group(1)))
    if current:
        events.append(current)
    return events


def monitor_events(since_size: int = 0) -> list[dict]:
    """Parse dbus-monitor lines appended after `since_size` bytes."""
    if not MONITOR_LOG.exists():
        return []
    data = MONITOR_LOG.read_bytes()
    return _parse_events(data[since_size:].decode("utf-8", "replace"))


def last_focus_context() -> str | None:
    """Context path from the most recent FocusIn/FocusInId in the trace."""
    if not MONITOR_LOG.exists():
        return None
    data = MONITOR_LOG.read_bytes()
    start = max(0, len(data) - 131072)
    chunk = data[start:]
    if start:
        chunk = chunk.split(b"\n", 1)[-1]
    context = None
    for event in _parse_events(chunk.decode("utf-8", "replace")):
        if event["kind"] in ("signal", "method call") and event["member"] in (
            "FocusIn",
            "FocusInId",
        ):
            for value in event["strings"]:
                if value.startswith(CONTEXT_PREFIX):
                    context = value
    return context


def monitor_size() -> int:
    return MONITOR_LOG.stat().st_size if MONITOR_LOG.exists() else 0


def read_insert_log(since_size: int = 0) -> list[dict]:
    if not INSERT_LOG.exists():
        return []
    data = INSERT_LOG.read_bytes()
    records = []
    for line in data[since_size:].decode("utf-8", "replace").splitlines():
        try:
            records.append(json.loads(line))
        except json.JSONDecodeError:
            continue
    return records


def insert_log_size() -> int:
    return INSERT_LOG.stat().st_size if INSERT_LOG.exists() else 0


FINAL_READY = re.compile(
    r"^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d+Z)\s+INFO\s+final text is ready for commit"
)
ANSI = re.compile(r"\x1b\[[0-9;]*m")


def final_text_time_since(start_wall: float, end_wall: float | None = None) -> float | None:
    """Timestamp of the daemon's `final text is ready for commit` marker.

    The marker carries no transcript (only a character count), so it is safe
    for the default log. Parsing the tracing timestamp instead of the journal
    receipt time keeps the anchor within microseconds of the FinalText event.
    """
    end = end_wall if end_wall is not None else time.time()
    try:
        output = subprocess.check_output(
            [
                "journalctl",
                "--user",
                "-u",
                "wrone-daemon",
                "--since",
                f"@{start_wall:.6f}",
                "--until",
                f"@{end:.6f}",
                "-o",
                "cat",
            ],
            text=True,
            stderr=subprocess.DEVNULL,
        )
    except (subprocess.CalledProcessError, FileNotFoundError):
        return None
    for line in output.splitlines():
        match = FINAL_READY.search(ANSI.sub("", line.strip()))
        if match:
            return datetime.fromisoformat(match.group(1).replace("Z", "+00:00")).timestamp()
    return None


def active_window(records: list[dict] | None = None) -> str | None:
    """Window currently reporting `is-active` in the whole log.

    A plain "last record with active=true" is wrong: the previously focused
    window logs `active=false` after the new window logs `active=true`, and a
    stale true would then be reported as the focused window.
    """
    if records is None:
        records = read_insert_log()
    current = None
    for record in records:
        if record.get("kind") != "active":
            continue
        if record.get("active"):
            current = record["window"]
        elif record.get("window") == current:
            current = None
    return current


def insertions(records: list[dict]) -> list[dict]:
    return [record for record in records if record.get("kind") == "insert"]


BRIDGE = os.environ.get("WRONE_INPUT_BRIDGE", "10.0.2.2:8877")


def bridge(request: dict, timeout: float = 3.0) -> dict:
    """Send one command to the QMP input bridge; raise on any failure.

    GNOME Wayland rejects wtype (no virtual-keyboard protocol), so focus
    switching must go through QEMU's emulated keyboard.  A silent failure here
    would make every "no cross-app commit" observation meaningless, hence the
    hard error.
    """
    host, port = BRIDGE.rsplit(":", 1)
    with socket.create_connection((host, int(port)), timeout=timeout) as conn:
        conn.settimeout(timeout)
        conn.sendall((json.dumps(request) + "\n").encode())
        data = b""
        while not data.endswith(b"\n"):
            chunk = conn.recv(4096)
            if not chunk:
                break
            data += chunk
    if not data:
        raise RuntimeError(f"input bridge returned nothing for {request!r}")
    reply = json.loads(data)
    if not reply.get("ok"):
        raise RuntimeError(f"input bridge failed for {request!r}: {reply}")
    return reply


def alt_tab() -> None:
    bridge({"cmd": "alt-tab"})


def send_key(key: str) -> None:
    bridge({"cmd": "key", "keys": key})


def send_keys(keys: list[str]) -> None:
    bridge({"cmd": "keys", "keys": keys})


def play_clip(path: str, target: str | None = None) -> float:
    """Play a WAV through the virtual sink; returns playback wall time."""
    command = ["pw-play", "--volume", "1.0"]
    if target:
        command += ["--target", target]
    command.append(path)
    started = time.monotonic()
    subprocess.run(command, check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return time.monotonic() - started


def wait_for(predicate, timeout: float, interval: float = 0.05):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = predicate()
        if value:
            return value
        time.sleep(interval)
    return None
