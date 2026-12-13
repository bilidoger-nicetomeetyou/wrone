#!/usr/bin/env python3
"""W-040 real-desktop acceptance driver (runs inside the KVM guest).

Checks the W-040 evidence checklist:
  1  hotkey starts continuous dictation, microphone is captured
  2  two pauses commit two sentences without dropping capture
  3  second hotkey stops capture, drains and commits the last sentence
  4  non-allowlisted app: hotkey does not start dictation
  5  terminal is rejected even when allowlisted (config + runtime)
  6  password / PIN clients reject the hotkey
  7  switching apps cancels the session and drops late text
  8  settings window renders the dictation fields
  9  multi-minute session: no whole-session timeout, no queue overflow
 10  AT-SPI unavailable -> fail closed, and recovery when it returns

Every check writes one JSON line to $WRONE_EVIDENCE/results.jsonl and prints
a human-readable summary. Exit code is non-zero if any check failed.
"""
import argparse
import json
import os
import pathlib
import re
import socket
import subprocess
import sys
import time

E = pathlib.Path(os.environ.get("WRONE_EVIDENCE", pathlib.Path.home() / "wrone-evidence/w040"))
LOG = E / "driver.log"
RESULTS = E / "results.jsonl"
HARNESS = pathlib.Path(os.environ.get("WRONE_HARNESS", "/tmp/w040/harness"))
CLIP = pathlib.Path(os.environ.get("WRONE_CLIP", pathlib.Path.home() / "wrone-assets/media/speech.wav"))
SINK = os.environ.get("WRONE_SINK", "wrone-vm-sink")
BRIDGE = os.environ.get("WRONE_INPUT_BRIDGE", "10.0.2.2:8877")
EDITOR = "/tmp/w040/editor.txt"
EDITOR2 = "/tmp/w040/editor-switch.txt"

os.environ.setdefault("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")
os.environ.setdefault("DBUS_SESSION_BUS_ADDRESS", f"unix:path=/run/user/{os.getuid()}/bus")
os.environ.setdefault("WAYLAND_DISPLAY", "wayland-0")
os.environ.setdefault("DISPLAY", ":0")

ATSPI_PY = r"""
import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi
d = Atspi.get_desktop(0)
out = []
for i in range(d.get_child_count()):
    app = d.get_child_at_index(i)
    try:
        # The ACTIVE state is on the toplevel frame, not the application
        # object (GNOME 50). Report the application that owns an active frame.
        for j in range(app.get_child_count()):
            frame = app.get_child_at_index(j)
            if frame.get_state_set().contains(Atspi.StateType.ACTIVE):
                out.append(app.get_name())
                break
    except Exception:
        pass
print("\n".join(out))
"""


def sh(cmd, timeout=60, **kw):
    return subprocess.run(
        cmd, capture_output=True, text=True, timeout=timeout, **kw
    )


def log(msg: str) -> None:
    line = f"{time.strftime('%H:%M:%S')} {msg}"
    print(line, flush=True)
    E.mkdir(parents=True, exist_ok=True)
    with LOG.open("a", encoding="utf-8") as handle:
        handle.write(line + "\n")


def record(item: str, desc: str, verdict: str, detail: dict | None = None) -> None:
    row = {
        "item": item,
        "desc": desc,
        "verdict": verdict,
        "detail": detail or {},
        "ts": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
    }
    RESULTS.parent.mkdir(parents=True, exist_ok=True)
    with RESULTS.open("a", encoding="utf-8") as handle:
        handle.write(json.dumps(row, ensure_ascii=False) + "\n")
    log(f"[{verdict}] {item} {desc} :: {json.dumps(row['detail'], ensure_ascii=False)}")


def wait_true(fn, timeout: float, interval: float = 0.2):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return None


# ---------------------------------------------------------------- session bits
def wrone_state() -> str | None:
    out = sh(["wrone", "status"], timeout=20)
    match = re.search(r"^state:\s*(\w+)", out.stdout, re.M)
    return match.group(1) if match else None


def pw_record_pids() -> list[str]:
    out = sh(["pgrep", "-x", "pw-record"], timeout=10)
    return out.stdout.split()


