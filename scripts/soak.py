#!/usr/bin/env python3
"""Drive repeated dictation/speech cycles and sample daemon resources.

Used by `scripts/soak.sh`. The default target is the deterministic mock daemon
so the soak runs headlessly; `--mode real` only changes the reported metadata
because the daemon itself is started by the shell wrapper.

The JSON time series and Markdown summary contain no transcript text: only
event counts, lengths are never recorded (F-03).
"""

from __future__ import annotations

import argparse
import json
import os
import statistics
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

from wrone_ipc import IpcClient, IpcError

SOAK_SCHEMA = "wrone.soak.v1"
RSS_GROWTH_PCT = 10.0
VRAM_GROWTH_PCT = 5.0
FD_DELTA_MAX = 8
THREAD_DELTA_MAX = 8


def parse_duration(text: str) -> float:
    """Parse `30`, `30s`, `2m` or `2h` into seconds."""
    value = text.strip().lower()
    if not value:
        raise argparse.ArgumentTypeError("empty duration")
    factor = 1.0
    if value.endswith("ms"):
        factor = 0.001
        value = value[:-2]
    elif value.endswith("s"):
        value = value[:-1]
    elif value.endswith("m"):
        factor = 60.0
        value = value[:-1]
    elif value.endswith("h"):
        factor = 3600.0
        value = value[:-1]
    try:
        seconds = float(value) * factor
    except ValueError as err:
        raise argparse.ArgumentTypeError(f"invalid duration {text!r}") from err
    if seconds < 0:
        raise argparse.ArgumentTypeError("duration must not be negative")
    return seconds


def read_proc_status(pid: int) -> tuple[int | None, int | None]:
    """Return `(VmRSS kB, Threads)` for a live process."""
    try:
        text = Path(f"/proc/{pid}/status").read_text(encoding="utf-8")
    except OSError:
        return None, None
    rss = None
    threads = None
    for line in text.splitlines():
        if line.startswith("VmRSS:"):
            rss = int(line.split()[1])
        elif line.startswith("Threads:"):
            threads = int(line.split()[1])
    return rss, threads


def count_fds(pid: int) -> int | None:
    try:
        return len(os.listdir(f"/proc/{pid}/fd"))
    except OSError:
        return None


def direct_children(pid: int) -> set[int]:
    """All children of every thread of `pid` (Linux /proc children)."""
    children: set[int] = set()
    try:
        tasks = os.listdir(f"/proc/{pid}/task")
    except OSError:
        return children
    for task in tasks:
        try:
            text = Path(f"/proc/{pid}/task/{task}/children").read_text(encoding="ascii")
        except OSError:
            continue
        for field in text.split():
            try:
                children.add(int(field))
            except ValueError:
                pass
    return children


def process_tree(pid: int) -> set[int]:
    seen: set[int] = set()
    pending = [pid]
    while pending:
        current = pending.pop()
        if current in seen:
            continue
        seen.add(current)
        pending.extend(direct_children(current) - seen)
    return seen


def process_name(pid: int) -> str:
    try:
        return Path(f"/proc/{pid}/comm").read_text(encoding="utf-8").strip()
    except OSError:
        return "<exited>"


