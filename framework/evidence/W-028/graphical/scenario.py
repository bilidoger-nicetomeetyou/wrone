#!/usr/bin/env python3
"""W-028 graphical-VM scenarios.

Runs inside the GNOME Wayland guest and exercises the four acceptance cases
that cannot be covered by the headless fault suite:

  live_ibus_focus             focus switch during a live dictation
  audio_hotplug               capture device removal and reappearance
  daemon_kill_live_dictation  SIGKILL the daemon while Listening
  suspend_resume              S3 suspend, wake, then dictate again

The first three scenarios are self-contained.  `suspend_resume` writes a
marker immediately before `systemctl suspend`; the host runner watches for the
marker, wakes the VM through QMP and lets this process continue.  Run it via
`framework/evidence/W-028/graphical/run-graphical.sh`, not by hand, unless a
human is ready to press the VM's power button.

Evidence: one JSON document plus a Markdown summary in $WRONE_EVIDENCE, with
raw per-scenario logs next to it.  Every check is asserted; a failed check is
written as FAIL and the process exits non-zero.
"""
from __future__ import annotations

import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
import time
import traceback
from datetime import datetime, timezone

import wrone_harness as h
from stress import focus_window

HERE = pathlib.Path(__file__).resolve().parent
EVIDENCE = pathlib.Path(os.environ.get("WRONE_EVIDENCE", "/tmp/w028-graphical/evidence"))
LOG_DIR = EVIDENCE / "logs"
CLIP = os.environ.get("WRONE_SPEECH_CLIP", "/home/user/wrone-assets/media/speech.wav")
SINK = "wrone-vm-sink"
SOURCE = "wrone-vm-mic"
AUDIO_SETUP = os.environ.get(
    "WRONE_AUDIO_SETUP", "/home/user/wrone-assets/guest/audio-setup.sh"
)
EXPECTED_PREFIX = "这是第一种"

RESULTS: dict[str, dict] = {}


# --------------------------------------------------------------------- helpers
def now_iso() -> str:
    return datetime.now(timezone.utc).astimezone().isoformat(timespec="seconds")


def run(
    command: list[str],
    timeout: float | None = 30,
    check: bool = False,
    env: dict | None = None,
) -> subprocess.CompletedProcess:
    return subprocess.run(
        command,
        capture_output=True,
        text=True,
        timeout=timeout,
        check=check,
        env=env,
    )


def status_state() -> str:
    try:
        output = run(["wrone", "status"], timeout=5).stdout
    except (OSError, subprocess.TimeoutExpired):
        return "unavailable"
    for line in output.splitlines():
        if line.startswith("state:"):
            return line.split(":", 1)[1].strip()
    return "unavailable"


def wait_state(expected: str, timeout: float) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if status_state() == expected:
            return True
        time.sleep(0.2)
    return False


def daemon_pid() -> int | None:
    result = run(["pgrep", "-x", "wrone"], timeout=3)
    for line in result.stdout.splitlines():
        if line.strip().isdigit():
            return int(line.strip())
    return None


def engine_pid() -> int | None:
    result = run(["pgrep", "-x", "wrone-ibus"], timeout=3)
    for line in result.stdout.splitlines():
        if line.strip().isdigit():
            return int(line.strip())
    return None


def engine_name() -> str:
    return run(["ibus", "engine"], timeout=5).stdout.strip()