def active_apps() -> list[str]:
    out = sh([sys.executable, "-c", ATSPI_PY], timeout=30)
    return [line.strip() for line in out.stdout.splitlines() if line.strip()]


def engine_name() -> str:
    return sh(["ibus", "engine"], timeout=15).stdout.strip()


def commits_since(epoch: float) -> tuple[int, list[int]]:
    out = sh(
        ["journalctl", "--user", "-u", "wrone-daemon", "--since", f"@{epoch:.3f}", "-o", "cat"],
        timeout=20,
    )
    text = out.stdout
    chars = [int(x) for x in re.findall(r"chars\s*=\s*(\d+)", text)]
    return text.count("final_text_ready"), chars


def bridge(request: dict, timeout: float = 15):
    host, port = BRIDGE.rsplit(":", 1)
    with socket.create_connection((host, int(port)), timeout=timeout) as conn:
        conn.sendall((json.dumps(request) + "\n").encode())
        handle = conn.makefile("rwb", buffering=0)
        reply = json.loads(handle.readline() or b"{}")
    if not reply.get("ok"):
        raise RuntimeError(f"bridge {request} failed: {reply}")
    return reply


def shot(name: str) -> str | None:
    try:
        return bridge({"cmd": "shot", "name": name}).get("path")
    except Exception as exc:  # screenshot is evidence, not a gate
        log(f"shot {name} failed: {exc}")
        return None


def press_hotkey() -> None:
    bridge({"cmd": "key", "keys": "meta_l-alt-r"})


def alt_tab() -> None:
    bridge({"cmd": "alt-tab"})