def gpu_memory_mb(pids: set[int]) -> int | None:
    """Sum compute-app memory for the daemon tree, if nvidia-smi works."""
    try:
        result = subprocess.run(
            [
                "nvidia-smi",
                "--query-compute-apps=pid,used_memory",
                "--format=csv,noheader,nounits",
            ],
            check=False,
            capture_output=True,
            text=True,
            timeout=3,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    if result.returncode != 0:
        return None
    total = 0
    measured = False
    for line in result.stdout.splitlines():
        fields = [field.strip() for field in line.split(",")]
        if len(fields) != 2:
            continue
        try:
            pid = int(fields[0])
            memory = int(fields[1])
        except ValueError:
            continue
        if pid in pids:
            total += memory
            measured = True
    return total if measured else 0


def snapshot(pid: int, elapsed: float, state: dict | None = None) -> dict:
    rss, threads = read_proc_status(pid)
    tree = process_tree(pid)
    others = sorted(tree - {pid})
    return {
        "t": round(elapsed, 3),
        "rss_kb": rss,
        "threads": threads,
        "fds": count_fds(pid),
        "vram_mb": gpu_memory_mb(tree),
        "children": [
            {"pid": child, "name": process_name(child)} for child in others
        ],
        "state": state,
    }


def _median(values: list[int]) -> float | None:
    return float(statistics.median(values)) if values else None


def _pct_growth(baseline: float | None, peak: float | None) -> float | None:
    if baseline is None or peak is None or baseline <= 0:
        return None
    return (peak - baseline) / baseline * 100.0


def summarize(
    samples: list[dict],
    *,
    warmup_s: float,
    errors: list[dict],
    cycles: int,
    events: dict[str, int],
    daemon_alive: bool,
    require_vram: bool = False,
) -> dict:
    """Compute thresholds from the sampled series.

    Baseline metrics come from samples before `warmup_s` (median). Peak values
    come from samples at/after warmup. When a run is shorter than the warmup
    window, the first sample is the baseline and `warmup_complete` is false.
    """
    warmup = [s for s in samples if s["t"] < warmup_s]
    post = [s for s in samples if s["t"] >= warmup_s] or samples
    baseline_samples = warmup or samples[:1]
    warmup_complete = warmup_s <= 0 or (
        bool(warmup) and bool(samples) and samples[-1]["t"] >= warmup_s
    )

    rss_values = [s["rss_kb"] for s in baseline_samples if s["rss_kb"] is not None]
    base_rss = _median(rss_values)
    peak_rss = max((s["rss_kb"] for s in post if s["rss_kb"] is not None), default=None)
    rss_growth = _pct_growth(base_rss, peak_rss)

    vram_values = [s["vram_mb"] for s in baseline_samples if s["vram_mb"] is not None]
    base_vram = _median(vram_values)
    vram_measured = bool(vram_values) and any(s["vram_mb"] for s in samples)
    peak_vram = max((s["vram_mb"] for s in post if s["vram_mb"] is not None), default=None)
    vram_growth = _pct_growth(base_vram, peak_vram) if vram_measured else None
    if require_vram and not vram_measured:
        vram_required_failure = "VRAM was not measurable"
    else:
        vram_required_failure = None

    fd_values = [s["fds"] for s in baseline_samples if s["fds"] is not None]
    thread_values = [s["threads"] for s in baseline_samples if s["threads"] is not None]
    base_fds = _median(fd_values)
    base_threads = _median(thread_values)
    last = post[-1] if post else {}
    fd_delta = (
        last["fds"] - base_fds
        if base_fds is not None and last.get("fds") is not None
        else None
    )
    thread_delta = (
        last["threads"] - base_threads
        if base_threads is not None and last.get("threads") is not None
        else None
    )

    failures: list[str] = []
    if rss_growth is None:
        failures.append("RSS was not measurable")
    elif rss_growth > RSS_GROWTH_PCT:
        failures.append(
            f"RSS growth {rss_growth:.2f}% exceeds {RSS_GROWTH_PCT:.0f}%"
        )
    if vram_required_failure is not None:
        failures.append(vram_required_failure)
    elif vram_measured:
        if vram_growth is None:
            failures.append("VRAM growth was not measurable")
        elif vram_growth > VRAM_GROWTH_PCT:
            failures.append(
                f"VRAM growth {vram_growth:.2f}% exceeds {VRAM_GROWTH_PCT:.0f}%"
            )
    if fd_delta is None:
        failures.append("fd count was not measurable")
    elif fd_delta > FD_DELTA_MAX:
        failures.append(f"fd count grew by {fd_delta:.0f} (limit {FD_DELTA_MAX})")
    if thread_delta is None:
        failures.append("thread count was not measurable")
    elif thread_delta > THREAD_DELTA_MAX:
        failures.append(
            f"thread count grew by {thread_delta:.0f} (limit {THREAD_DELTA_MAX})"
        )
    if errors:
        failures.append(f"{len(errors)} cycle error(s)")
    if not daemon_alive:
        failures.append("daemon was not alive at the final sample")
    if not warmup_complete:
        failures.append("run ended before the warmup window")

    return {
        "status": "pass" if not failures else "fail",
        "warmup_complete": warmup_complete,
        "cycles": cycles,
        "events": events,
        "baseline": {
            "rss_kb": base_rss,
            "vram_mb": base_vram,
            "fds": base_fds,
            "threads": base_threads,
        },
        "peak": {
            "rss_kb": peak_rss,
            "vram_mb": peak_vram,
            "fds": max((s["fds"] for s in post if s["fds"] is not None), default=None),
            "threads": max(
                (s["threads"] for s in post if s["threads"] is not None),
                default=None,
            ),
        },
        "growth": {
            "rss_pct": rss_growth,
            "vram_pct": vram_growth,
            "fd_delta": fd_delta,
            "thread_delta": thread_delta,
        },
        "vram_measured": vram_measured,
        "vram_required": require_vram,
        "thresholds": {
            "rss_growth_pct": RSS_GROWTH_PCT,
            "vram_growth_pct": VRAM_GROWTH_PCT,
            "fd_delta": FD_DELTA_MAX,
            "thread_delta": THREAD_DELTA_MAX,
        },
        "failures": failures,
    }


def write_json_atomic(path: Path, document: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + ".tmp")
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            json.dump(document, handle, ensure_ascii=False, indent=2)
            handle.write("\n")
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(tmp, path)
    finally:
        try:
            tmp.unlink()
        except FileNotFoundError:
            pass


def write_summary(path: Path, document: dict) -> None:
    summary = document["summary"]
    growth = summary["growth"]
    lines = [
        "# Wrone soak summary",
        "",
        f"- label: `{document['label']}`",
        f"- mode: `{document['mode']}`",
        f"- started: {document['started_at']}",
        f"- requested duration: {document['requested_duration_s']:.0f} s",
        f"- actual duration: {document['duration_s']:.1f} s",
        f"- cycles: {document['cycles']}",
        f"- samples: {len(document['samples'])}",
        f"- VRAM measured: {summary['vram_measured']}"
        f" (required: {summary['vram_required']})",
        f"- result: **{summary['status'].upper()}**",
        "",
        "## Thresholds",
        "",
        "| metric | baseline | peak | growth | limit |",
        "|---|---|---|---|---|",
    ]

    def fmt(value: object) -> str:
        return "n/a" if value is None else str(value)

    rss_limit = f"<{summary['thresholds']['rss_growth_pct']:.0f}%"
    vram_limit = f"<{summary['thresholds']['vram_growth_pct']:.0f}%"
    lines.append(
        f"| RSS kB | {fmt(summary['baseline']['rss_kb'])} | "
        f"{fmt(summary['peak']['rss_kb'])} | "
        f"{fmt(None if growth['rss_pct'] is None else round(growth['rss_pct'], 2))}% | "
        f"{rss_limit} |"
    )
    vram_growth = None if growth["vram_pct"] is None else round(growth["vram_pct"], 2)
    lines.append(
        f"| VRAM MB | {fmt(summary['baseline']['vram_mb'])} | "
        f"{fmt(summary['peak']['vram_mb'])} | {fmt(vram_growth)}% | {vram_limit} |"
    )
    lines.append(
        f"| fds | {fmt(summary['baseline']['fds'])} | "
        f"{fmt(summary['peak']['fds'])} | "
        f"{fmt(growth['fd_delta'])} | "
        f"+{summary['thresholds']['fd_delta']} |"
    )
    lines.append(
        f"| threads | {fmt(summary['baseline']['threads'])} | "
        f"{fmt(summary['peak']['threads'])} | "
        f"{fmt(growth['thread_delta'])} | "
        f"+{summary['thresholds']['thread_delta']} |"
    )
    lines += ["", "## Events", ""]
    if summary["events"]:
        for name in sorted(summary["events"]):
            lines.append(f"- `{name}`: {summary['events'][name]}")
    else:
        lines.append("- none recorded")
    lines += ["", "## Failures", ""]
    if summary["failures"]:
        lines.extend(f"- {failure}" for failure in summary["failures"])
    else:
        lines.append("- none")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def wait_idle(client: IpcClient, timeout: float = 5.0) -> None:
    """Wait until the pipeline and playback report idle.

    `final_text`/`cancel` can be emitted before the audio worker has released
    its session slot, so the next `start_dictation` may still see `busy`.
    Polling the state keeps the cycle deterministic without masking a stuck
    state machine.
    """
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        response, _ = client.request_ok({"type": "get_state"}, timeout=5)
        if response.get("state") == "idle" and response.get("playback") == "idle":
            return
        time.sleep(0.02)
    raise IpcError(f"daemon did not return to idle within {timeout:.0f}s")


def start_dictation(
    client: IpcClient, mode: str, timeout: float = 5.0
) -> None:
    """Start a dictation, retrying while the previous worker releases its slot.

    `cancel`/`final_text` return before the audio worker clears the session
    slot, so an immediate restart can see `busy` for a few milliseconds. The
    retry is bounded; a genuinely stuck session still fails the cycle.
    """
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        response, _ = client.request(
            {"type": "start_dictation", "mode": mode}, timeout=5
        )
        if response.get("type") != "error":
            return
        if response.get("code") != "busy":
            raise IpcError(
                f"request rejected: {response.get('code', '?')}: "
                f"{response.get('message', '')}"
            )
        time.sleep(0.02)
    raise IpcError(f"dictation did not start within {timeout:.0f}s (busy)")


def run_cycle(client: IpcClient, cycle: int, counters: dict[str, int]) -> None:
    """One dictation + speech cycle; every N cycles add cancel/config paths."""
    mode = "toggle" if cycle % 5 == 0 else "focus"
    start_dictation(client, mode)
    time.sleep(0.15)

    if cycle % 11 == 10:
        client.request_ok({"type": "cancel"}, timeout=10)
        counters["cancels"] = counters.get("cancels", 0) + 1
    else:
        _, events = client.request_ok(
            {"type": "stop_dictation"}, timeout=20, wait_final=True
        )
        for event in events:
            name = event.get("type", "unknown")
            counters[name] = counters.get(name, 0) + 1
    wait_idle(client)

    client.request_ok(
        {"type": "speak", "text": "soak cycle", "source": "explicit"}, timeout=10
    )
    client.request_ok({"type": "stop_speaking"}, timeout=10)
    counters["speaks"] = counters.get("speaks", 0) + 1

    if cycle % 7 == 0:
        start_dictation(client, "focus")
        client.request_ok({"type": "cancel"}, timeout=10)
        wait_idle(client)
        counters["cancel_races"] = counters.get("cancel_races", 0) + 1

    if cycle % 10 == 0:
        response, _ = client.request_ok({"type": "get_config"}, timeout=10)
        config = response.get("config")
        if not isinstance(config, dict):
            raise IpcError("get_config returned no config object")
        tts = config.setdefault("tts", {})
        tts["speed"] = 0.9 if (cycle // 10) % 2 == 0 else 1.1
        response, _ = client.request_ok(
            {"type": "set_config", "config": config}, timeout=30
        )
        if response.get("type") != "config_applied":
            raise IpcError(f"unexpected set_config response: {response.get('type')}")
        counters["config_updates"] = counters.get("config_updates", 0) + 1


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Wrone soak driver")
    parser.add_argument("--socket", required=True)
    parser.add_argument("--pid", type=int, required=True)
    parser.add_argument("--duration", type=parse_duration, default=None)
    parser.add_argument("--cycles", type=int, default=0)
    parser.add_argument("--interval", type=parse_duration, default=30.0)
    parser.add_argument("--cycle-gap", type=parse_duration, default=1.0)
    parser.add_argument("--warmup", type=parse_duration, default=30.0)
    parser.add_argument("--mode", default="mock", choices=["mock", "real"])
    parser.add_argument("--require-vram", action="store_true")
    parser.add_argument("--label", default="soak")
    parser.add_argument("--json-out", required=True)
    parser.add_argument("--summary-out", required=True)
    args = parser.parse_args(argv)

    if args.duration is None and args.cycles <= 0:
        parser.error("pass --duration or --cycles")
    if args.duration is not None and args.duration <= 0:
        parser.error("--duration must be positive")
    if args.interval <= 0:
        parser.error("--interval must be positive")
    if args.pid <= 0:
        parser.error("--pid must be positive")

    started_at = datetime.now(timezone.utc).isoformat(timespec="seconds")
    start = time.monotonic()
    samples: list[dict] = []
    errors: list[dict] = []
    counters: dict[str, int] = {}
    cycles = 0
    requested_duration = float(args.duration or 0.0)

    client = IpcClient(args.socket)
    try:
        client.connect()
    except IpcError as err:
        print(f"soak: {err}", file=sys.stderr)
        return 2

    try:
        # Baseline before the first cycle.
        samples.append(snapshot(args.pid, 0.0, _state(client)))
        next_sample = args.interval
        while True:
            elapsed = time.monotonic() - start
            if args.duration is not None and elapsed >= args.duration:
                break
            if args.cycles > 0 and cycles >= args.cycles:
                break
            try:
                run_cycle(client, cycles, counters)
                cycles += 1
            except Exception as err:  # noqa: BLE001 - every failure is evidence
                errors.append(
                    {
                        "cycle": cycles,
                        "error": f"{type(err).__name__}: {err}",
                    }
                )
                if len(errors) >= 3:
                    break
                # Leave no half-started session behind before retrying.
                try:
                    client.request_ok({"type": "cancel"}, timeout=5)
                except Exception:  # noqa: BLE001 - best effort
                    pass
                try:
                    client.close()
                    client = IpcClient(args.socket).connect()
                except IpcError as reconnect_err:
                    errors.append(
                        {
                            "cycle": cycles,
                            "error": f"{type(reconnect_err).__name__}: {reconnect_err}",
                        }
                    )
                    break
                time.sleep(0.25)
                continue

            elapsed = time.monotonic() - start
            if elapsed >= next_sample:
                samples.append(snapshot(args.pid, elapsed, _state(client)))
                next_sample = elapsed + args.interval
            if args.cycle_gap > 0:
                time.sleep(args.cycle_gap)
    finally:
        elapsed = time.monotonic() - start
        samples.append(snapshot(args.pid, elapsed, _state(client)))
        client.close()

    _, threads = read_proc_status(args.pid)
    daemon_alive = threads is not None
    summary = summarize(
        samples,
        warmup_s=args.warmup,
        errors=errors,
        cycles=cycles,
        events=counters,
        daemon_alive=daemon_alive,
        require_vram=args.require_vram,
    )
    document = {
        "schema": SOAK_SCHEMA,
        "label": args.label,
        "mode": args.mode,
        "started_at": started_at,
        "requested_duration_s": requested_duration,
        "duration_s": round(elapsed, 3),
        "interval_s": args.interval,
        "warmup_s": args.warmup,
        "cycles": cycles,
        "samples": samples,
        "errors": errors,
        "summary": summary,
    }
    write_json_atomic(Path(args.json_out), document)
    write_summary(Path(args.summary_out), document)

    print(
        f"soak {summary['status']}: {cycles} cycles, "
        f"{len(samples)} samples, {elapsed:.1f}s"
    )
    for failure in summary["failures"]:
        print(f"soak failure: {failure}")
    return 0 if summary["status"] == "pass" else 1


def _state(client: IpcClient) -> dict | None:
    try:
        response, _ = client.request_ok({"type": "get_state"}, timeout=5)
    except IpcError:
        return None
    return {
        "pipeline": response.get("state"),
        "playback": response.get("playback"),
    }


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