def wait_engine(expected: str, timeout: float = 20) -> bool:
    """IBus may answer empty while it reconnects to the engine after resume."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if engine_name() == expected:
            return True
        time.sleep(0.5)
    return False


def audio_nodes() -> list[str]:
    result = run(["pw-dump", "--no-colors"], timeout=10)
    if result.returncode != 0:
        return []
    try:
        objects = json.loads(result.stdout)
    except json.JSONDecodeError:
        return []
    names = []
    for obj in objects:
        name = obj.get("info", {}).get("props", {}).get("node.name", "")
        if name in (SINK, SOURCE):
            names.append(name)
    return sorted(names)


def capture_nodes() -> int:
    return sum(1 for _ in run(["pgrep", "-x", "pw-record"], timeout=3).stdout.splitlines())


def display_device() -> str:
    result = run(["lspci", "-nn"], timeout=5)
    for line in result.stdout.splitlines():
        if re.search(r"VGA|Display|3D", line, re.IGNORECASE):
            return line.strip()
    return "unknown"


def check(checks: list[dict], name: str, ok: bool, detail: object = "") -> bool:
    checks.append({"name": name, "ok": bool(ok), "detail": detail})
    print(f"  {'PASS' if ok else 'FAIL'} {name}" + (f": {detail}" if detail else ""))
    return bool(ok)


def ensure_idle(timeout: float = 10) -> None:
    if status_state() == "Listening":
        h.send_key("esc")
    wait_state("Idle", timeout)


def start_apps() -> None:
    """Restart the instrumented A (text) and B (password) windows."""
    run(["pkill", "-f", "app[.]py --name"], timeout=5)
    time.sleep(0.5)
    h.INSERT_LOG.parent.mkdir(parents=True, exist_ok=True)
    h.INSERT_LOG.unlink(missing_ok=True)
    env = os.environ.copy()
    env["WRONE_EVIDENCE"] = str(EVIDENCE)
    handles = []
    for name, kind in (("A", "text"), ("B", "password")):
        app_log = LOG_DIR / f"app-{name}.log"
        handles.append(
            subprocess.Popen(
                [sys.executable, str(HERE / "app.py"), "--name", name, "--type", kind],
                env=env,
                stdin=subprocess.DEVNULL,
                stdout=app_log.open("wb"),
                stderr=subprocess.STDOUT,
                start_new_session=True,
            )
        )
    time.sleep(2.5)
    for handle in handles:
        if handle.poll() is not None:
            raise RuntimeError(f"instrumented app exited with {handle.returncode}")


def set_engine() -> None:
    # IBus exits non-zero when it cannot run setxkbmap for the X11 fallback on
    # Wayland ("Cannot open display :0"); the engine selection still happens.
    # Verify the selection itself instead of the CLI status.
    run(["ibus", "engine", "wrone"], timeout=10)
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        if engine_pid() and wait_engine("wrone", 1):
            time.sleep(1.0)
            return
        time.sleep(0.2)
    raise RuntimeError("wrone-ibus did not start")


def wait_bridge(timeout: float = 45) -> bool:
    """Wait until the guest-to-host bridge is stable again.

    NetworkManager tears the default route down for S3 and recreates it after
    resume; a single successful connect is not enough, the route can vanish
    again while the compositor is still reconnecting.
    """
    deadline = time.monotonic() + timeout
    streak = 0
    while time.monotonic() < deadline:
        try:
            h.bridge({"cmd": "ping"})
            streak += 1
            if streak >= 3:
                return True
        except (OSError, RuntimeError):
            streak = 0
        time.sleep(0.5)
    return False


def focus_start(timeout: float = 8) -> bool:
    """Leave A and re-enter it so a new focus-triggered session starts."""
    if not wait_bridge(30):
        return False
    for attempt in range(3):
        try:
            focus_window("B")
            time.sleep(0.25)
            if focus_window("A"):
                break
        except (OSError, RuntimeError):
            if attempt == 2:
                return False
            time.sleep(1.0)
    else:
        return False
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if status_state() == "Listening":
            return True
        time.sleep(0.1)
    return False


def play() -> subprocess.Popen:
    return subprocess.Popen(
        ["pw-play", "--volume", "1.0", "--target", SINK, CLIP],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def inserts_since(cursor: int) -> list[dict]:
    return [record for record in h.read_insert_log(cursor) if record["kind"] == "insert"]


def wait_commit(cursor: int, timeout: float = 12) -> list[dict]:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        records = inserts_since(cursor)
        if records:
            return records
        time.sleep(0.2)
    return []


def wait_audio_nodes(present: bool, timeout: float = 15) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        found = {SINK, SOURCE}.issubset(set(audio_nodes()))
        if found == present:
            return True
        time.sleep(0.2)
    return False


def restore_audio() -> None:
    run(["bash", AUDIO_SETUP], timeout=30)
    wait_audio_nodes(True, 15)


def start_notification_monitor(path: pathlib.Path) -> subprocess.Popen:
    path.parent.mkdir(parents=True, exist_ok=True)
    handle = path.open("wb")
    return subprocess.Popen(
        [
            "stdbuf",
            "-oL",
            "-eL",
            "dbus-monitor",
            "--session",
            "interface=org.freedesktop.Notifications",
        ],
        stdout=handle,
        stderr=subprocess.STDOUT,
        start_new_session=True,
    )


def journal_since(epoch: float, unit: str | None = None) -> str:
    command = ["journalctl", f"--since=@{int(epoch)}", "--no-pager"]
    if unit:
        command += ["--user", "-u", unit]
    return run(command, timeout=20).stdout


def graphical_session() -> str:
    """Session ID of the active Wayland display; it changes across reboots."""
    result = run(["loginctl", "show-user", "<USER>", "-p", "Display", "--value"], timeout=5)
    session = result.stdout.strip()
    if session:
        return session
    for line in run(["loginctl", "list-sessions", "--no-legend"], timeout=5).stdout.splitlines():
        fields = line.split()
        if len(fields) >= 6 and fields[2] == "<USER>" and fields[3] == "seat0":
            return fields[0]
    return ""


def snapshot() -> dict:
    session = graphical_session()
    locked = run(
        ["loginctl", "show-session", session, "-p", "LockedHint", "--value"], timeout=5
    ).stdout.strip() if session else "no-session"
    return {
        "at": now_iso(),
        "state": status_state(),
        "daemon_pid": daemon_pid(),
        "engine_pid": engine_pid(),
        "engine": engine_name(),
        "audio_nodes": audio_nodes(),
        "session": session,
        "locked": locked,
        "display": display_device(),
    }


# ------------------------------------------------------------------- scenarios
def scenario_live_ibus_focus(checks: list[dict]) -> dict:
    ensure_idle()
    attempts = 3
    cancelled = []
    for index in range(attempts):
        cursor = h.insert_log_size()
        started = time.monotonic()
        if not focus_start():
            raise RuntimeError(f"dictation did not start on attempt {index + 1}")
        playback = play()
        time.sleep(0.9)
        h.alt_tab()  # move to the password window while Listening
        switched = time.monotonic()
        playback.wait(timeout=15)
        time.sleep(2.0)
        inserts = inserts_since(cursor)
        cancelled.append(
            {
                "attempt": index + 1,
                "started_at": started,
                "switched_at": switched,
                "state_after": status_state(),
                "inserts": inserts,
                "active_after": h.active_window(),
            }
        )
        check(
            checks,
            f"live switch {index + 1}: no commit after focus-out",
            not inserts,
            inserts,
        )
        if status_state() == "Listening":
            h.send_key("esc")
            wait_state("Idle", 5)

    # The password window is focused; re-enter A and let one utterance finish.
    cursor = h.insert_log_size()
    if not focus_start():
        raise RuntimeError("dictation did not restart after the live switches")
    playback = play()
    playback.wait(timeout=15)
    inserts = wait_commit(cursor)
    check(
        checks,
        "next focus after a live switch commits",
        bool(inserts) and inserts[0]["window"] == "A",
        inserts,
    )
    check(
        checks,
        "committed text matches the speech clip",
        bool(inserts) and EXPECTED_PREFIX in inserts[0]["text"],
        inserts[0]["text"] if inserts else "",
    )
    check(checks, "engine stayed selected", engine_name() == "wrone", engine_name())
    return {"attempts": cancelled, "final_inserts": inserts}


def scenario_audio_hotplug(checks: list[dict]) -> dict:
    ensure_idle()
    restore_audio()
    gateway = pathlib.Path(AUDIO_SETUP)
    if not gateway.exists():
        raise RuntimeError(f"missing guest audio helper: {gateway}")

    # Remove the virtual capture device.
    run(["systemctl", "--user", "stop", "wrone-vm-loopback.service"], timeout=20)
    removed = wait_audio_nodes(False, 15)
    check(checks, "capture device removed", removed, audio_nodes())
    if not removed:
        restore_audio()
        raise RuntimeError("virtual audio device did not disappear")

    notify_log = LOG_DIR / "notifications-audio-hotplug.log"
    monitor = start_notification_monitor(notify_log)
    try:
        cursor = h.insert_log_size()
        focus_window("B")
        time.sleep(0.25)
        focus_window("A")
        time.sleep(4.0)
        state = status_state()
        inserts = inserts_since(cursor)
        check(checks, "dictation does not enter Listening without a device", state != "Listening", state)
        check(checks, "no text is committed without a device", not inserts, inserts)
    finally:
        monitor.terminate()
        monitor.wait(timeout=5)
        notifications = notify_log.read_text(errors="replace")
        check(
            checks,
            "explicit audio error is shown to the user",
            bool(re.search(r"wrone: audio error.*" + re.escape(SOURCE), notifications)),
            "notification log",
        )
        restore_audio()

    check(checks, "capture device is available again", wait_audio_nodes(True, 15), audio_nodes())
    if not focus_start():
        raise RuntimeError("dictation did not start after audio recovery")
    check(checks, "next dictation starts after hotplug", status_state() == "Listening", status_state())
    cursor = h.insert_log_size()
    playback = play()
    playback.wait(timeout=15)
    inserts = wait_commit(cursor)
    check(checks, "next dictation commits after hotplug", bool(inserts), inserts)
    check(
        checks,
        "audio used the available device",
        bool(inserts) and EXPECTED_PREFIX in inserts[0]["text"],
        inserts[0]["text"] if inserts else "",
    )
    return {"notification_excerpt": notifications[-1200:], "inserts": inserts}


def scenario_daemon_kill_live_dictation(checks: list[dict]) -> dict:
    ensure_idle()
    if not focus_start():
        raise RuntimeError("dictation did not start before the kill")
    old_pid = daemon_pid()
    old_engine = engine_pid()
    check(checks, "dictation is live before the kill", status_state() == "Listening", status_state())
    cursor = h.insert_log_size()
    killed_at = time.time()
    playback = play()
    time.sleep(1.0)
    result = run(["systemctl", "--user", "kill", "-s", "KILL", "wrone-daemon.service"], timeout=15)
    check(checks, "daemon SIGKILL was delivered", result.returncode == 0, result.stderr.strip())
    playback.wait(timeout=15)

    deadline = time.monotonic() + 90
    new_pid = None
    while time.monotonic() < deadline:
        candidate = daemon_pid()
        if candidate is not None and candidate != old_pid:
            new_pid = candidate
            break
        time.sleep(0.5)
    check(checks, "systemd restarted the daemon", new_pid is not None, {"old": old_pid, "new": new_pid})
    if new_pid is None:
        raise RuntimeError("daemon did not restart")
    if not wait_state("Idle", 60):
        raise RuntimeError("restarted daemon never reached Idle")
    # Model loading precedes socket readiness; give the pipeline a moment.
    time.sleep(1.0)
    inserts = inserts_since(cursor)
    check(checks, "interrupted dictation does not commit partial text", not inserts, inserts)
    check(checks, "no orphan pw-record after the kill", capture_nodes() == 0, capture_nodes())
    check(checks, "the IBus engine survived the daemon kill", engine_pid() == old_engine, {"before": old_engine, "after": engine_pid()})

    if not focus_start():
        raise RuntimeError("dictation did not start after daemon recovery")
    check(checks, "next focus starts a new dictation", status_state() == "Listening", status_state())
    cursor = h.insert_log_size()
    playback = play()
    playback.wait(timeout=15)
    inserts = wait_commit(cursor)
    check(checks, "next dictation commits after daemon recovery", bool(inserts), inserts)
    check(
        checks,
        "committed text matches the speech clip",
        bool(inserts) and EXPECTED_PREFIX in inserts[0]["text"],
        inserts[0]["text"] if inserts else "",
    )
    return {
        "killed_at": killed_at,
        "old_pid": old_pid,
        "new_pid": new_pid,
        "engine_pid": old_engine,
        "inserts": inserts,
        "journal": journal_since(killed_at, "wrone-daemon")[-4000:],
    }


def scenario_suspend_resume(checks: list[dict], marker: pathlib.Path) -> dict:
    ensure_idle()
    restore_audio()
    before = snapshot()
    check(checks, "audio is ready before suspend", {SINK, SOURCE}.issubset(set(before["audio_nodes"])), before["audio_nodes"])
    marker.parent.mkdir(parents=True, exist_ok=True)
    marker.write_text(json.dumps(before, ensure_ascii=False) + "\n")
    suspended_at = time.time()
    mono_before = time.monotonic()
    boot_before = time.clock_gettime(time.CLOCK_BOOTTIME)
    result = run(["sudo", "-n", "systemctl", "suspend"], timeout=180)
    check(checks, "systemctl suspend succeeded", result.returncode == 0, result.stderr.strip())
    # `systemctl suspend` can return as soon as the sleep job starts, before
    # the kernel actually suspends. CLOCK_BOOTTIME keeps counting through S3
    # while CLOCK_MONOTONIC stops, so their difference is time really slept.
    # Waiting for that jump guarantees every check below is post-resume.
    slept_s = 0.0
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline:
        slept_s = (time.clock_gettime(time.CLOCK_BOOTTIME) - boot_before) - (
            time.monotonic() - mono_before
        )
        if slept_s >= 2.0:
            break
        time.sleep(0.25)
    resumed_at = time.time()
    check(checks, "system was really suspended (S3) and resumed", slept_s >= 2.0, round(slept_s, 2))
    # PipeWire and IBus reattach asynchronously after S3; give them a bounded
    # settle window so a transient empty answer is not recorded as a failure.
    wait_audio_nodes(True, 20)
    wait_engine("wrone", 20)
    after = snapshot()
    check(checks, "graphical session is unlocked after resume", after["locked"] == "no", after["locked"])
    check(checks, "daemon is running after resume", after["daemon_pid"] is not None, after["daemon_pid"])
    check(checks, "audio devices survived resume", {SINK, SOURCE}.issubset(set(after["audio_nodes"])), after["audio_nodes"])
    check(checks, "IBus engine is still selected after resume", after["engine"] == "wrone", after["engine"])
    if not wait_state("Idle", 30):
        raise RuntimeError("daemon did not reach Idle after resume")
    check(checks, "input bridge is reachable after resume", wait_bridge(45), "10.0.2.2:8877")
    if not focus_start():
        raise RuntimeError("dictation did not start after resume")
    check(checks, "dictation starts after resume", status_state() == "Listening", status_state())
    cursor = h.insert_log_size()
    playback = play()
    playback.wait(timeout=15)
    inserts = wait_commit(cursor)
    check(checks, "dictation commits after resume", bool(inserts), inserts)
    check(
        checks,
        "committed text matches the speech clip",
        bool(inserts) and EXPECTED_PREFIX in inserts[0]["text"],
        inserts[0]["text"] if inserts else "",
    )
    kernel_log = run(
        ["journalctl", "-k", f"--since=@{int(suspended_at) - 5}", "--no-pager"], timeout=20
    ).stdout
    return {
        "before": before,
        "after": after,
        "suspended_at": suspended_at,
        "resumed_at": resumed_at,
        "sleep_s": slept_s,
        "inserts": inserts,
        "kernel_suspend_resume": "\n".join(
            line
            for line in kernel_log.splitlines()
            if re.search(r"PM: suspend entry|PM: Waking up|PM: suspend exit", line)
        ),
    }


# ---------------------------------------------------------------------- report
def write_reports(document: dict) -> None:
    stamp = document["run_id"]
    json_path = EVIDENCE / f"graphical-{stamp}.json"
    md_path = EVIDENCE / f"graphical-{stamp}.md"
    json_path.write_text(json.dumps(document, indent=2, ensure_ascii=False) + "\n")
    json_path.chmod(0o600)

    lines = [
        "# W-028 graphical VM scenarios",
        "",
        f"- run: `{stamp}`",
        f"- started: {document['started_at']}",
        f"- duration: {document['duration_s']:.1f} s",
        f"- wrone: `{document['session']['wrone_version']}`",
        f"- display: `{document['display']}`",
        f"- result: **{document['summary']['status'].upper()}**",
        f"- pass: {document['summary']['pass']}  fail: {document['summary']['fail']}",
        "",
        "## Scenarios",
        "",
        "| scenario | result | checks |",
        "|---|---|---|",
    ]
    for name, scenario in document["scenarios"].items():
        passed = sum(1 for item in scenario["checks"] if item["ok"])
        lines.append(
            f"| `{name}` | {scenario['status'].upper()} | {passed}/{len(scenario['checks'])} |"
        )
    for name, scenario in document["scenarios"].items():
        lines += ["", f"### {name}", "", f"- status: **{scenario['status'].upper()}**", ""]
        for item in scenario["checks"]:
            mark = "PASS" if item["ok"] else "FAIL"
            detail = f" — `{item['detail']}`" if item["detail"] not in ("", None) else ""
            lines.append(f"- {mark}: {item['name']}{detail}")
        if scenario.get("error"):
            lines += ["", "```", scenario["error"].rstrip(), "```"]
    notes = document.get("notes") or []
    if notes:
        lines += ["", "## Notes", ""] + [f"- {note}" for note in notes]
    md_path.write_text("\n".join(lines) + "\n")
    print(f"wrote {json_path}")
    print(f"wrote {md_path}")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--scenarios",
        default="live_ibus_focus,audio_hotplug,daemon_kill_live_dictation,suspend_resume",
        help="comma-separated scenario list",
    )
    parser.add_argument(
        "--suspend-marker",
        default=str(EVIDENCE / "suspend-marker"),
        help="file written immediately before suspend; the host watches it",
    )
    parser.add_argument("--run-id", default=None)
    args = parser.parse_args()

    EVIDENCE.mkdir(parents=True, exist_ok=True)
    LOG_DIR.mkdir(parents=True, exist_ok=True)
    marker = pathlib.Path(args.suspend_marker)

    version = run(["wrone", "--version"], timeout=10).stdout.strip()
    started_at = now_iso()
    started = time.monotonic()
    graphical = graphical_session()
    session = {
        "host": run(["hostname"], timeout=5).stdout.strip(),
        "kernel": run(["uname", "-r"], timeout=5).stdout.strip(),
        # The host runner reaches the guest over SSH, where XDG_SESSION_TYPE is
        # "tty"; the graphical session's real type comes from logind.
        "session_type": run(
            ["loginctl", "show-session", graphical, "-p", "Type", "--value"], timeout=5
        ).stdout.strip()
        or os.environ.get("XDG_SESSION_TYPE", "unset"),
        "wayland_display": os.environ.get("WAYLAND_DISPLAY", "unset"),
        "display": display_device(),
        "ibus_engine": engine_name(),
        "wrone_version": version,
        "ibus_binary_sha256": run(["sha256sum", "/usr/bin/wrone-ibus"], timeout=5).stdout.split()[0],
        "session_id": graphical_session(),
        "lock_enabled": run(
            ["gsettings", "get", "org.gnome.desktop.screensaver", "lock-enabled"], timeout=5
        ).stdout.strip(),
        "lock_on_suspend": run(
            ["gsettings", "get", "org.gnome.desktop.screensaver", "ubuntu-lock-on-suspend"],
            timeout=5,
        ).stdout.strip(),
    }

    start_apps()
    set_engine()
    ensure_idle()
    # A fresh focus proves the harness itself is healthy before the scenarios.
    if not focus_start():
        raise SystemExit("precondition failed: focus-triggered dictation did not start")
    h.send_key("esc")
    wait_state("Idle", 10)

    mapping = {
        "live_ibus_focus": lambda checks: scenario_live_ibus_focus(checks),
        "audio_hotplug": lambda checks: scenario_audio_hotplug(checks),
        "daemon_kill_live_dictation": lambda checks: scenario_daemon_kill_live_dictation(checks),
        "suspend_resume": lambda checks: scenario_suspend_resume(checks, marker),
    }
    for name in args.scenarios.split(","):
        name = name.strip()
        if not name:
            continue
        if name not in mapping:
            raise SystemExit(f"unknown scenario: {name}")
        print(f"== {name} ==")
        scenario_started = time.monotonic()
        checks: list[dict] = []
        error = None
        detail: dict = {}
        try:
            detail = mapping[name](checks) or {}
        except Exception:  # noqa: BLE001 - evidence must capture every failure
            error = traceback.format_exc()
            print(error)
        status = "pass" if error is None and all(item["ok"] for item in checks) else "fail"
        RESULTS[name] = {
            "status": status,
            "started_at": now_iso(),
            "duration_s": time.monotonic() - scenario_started,
            "checks": checks,
            "detail": detail,
            "error": error,
        }
        print(f"-- {name}: {status.upper()}")

    passed = sum(1 for scenario in RESULTS.values() if scenario["status"] == "pass")
    failed = len(RESULTS) - passed
    document = {
        "run_id": args.run_id or datetime.now().strftime("%Y%m%d-%H%M%S"),
        "started_at": started_at,
        "duration_s": time.monotonic() - started,
        "session": session,
        "display": display_device(),
        "scenarios": RESULTS,
        "summary": {
            "status": "pass" if failed == 0 else "fail",
            "pass": passed,
            "fail": failed,
        },
        "notes": [
            "QEMU's virtio-vga guest driver hangs in D state after S3 on this kernel; "
            "the suspend scenario requires the VM to be started with -vga std. "
            "The display device is recorded above.",
            "The scenarios drive real PipeWire, IBus and a GTK client in the Wayland "
            "session; the only injected input is the QEMU keyboard used to move focus.",
        ],
    }
    write_reports(document)
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