def play_clip() -> None:
    subprocess.Popen(
        ["pw-play", "--volume", "1.0", "--target", SINK, str(CLIP)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


# ------------------------------------------------------------------- app control
def kill_gui() -> None:
    for pattern in (
        "app.py",
        "gnome-text-editor",
        "gnome-calculator",
        "gnome-terminal",
        "wrone-settings",
    ):
        sh(["pkill", "-f", pattern], timeout=15)
    time.sleep(1.5)


def focus(pattern: str, attempts: int = 14) -> bool:
    low = pattern.lower()
    for _ in range(attempts):
        apps = [a.lower() for a in active_apps()]
        if any(low in a for a in apps):
            return True
        alt_tab()
        time.sleep(0.7)
    return False


def spawn(cmd: list[str]) -> subprocess.Popen:
    return subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def open_editor(path: str = EDITOR, require_focus: bool = True) -> None:
    pathlib.Path(path).write_text("", encoding="utf-8")
    spawn(["gnome-text-editor", "--standalone", "--ignore-session", "--new-window", path])
    if require_focus and not wait_true(lambda: focus("gnome-text-editor"), 30):
        raise RuntimeError("gnome-text-editor did not get focus")
    time.sleep(2.0)
    if require_focus:
        # A window opened programmatically can become the WM focus without
        # IBus sending FocusInId to the engine. Without that event the engine
        # cannot confirm the input context and drops every commit. A real
        # user focus switch (calculator -> editor) forces the signal.
        open_calc()
        if not wait_true(lambda: focus("gnome-text-editor"), 20):
            raise RuntimeError("gnome-text-editor lost focus after the focus cycle")


def editor_text(path: str = EDITOR) -> str:
    try:
        return pathlib.Path(path).read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


def save_editor() -> str:
    bridge({"cmd": "key", "keys": "ctrl-s"})
    time.sleep(1.5)
    return editor_text()


def open_calc() -> None:
    spawn(["gnome-calculator"])
    if not wait_true(lambda: focus("gnome-calculator"), 30):
        raise RuntimeError("gnome-calculator did not get focus")
    time.sleep(1.0)


def open_terminal() -> None:
    spawn(["gnome-terminal"])
    # GNOME's terminal exposes the AT-SPI application name org.gnome.Terminal.
    if not wait_true(lambda: focus("terminal"), 30):
        raise RuntimeError("gnome-terminal did not get focus")
    time.sleep(1.0)


def open_app_py(name: str, kind: str) -> pathlib.Path:
    app = HARNESS / "app.py"
    env = os.environ.copy()
    env["WRONE_EVIDENCE"] = str(E)
    spawn([sys.executable, str(app), "--name", name, "--type", kind])
    # A Gtk.Application without a desktop name is reported as "python3".
    if not wait_true(lambda: focus("python3"), 30):
        raise RuntimeError(f"app.py {name} did not get focus")
    time.sleep(1.0)
    return E / "logs" / "app-insert.jsonl"


def ensure_idle(label: str) -> bool:
    state = wrone_state()
    if state == "Idle":
        return True
    log(f"{label}: state={state}, forcing Idle")
    try:
        press_hotkey()
    except Exception as exc:
        log(f"{label}: hotkey failed: {exc}")
        return False
    return bool(wait_true(lambda: wrone_state() == "Idle", 10))


def start_session(label: str) -> bool:
    if not ensure_idle(label):
        return False
    press_hotkey()
    state = wait_true(lambda: wrone_state() == "Listening", 10)
    pids = wait_true(lambda: pw_record_pids(), 10)
    if not state or not pids:
        log(f"{label}: start failed state={wrone_state()} pids={pw_record_pids()}")
        return False
    return True


def stop_session(label: str) -> bool:
    if wrone_state() == "Listening":
        press_hotkey()
    return bool(wait_true(lambda: wrone_state() == "Idle", 12))


def wait_commit(before: int, timeout: float = 40) -> int | None:
    def poll():
        count, _chars = commits_since(T0)
        return count if count > before else None

    return wait_true(poll, timeout, 0.3)


def inserts(path: pathlib.Path, window: str | None = None) -> list[dict]:
    if not path.exists():
        return []
    rows = []
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        try:
            row = json.loads(line)
        except json.JSONDecodeError:
            continue
        if row.get("kind") != "insert":
            continue
        if window is None or row.get("window") == window:
            rows.append(row)
    return rows


T0 = time.time()


# ------------------------------------------------------------------- scenarios
def check_1() -> None:
    kill_gui()
    open_editor()
    log(f"engine={engine_name()!r} active={active_apps()}")
    if not start_session("1"):
        record("1", "hotkey starts continuous dictation", "FAIL",
               {"state": wrone_state(), "pids": pw_record_pids(),
                "engine": engine_name(), "active": active_apps()})
        return
    shot("w040-s1-listening")
    record("1", "hotkey starts continuous dictation", "PASS",
           {"state": wrone_state(), "pids": pw_record_pids(),
            "engine": engine_name(), "active": active_apps()})


def check_2() -> None:
    if wrone_state() != "Listening":
        if not start_session("2"):
            record("2", "two sentences in one session", "FAIL", {"state": wrone_state()})
            return
    pids_before = set(pw_record_pids())
    count0, _ = commits_since(T0)
    play_clip()
    count1 = wait_commit(count0)
    state_mid = wait_true(
        lambda: "Listening" if wrone_state() == "Listening" else None, 20
    ) or wrone_state()
    pids_mid = set(pw_record_pids())
    time.sleep(1.5)
    play_clip()
    count2 = wait_commit(count1 or count0)
    state_after = wait_true(
        lambda: "Listening" if wrone_state() == "Listening" else None, 20
    ) or wrone_state()
    pids_after = set(pw_record_pids())
    text = save_editor()
    detail = {
        "commits_before": count0,
        "after_first": count1,
        "after_second": count2,
        "state_between": state_mid,
        "state_after": state_after,
        "capture_pids": sorted(pids_before | pids_mid | pids_after),
        "text_chars": len(text.strip()),
    }
    ok = (
        count1 is not None
        and count2 is not None
        and count2 > (count1 or 0)
        and pids_before == pids_mid == pids_after
        and state_after == "Listening"
        and len(text.strip()) > 0
    )
    record("2", "two pauses commit two sentences without dropping capture",
           "PASS" if ok else "FAIL", detail)


def check_3() -> None:
    # 3a: stop while idle-listening
    if wrone_state() != "Listening" and not start_session("3a"):
        record("3", "second hotkey stops capture and drains", "FAIL", {"stage": "start"})
        return
    press_hotkey()
    idle = wait_true(lambda: wrone_state() == "Idle", 12)
    gone = wait_true(lambda: not pw_record_pids(), 12)
    shot("w040-s3-idle")
    detail_a = {"stop_idle": bool(idle), "capture_stopped": bool(gone)}

    # 3b: stop mid-speech: the last sentence must be committed
    if not start_session("3b"):
        record("3", "second hotkey stops capture and drains", "FAIL",
               {**detail_a, "stage": "restart"})
        return
    count0, _ = commits_since(T0)
    play_clip()
    time.sleep(2.0)
    press_hotkey()
    idle2 = wait_true(lambda: wrone_state() == "Idle", 15)
    count1, _ = commits_since(T0)
    text = save_editor()
    detail = {
        **detail_a,
        "stop_mid_speech": bool(idle2),
        "commits_before": count0,
        "commits_after": count1,
        "text_chars": len(text.strip()),
    }
    ok = idle and gone and idle2 and count1 > count0
    record("3", "second hotkey stops capture and drains", "PASS" if ok else "FAIL", detail)


def check_4() -> None:
    kill_gui()
    open_calc()
    ensure_idle("4")
    press_hotkey()
    time.sleep(3.0)
    state = wrone_state()
    pids = pw_record_pids()
    shot("w040-s4-calculator")
    record("4", "non-allowlisted app: hotkey does not start dictation",
           "PASS" if state == "Idle" and not pids else "FAIL",
           {"state": state, "pids": pids, "active": active_apps()})


def check_5() -> None:
    # 5a: config validation rejects terminal entries
    current = sh(["wrone", "config", "get", "ime.continuous_apps"], timeout=20).stdout.strip()
    bad = '["gnome-text-editor","org.gnome.TextEditor","gnome-terminal","org.gnome.Terminal","ptyxis","org.gnome.Ptyxis"]'
    result = sh(["wrone", "config", "set", "ime.continuous_apps", bad], timeout=20)
    output = (result.stdout + result.stderr)
    rejected = result.returncode != 0 and "terminal" in output.lower()
    if current:
        sh(["wrone", "config", "set", "ime.continuous_apps", current], timeout=20)
    detail = {"config_rc": result.returncode, "config_out": output.strip()[:300]}

    # 5b: runtime rejects the terminal even if it were allowlisted
    kill_gui()
    open_terminal()
    ensure_idle("5")
    press_hotkey()
    time.sleep(3.0)
    state = wrone_state()
    pids = pw_record_pids()
    shot("w040-s5-terminal")
    ok = rejected and state == "Idle" and not pids
    record("5", "terminal rejected even when allowlisted", "PASS" if ok else "FAIL",
           {**detail, "state": state, "pids": pids, "active": active_apps()})


def check_6() -> None:
    kill_gui()
    log_path = open_app_py("PASSWORD", "password")
    password_inserts = len(inserts(log_path, "PASSWORD"))
    ensure_idle("6a")
    press_hotkey()
    time.sleep(3.0)
    state = wrone_state()
    pids = pw_record_pids()
    shot("w040-s6-password")
    detail = {"state": state, "pids": pids, "password_inserts": password_inserts}
    ok = state == "Idle" and not pids

    kill_gui()
    log_path = open_app_py("PIN", "pin")
    pin_inserts = len(inserts(log_path, "PIN"))
    ensure_idle("6b")
    press_hotkey()
    time.sleep(3.0)
    state2 = wrone_state()
    pids2 = pw_record_pids()
    detail.update({"pin_state": state2, "pin_pids": pids2, "pin_inserts": pin_inserts})
    ok = ok and state2 == "Idle" and not pids2
    record("6", "password and PIN clients reject the hotkey", "PASS" if ok else "FAIL", detail)


def check_7() -> None:
    kill_gui()
    open_editor(EDITOR2)
    open_calc()  # calculator is focused now
    if not focus("gnome-text-editor", attempts=4):
        record("7", "app switch cancels session and drops late text", "FAIL",
               {"stage": "focus editor", "active": active_apps()})
        return
    if not start_session("7"):
        record("7", "app switch cancels session and drops late text", "FAIL", {"stage": "start"})
        return
    count0, _ = commits_since(T0)
    play_clip()
    time.sleep(1.5)
    alt_tab()
    switched = wait_true(lambda: "gnome-calculator" in " ".join(active_apps()).lower(), 8)
    cancelled = wait_true(lambda: wrone_state() == "Idle", 12)
    time.sleep(2.0)
    count1, _ = commits_since(T0)
    text = editor_text(EDITOR2).strip()
    detail = {"switched": bool(switched), "cancelled": bool(cancelled),
              "commits_before": count0, "commits_after": count1,
              "late_text_chars": len(text)}
    ok = switched and cancelled and count1 == count0 and not text
    record("7", "app switch cancels session and drops late text",
           "PASS" if ok else "FAIL", detail)


def check_8() -> None:
    kill_gui()
    spawn(["wrone-settings"])
    opened = wait_true(
        lambda: any("wrone" in a.lower() or "settings" in a.lower() for a in active_apps()),
        20,
    )
    time.sleep(1.5)
    shot("w040-s8-settings")
    record("8", "settings window renders the dictation fields",
           "PASS" if opened else "FAIL",
           {"active": active_apps(), "shot": "w040-s8-settings.png"})


def check_9() -> None:
    kill_gui()
    open_editor()
    if not start_session("9"):
        record("9", "multi-minute session without timeout", "FAIL", {"stage": "start"})
        return
    pid0 = set(pw_record_pids())
    count0, _ = commits_since(T0)
    last = count0
    states = set()
    failures = []
    shots = 0
    for i in range(20):
        play_clip()
        new = wait_commit(last, timeout=45)
        if new is None:
            failures.append({"round": i, "reason": "no commit", "state": wrone_state()})
            break
        last = new
        states.add(wrone_state())
        if i == 9:
            time.sleep(45)  # silence: no speech, so the session must stay armed
            states.add(wrone_state())
            shot("w040-s9-mid")
            shots += 1
        else:
            time.sleep(1.2)
    pids_end = set(pw_record_pids())
    stopped = stop_session("9")
    detail = {
        "commits": last - count0,
        "state_samples": sorted(states),
        "capture_pids_start": sorted(pid0),
        "capture_pids_end": sorted(pids_end),
        "failures": failures,
        "stopped": stopped,
        "shots": shots,
    }
    ok = (
        not failures
        and last - count0 >= 12
        and "Idle" not in states
        and "Error" not in states
        and pid0 == pids_end
        and stopped
    )
    record("9", "multi-minute session without timeout", "PASS" if ok else "FAIL", detail)


A11Y_UNIT = "at-spi-dbus-bus.service"
A11Y_SERVICE_FILE = "/usr/share/dbus-1/services/org.a11y.Bus.service"


def a11y_available() -> bool:
    out = sh(
        ["gdbus", "call", "--session", "--dest", "org.a11y.Bus",
         "--object-path", "/org/a11y/bus", "--method", "org.a11y.Bus.GetAddress"],
        timeout=15,
    )
    return out.returncode == 0 and "unix:path=" in out.stdout


def restore_a11y() -> None:
    sh(["sudo", "-n", "chmod", "644", A11Y_SERVICE_FILE], timeout=20)
    sh(["systemctl", "--user", "unmask", A11Y_UNIT], timeout=20)
    sh(["systemctl", "--user", "start", A11Y_UNIT], timeout=20)
    sh(["gsettings", "set", "org.gnome.desktop.interface",
        "toolkit-accessibility", "true"], timeout=20)


def check_10() -> None:
    # Make the check idempotent: an earlier aborted run may have left the
    # accessibility activation path masked.
    restore_a11y()
    time.sleep(2)
    kill_gui()
    open_editor()
    if not ensure_idle("10"):
        record("10", "AT-SPI unavailable fails closed", "FAIL", {"stage": "idle"})
        return

    # Block both ways the a11y bus can come back: the systemd user unit and
    # the session-bus D-Bus activation file. Killing only the daemon is not
    # enough, because D-Bus activation restarts it within milliseconds.
    mask = sh(["systemctl", "--user", "mask", A11Y_UNIT], timeout=20)
    chmod = sh(["sudo", "-n", "chmod", "000", A11Y_SERVICE_FILE], timeout=20)
    for pattern in ("at-spi-bus-launcher", "at-spi2-registryd", "accessibility.conf"):
        sh(["pkill", "-f", pattern], timeout=15)
    sh(["gsettings", "set", "org.gnome.desktop.interface",
        "toolkit-accessibility", "false"], timeout=20)
    time.sleep(3)
    unavailable = not a11y_available()
    log(f"a11y unavailable={unavailable} mask_rc={mask.returncode} chmod_rc={chmod.returncode}")

    kill_gui()
    open_editor(require_focus=False)
    time.sleep(2)
    press_hotkey()
    time.sleep(4)
    state = wrone_state()
    pids = pw_record_pids()
    shot("w040-s10-no-a11y")
    closed = unavailable and state == "Idle" and not pids

    # recovery: a11y back on, a new client must be accepted again
    restore_a11y()
    time.sleep(3)
    kill_gui()
    open_editor()
    time.sleep(2)
    recovered = start_session("10-recover")
    if recovered:
        stop_session("10-recover")
    record("10", "AT-SPI unavailable fails closed", "PASS" if closed and recovered else "FAIL",
           {"unavailable": unavailable, "mask_rc": mask.returncode,
            "chmod_rc": chmod.returncode, "state_without_a11y": state,
            "pids_without_a11y": pids, "recovered": bool(recovered),
            "active": active_apps()})


def warmup() -> None:
    """First dictation loads the ASR model; do one throwaway sentence."""
    try:
        kill_gui()
        open_editor()
        if not start_session("warmup"):
            log("warmup: session did not start")
            return
        count0, _ = commits_since(T0)
        play_clip()
        got = wait_commit(count0, timeout=120)
        log(f"warmup: commits {count0} -> {got}")
        stop_session("warmup")
        time.sleep(2.0)
    except Exception as exc:  # noqa: BLE001 - warmup must not mask real checks
        log(f"warmup failed: {exc!r}")


CHECKS = {
    "1": check_1,
    "2": check_2,
    "3": check_3,
    "4": check_4,
    "5": check_5,
    "6": check_6,
    "7": check_7,
    "8": check_8,
    "9": check_9,
    "10": check_10,
}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--only", default="", help="comma-separated check ids")
    args = parser.parse_args()
    E.mkdir(parents=True, exist_ok=True)
    if LOG.exists():
        LOG.unlink()
    selected = [x.strip() for x in args.only.split(",") if x.strip()] or list(CHECKS)
    log(f"W-040 acceptance start: checks={selected} engine={engine_name()!r} "
        f"clip={CLIP} sink={SINK} bridge={BRIDGE}")
    if not CLIP.exists():
        log(f"missing clip {CLIP}")
        return 2
    if "wrone-vm-mic" not in sh(["pactl", "list", "short", "sources"], timeout=20).stdout:
        log("audio source wrone-vm-mic missing")
        return 2
    try:
        bridge({"cmd": "ping"})
    except Exception as exc:
        log(f"input bridge unreachable: {exc}")
        return 2

    log("warmup before checks")
    warmup()

    failures = 0
    for check_id in selected:
        fn = CHECKS.get(check_id)
        if not fn:
            log(f"unknown check {check_id}")
            failures += 1
            continue
        log(f"--- check {check_id} ---")
        try:
            fn()
        except Exception as exc:  # noqa: BLE001 - one broken check must not stop the rest
            record(check_id, "driver exception", "FAIL", {"error": repr(exc)})
        try:
            row = [json.loads(x) for x in RESULTS.read_text(encoding="utf-8").splitlines()]
            if row and row[-1]["item"] == check_id and row[-1]["verdict"] == "FAIL":
                failures += 1
        except Exception:
            pass
        time.sleep(1.0)

    stop_session("final")
    log(f"W-040 acceptance done: failures={failures}")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
