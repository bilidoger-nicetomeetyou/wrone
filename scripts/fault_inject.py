#!/usr/bin/env python3
"""W-028 fault injection driver.

Every case starts from a private sandbox; nothing touches the real user
configuration. Cases assert that failures are explicit (error code/message,
non-zero exit) and never fall back to mock/cloud behaviour.

Output is a JSON document plus a Markdown table. Per-case logs (including
daemon stderr) are copied next to the report for failed-sample review. The
driver never prints transcripts and never substitutes a short smoke for the
8 h soak gate.

Usage:
    python3 scripts/fault_inject.py
    python3 scripts/fault_inject.py --skip-build --out-dir /tmp/opencode/faults
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import traceback
import uuid
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = Path(__file__).resolve().parent
IPC_SCRIPT = SCRIPTS / "wrone_ipc.py"
sys.path.insert(0, str(SCRIPTS))
from wrone_ipc import IpcClient, IpcError  # noqa: E402

SCHEMA = "wrone.faults.v1"
DEFAULT_MODELS = Path(
    os.environ.get(
        "WRONE_MODELS_DIR",
        Path.home() / "AndroidStudioProjects" / "naoacrtoc" / "models",
    )
)


class CaseFailure(AssertionError):
    """An assertion in a fault case failed."""


class NotRun(Exception):
    """The environment cannot exercise this case; never reported as PASS."""


#: Cases that only a real graphical Wayland VM can exercise.
GRAPHICAL_CASES = (
    "suspend_resume",
    "audio_hotplug",
    "live_ibus_focus",
    "daemon_kill_live_dictation",
)


def load_graphical_evidence(path_str: str) -> dict:
    """Validate a W-028 graphical run before it can satisfy a case.

    A JSON file on disk is not evidence by itself: every required scenario
    must be present, marked pass, and have at least one passing check. Any
    deviation is fatal, so a stale or partial artifact can never turn a
    NOT_RUN case into PASS.
    """
    path = Path(path_str)
    try:
        document = json.loads(path.read_text())
    except (OSError, json.JSONDecodeError) as err:
        raise SystemExit(f"cannot read --graphical-evidence {path}: {err}")
    summary = document.get("summary") or {}
    problems = []
    if summary.get("status") != "pass":
        problems.append(f"summary.status={summary.get('status')!r}")
    if summary.get("fail") != 0:
        problems.append(f"summary.fail={summary.get('fail')!r}")
    scenarios = document.get("scenarios") or {}
    for name in GRAPHICAL_CASES:
        scenario = scenarios.get(name) or {}
        if scenario.get("status") != "pass":
            problems.append(f"{name}.status={scenario.get('status')!r}")
        checks = scenario.get("checks") or []
        if not checks:
            problems.append(f"{name}.checks=empty")
        elif not all(item.get("ok") is True for item in checks):
            problems.append(f"{name}: failed check")
    if problems:
        raise SystemExit(
            "graphical evidence is not a full pass (" + "; ".join(problems) + ")"
        )
    return {
        "path": str(path),
        "run_id": document.get("run_id") or path.stem,
        "scenarios": scenarios,
    }


def utc_stamp() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def tail_text(text: str, limit: int = 12_000) -> str:
    if len(text) <= limit:
        return text
    return "...(truncated)...\n" + text[-limit:]


def require(condition: bool, message: str) -> None:
    if not condition:
        raise CaseFailure(message)


def require_contains(text: str, needle: str, context: str) -> None:
    require(needle in text, f"{context}: expected {needle!r} in output")


def file_mode(path: Path) -> int:
    return path.stat().st_mode & 0o777


def process_alive(pid: int) -> bool:
    try:
        stat = Path(f"/proc/{pid}/stat").read_text()
    except (FileNotFoundError, ProcessLookupError):
        return False
    state = stat.rsplit(")", 1)[-1].split()[0]
    return state != "Z"


def which(name: str) -> str | None:
    return shutil.which(name)


class Daemon:
    def __init__(self, case: "Case", proc: subprocess.Popen, socket: Path, log: Path):
        self.case = case
        self.proc = proc
        self.socket = socket
        self.log = log
        self._stopped = False

    def tail(self, lines: int = 30) -> str:
        try:
            data = self.log.read_text(errors="replace").splitlines()
        except FileNotFoundError:
            return ""
        return "\n".join(data[-lines:])

    def stop(self, timeout: float = 20.0) -> int:
        if self._stopped:
            return self.proc.returncode or 0
        self._stopped = True
        if self.proc.poll() is None and self.socket.exists():
            try:
                with IpcClient(str(self.socket), timeout=5) as client:
                    client.request({"type": "shutdown"}, timeout=5)
            except IpcError:
                pass
        try:
            self.proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(self.proc.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                self.proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                try:
                    os.killpg(self.proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                self.proc.wait(timeout=5)
        return self.proc.returncode or 0

    def kill9(self) -> int:
        self._stopped = True
        try:
            os.killpg(self.proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        self.proc.wait(timeout=10)
        return self.proc.returncode or 0


class Case:
    def __init__(self, runner: "Runner", name: str):
        self.runner = runner
        self.name = name
        self.root = runner.work_root / name
        self.root.mkdir(parents=True, exist_ok=True)
        os.chmod(self.root, 0o700)
        self.log_path = runner.log_root / f"{name}.log"
        self.log_path.write_text("")
        os.chmod(self.log_path, 0o600)
        self.daemons: list[Daemon] = []
        self._log_handle = self.log_path.open("a")

        self.config_home = self.root / "config"
        self.data_home = self.root / "data"
        self.cache_home = self.root / "cache"
        self.runtime = self.root / "run"
        self.home = self.root / "home"
        for directory in (
            self.config_home,
            self.data_home,
            self.cache_home,
            self.runtime,
            self.home,
        ):
            directory.mkdir(mode=0o700, exist_ok=True)
            os.chmod(directory, 0o700)
        (self.config_home / "wrone").mkdir(mode=0o700, exist_ok=True)
        self.socket = self.runtime / "wrone" / "daemon.sock"

    def env(self, **extra: str) -> dict[str, str]:
        env = dict(os.environ)
        env.update(
            {
                "XDG_CONFIG_HOME": str(self.config_home),
                "XDG_DATA_HOME": str(self.data_home),
                "XDG_CACHE_HOME": str(self.cache_home),
                "XDG_RUNTIME_DIR": str(self.runtime),
                "HOME": str(self.home),
                "WRONE_MODELS_DIR": str(self.runner.models_root),
            }
        )
        env.update(extra)
        return env

    def write(self, relative: str, content: str, mode: int = 0o600) -> Path:
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)
        os.chmod(path, mode)
        return path

    def write_script(self, relative: str, content: str) -> Path:
        return self.write(relative, content, mode=0o755)

    def log(self, message: str) -> None:
        self._log_handle.write(message + "\n")
        self._log_handle.flush()

    def run(
        self,
        argv: list[object],
        *,
        env: dict[str, str] | None = None,
        timeout: float = 120.0,
        cwd: Path | None = None,
    ) -> subprocess.CompletedProcess:
        argv = [str(item) for item in argv]
        self.log(f"\n$ {shlex.join(argv)}")
        try:
            proc = subprocess.run(
                argv,
                env=env or self.env(),
                cwd=str(cwd or self.root),
                capture_output=True,
                text=True,
                timeout=timeout,
            )
        except subprocess.TimeoutExpired as err:
            self.log(f"TIMEOUT after {timeout}s")
            for stream in (err.stdout, err.stderr):
                if isinstance(stream, str):
                    self.log(tail_text(stream))
            raise CaseFailure(f"command timed out after {timeout}s: {argv[0]}")
        self.log(f"exit={proc.returncode}")
        if proc.stdout:
            self.log(tail_text(proc.stdout))
        if proc.stderr:
            self.log(tail_text(proc.stderr))
        return proc

    def start_daemon(
        self,
        binary: Path,
        config: Path,
        *,
        args: list[str] | None = None,
        env: dict[str, str] | None = None,
        timeout: float = 60.0,
        argv_prefix: list[str] | None = None,
    ) -> Daemon:
        argv = list(argv_prefix or [])
        argv += [str(binary), "daemon", "--foreground", "--config", str(config)]
        argv += args or []
        return self.start_daemon_argv(argv, env=env, timeout=timeout)

    def start_daemon_argv(
        self,
        argv: list[str],
        *,
        env: dict[str, str] | None = None,
        timeout: float = 60.0,
    ) -> Daemon:
        index = len(self.daemons)
        log = self.root / f"daemon-{index}.log"
        self.log(f"\n$ {shlex.join(argv)}")
        with log.open("wb") as handle:
            proc = subprocess.Popen(
                argv,
                env=env or self.env(),
                cwd=str(self.root),
                stdin=subprocess.DEVNULL,
                stdout=handle,
                stderr=subprocess.STDOUT,
                start_new_session=True,
            )
        daemon = Daemon(self, proc, self.socket, log)
        self.daemons.append(daemon)

        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if self.socket.exists():
                # A stale socket from a killed daemon also exists; only a
                # successful request proves the new server is listening.
                try:
                    with IpcClient(str(self.socket), timeout=2) as client:
                        client.request({"type": "get_state"}, timeout=3)
                    return daemon
                except IpcError:
                    pass
            code = proc.poll()
            if code is not None:
                raise CaseFailure(
                    f"daemon exited with {code} before creating the socket:\n"
                    + daemon.tail()
                )
            time.sleep(0.05)
        raise CaseFailure(
            f"daemon did not create {self.socket} within {timeout}s:\n"
            + daemon.tail()
        )

    def ipc(self, daemon: Daemon, request: dict, *, timeout: float = 30.0):
        with IpcClient(str(daemon.socket), timeout=timeout) as client:
            return client.request(request, timeout=timeout)

    def ensure_real_models(self, *, tts: bool = False) -> None:
        self.runner.ensure_real_models(self, tts=tts)

    def sync_logs(self) -> None:
        self._log_handle.flush()
        for daemon in self.daemons:
            if daemon.proc.poll() is None:
                daemon.stop()
        for index, daemon in enumerate(self.daemons):
            try:
                shutil.copyfile(
                    daemon.log,
                    self.runner.log_root / f"{self.name}.daemon-{index}.log",
                )
            except FileNotFoundError:
                pass
            tail = daemon.tail()
            if tail:
                self.log(f"\n--- daemon {daemon.log.name} tail ---\n{tail}")

    def cleanup(self, keep: bool) -> None:
        try:
            self.sync_logs()
        finally:
            self._log_handle.close()
            if not keep:
                shutil.rmtree(self.root, ignore_errors=True)


class Runner:
    def __init__(self, args: argparse.Namespace):
        self.args = args
        stamp = datetime.now().strftime("%Y%m%d-%H%M%S")
        self.out_dir = Path(args.out_dir)
        self.out_dir.mkdir(parents=True, exist_ok=True)
        self.stamp = stamp
        self.log_root = self.out_dir / "logs" / f"faults-{stamp}"
        self.log_root.mkdir(parents=True, exist_ok=True)
        self.work_root = Path(args.work_dir) if args.work_dir else (
            Path(tempfile.gettempdir()) / f"wrone-faults-{stamp}-{uuid.uuid4().hex[:6]}"
        )
        self.work_root.mkdir(parents=True, mode=0o700)
        os.chmod(self.work_root, 0o700)
        self.models_root = Path(args.models_root)
        self.keep_work = args.keep_work
        self.bin_default = ROOT / "target" / "debug" / "wrone"
        self.bin_real = self.bin_default
        self.real_binary_ok = False
        self.bwrap = which("bwrap")
        self.ime_unit: subprocess.CompletedProcess | None = None
        self.ime_unit_log = self.log_root / "ime-unit.log"
        self.ime_dbus: subprocess.CompletedProcess | None = None
        self.ime_dbus_log = self.log_root / "ime-dbus.log"
        self.cases: list[dict] = []
        self.graphical = (
            load_graphical_evidence(args.graphical_evidence)
            if args.graphical_evidence
            else None
        )
        self.started_at = utc_stamp()
        self.started_monotonic = time.monotonic()
        self._real_build_error = ""

    # ------------------------------------------------------------------ setup
    def cargo(self, argv: list[str], log: Path, timeout: float) -> subprocess.CompletedProcess:
        env = dict(os.environ)
        env.setdefault("RUSTUP_TOOLCHAIN", "stable")
        env.setdefault("CARGO_NET_OFFLINE", "true")
        with log.open("a") as handle:
            handle.write(f"\n$ {shlex.join(['cargo', *argv])}\n")
            handle.flush()
            try:
                proc = subprocess.run(
                    ["cargo", *argv],
                    cwd=str(ROOT),
                    env=env,
                    stdout=handle,
                    stderr=subprocess.STDOUT,
                    timeout=timeout,
                )
            except subprocess.TimeoutExpired:
                raise CaseFailure(f"cargo {' '.join(argv)} timed out after {timeout}s")
            handle.write(f"exit={proc.returncode}\n")
        return proc

    def prepare(self) -> None:
        if not self.bin_default.exists():
            raise SystemExit(f"missing {self.bin_default}; build first")
        if self.args.skip_build:
            self.bin_real = self.bin_default
            self.real_binary_ok = True
            return

        build_log = self.log_root / "build.log"
        default = self.cargo(["build", "-p", "wrone-cli"], build_log, 1800)
        if default.returncode != 0:
            raise SystemExit(f"default build failed; see {build_log}")
        self.bin_default = self.work_root / "bin" / "wrone-default"
        self.bin_default.parent.mkdir(mode=0o700, exist_ok=True)
        shutil.copy2(ROOT / "target" / "debug" / "wrone", self.bin_default)
        os.chmod(self.bin_default, 0o755)

        real = self.cargo(
            ["build", "-p", "wrone-cli", "--features", "sherpa,llama"],
            build_log,
            3600,
        )
        if real.returncode == 0:
            self.bin_real = self.work_root / "bin" / "wrone-real"
            shutil.copy2(ROOT / "target" / "debug" / "wrone", self.bin_real)
            os.chmod(self.bin_real, 0o755)
            self.real_binary_ok = True
        else:
            self._real_build_error = f"real-feature build failed; see {build_log}"
            self.bin_real = self.bin_default

        # Leave target/debug/wrone as the default build for other gates.
        self.cargo(["build", "-p", "wrone-cli"], build_log, 1800)

    # ------------------------------------------------------------------ cases
    def graphical_case(self, name: str) -> str:
        if self.graphical is None:
            raise NotRun(
                "requires the graphical acceptance VM; "
                "pass --graphical-evidence <graphical-run.json> to count it"
            )
        checks = self.graphical["scenarios"][name]["checks"]
        return (
            f"graphical VM run {self.graphical['run_id']}: "
            f"{len(checks)}/{len(checks)} checks passed"
        )

    def run_case(self, name: str, fn) -> None:
        case = Case(self, name)
        started = time.monotonic()
        status = "pass"
        detail = ""
        try:
            detail = fn(case) or "ok"
        except NotRun as err:
            status = "not_run"
            detail = str(err)
        except CaseFailure as err:
            status = "fail"
            detail = str(err)
        except Exception as err:  # noqa: BLE001 - evidence must record the crash
            status = "fail"
            detail = f"unexpected {type(err).__name__}: {err}"
            case.log(traceback.format_exc())
        elapsed = time.monotonic() - started
        case.cleanup(self.keep_work)
        result = {
            "name": name,
            "status": status,
            "detail": detail,
            "duration_s": round(elapsed, 3),
            "log": str(case.log_path.relative_to(self.out_dir)),
        }
        self.cases.append(result)
        label = {"pass": "PASS", "fail": "FAIL", "not_run": "NOT_RUN"}[status]
        print(f"{label:8} {name}: {detail}")
        sys.stdout.flush()

    def ensure_real_models(self, case: Case, *, tts: bool = False) -> None:
        if not self.real_binary_ok:
            raise NotRun(self._real_build_error or "real-feature binary is unavailable")
        missing = []
        asr = self.models_root / "asr" / "streaming-zipformer-bilingual-zh-en-2023-02-20"
        final = self.models_root / "asr" / "sensevoice"
        if not asr.is_dir():
            missing.append(str(asr))
        if not final.is_dir():
            missing.append(str(final))
        if tts:
            kokoro = self.models_root / "tts" / "kokoro-multi-lang-v1_1"
            if not kokoro.is_dir():
                missing.append(str(kokoro))
        if missing:
            raise NotRun("local models are unavailable: " + ", ".join(missing))

    def feature_missing(self, text: str) -> bool:
        lowered = text.lower()
        return any(
            marker in lowered
            for marker in (
                "feature is not enabled",
                "compiled without",
                "sherpa feature",
                "llama feature",
                "unknown feature",
            )
        )

    def ime_unit_results(self) -> dict[str, str]:
        if self.ime_unit is None:
            self.ime_unit = self.cargo(
                ["test", "-p", "wrone-ime", "--lib", "--", "--test-threads=1"],
                self.ime_unit_log,
                900,
            )
        text = self.ime_unit_log.read_text(errors="replace")
        return {
            match.group(1): match.group(2)
            for match in re.finditer(r"^test (\S+) \.\.\. (ok|FAILED|ignored)", text, re.M)
        }

    def require_ime_tests(self, names: list[str]) -> str:
        results = self.ime_unit_results()
        missing = [name for name in names if name not in results]
        failed = [name for name in names if results.get(name) == "FAILED"]
        require(not missing, f"IME test(s) did not run: {', '.join(missing)}")
        require(not failed, f"IME test(s) failed: {', '.join(failed)}")
        if self.ime_unit and self.ime_unit.returncode != 0:
            raise CaseFailure(f"cargo test -p wrone-ime --lib failed; see {self.ime_unit_log}")
        return f"{len(names)} focus regression tests passed"


# ---------------------------------------------------------------------- cases
def case_ipc_daemon_unavailable(case: Case) -> str:
    proc = case.run(
        [sys.executable, IPC_SCRIPT, "--socket", case.socket, "state"],
        timeout=15,
    )
    output = (proc.stdout or "") + (proc.stderr or "")
    require(proc.returncode == 1, f"IPC client exit {proc.returncode}, expected 1")
    require_contains(output, "cannot connect", "daemon-unavailable client")
    require(not case.socket.exists(), "a daemon socket appeared without a daemon")
    return "explicit IPC connection error; no mock fallback"


def case_config_invalid(case: Case) -> str:
    config = case.write("config.toml", "[asr]\nquality = 5\n")
    proc = case.run(
        [case.runner.bin_default, "daemon", "--foreground", "--config", config],
        timeout=15,
    )
    output = (proc.stdout or "") + (proc.stderr or "")
    require(proc.returncode not in (0, 124), f"invalid config exit {proc.returncode}")
    require(
        "quality" in output or "TOML" in output or "config" in output.lower(),
        "invalid config did not name the failing field",
    )
    require(not case.socket.exists(), "daemon created a socket for an invalid config")
    return f"explicit config rejection (exit {proc.returncode})"


def case_model_missing(case: Case) -> str:
    case.ensure_real_models()
    empty = case.root / "empty-models"
    empty.mkdir()
    config = case.write(
        "config.toml",
        f'[asr]\nmodel_dir = "{empty}"\n[tts]\nenabled = false\n[llm]\nenabled = false\n',
    )
    proc = case.run(
        [case.runner.bin_real, "daemon", "--foreground", "--config", config],
        timeout=30,
    )
    output = (proc.stdout or "") + (proc.stderr or "")
    require(proc.returncode == 1, f"missing model exit {proc.returncode}, expected 1")
    require_contains(output, "model is missing", "missing-model daemon")
    require("mock" not in output.lower(), "missing model mentioned a mock fallback")
    return "explicit model-missing error; no mock/cloud fallback"


def case_model_corrupt(case: Case) -> str:
    case.ensure_real_models()
    corrupt = case.root / "corrupt-model"
    corrupt.mkdir()
    for name in (
        "encoder-epoch-1-avg-1.int8.onnx",
        "decoder-epoch-1-avg-1.onnx",
        "joiner-epoch-1-avg-1.int8.onnx",
    ):
        (corrupt / name).write_text("not-an-onnx-model")
    (corrupt / "tokens.txt").write_text("garbage\n")
    config = case.write(
        "config.toml",
        f'[asr]\nmodel_dir = "{corrupt}"\n[tts]\nenabled = false\n[llm]\nenabled = false\n',
    )
    proc = case.run(
        [case.runner.bin_real, "daemon", "--foreground", "--config", config],
        timeout=30,
    )
    output = (proc.stdout or "") + (proc.stderr or "")
    require(
        proc.returncode == 1,
        f"corrupt model exit {proc.returncode} (SIGABRT is a crash, not an error)",
    )
    require_contains(output, "corrupt", "corrupt-model daemon")
    require(
        "panic" not in output.lower() and "aborted" not in output.lower(),
        "corrupt model produced a panic/abort instead of an error",
    )
    return "structural ONNX/token validation reports an ASR error before sherpa"


def case_model_truncated(case: Case) -> str:
    case.ensure_real_models()
    real_dir = (
        case.runner.models_root
        / "asr"
        / "streaming-zipformer-bilingual-zh-en-2023-02-20"
    )
    encoder = next(iter(sorted(real_dir.glob("encoder*.onnx"))), None)
    decoder = next(iter(sorted(real_dir.glob("decoder*.onnx"))), None)
    joiner = next(iter(sorted(real_dir.glob("joiner*.onnx"))), None)
    tokens = real_dir / "tokens.txt"
    if not encoder or not decoder or not joiner or not tokens.is_file():
        raise NotRun(f"real streaming model files are incomplete in {real_dir}")
    truncated = case.root / "truncated-model"
    truncated.mkdir()
    limit = max(1024, min(1024 * 1024, encoder.stat().st_size // 2))
    with encoder.open("rb") as handle:
        data = handle.read(limit)
    (truncated / encoder.name).write_bytes(data)
    (truncated / decoder.name).symlink_to(decoder)
    (truncated / joiner.name).symlink_to(joiner)
    (truncated / "tokens.txt").symlink_to(tokens)
    config = case.write(
        "config.toml",
        f'[asr]\nmodel_dir = "{truncated}"\n[tts]\nenabled = false\n[llm]\nenabled = false\n',
    )
    proc = case.run(
        [case.runner.bin_real, "daemon", "--foreground", "--config", config],
        timeout=30,
    )
    output = (proc.stdout or "") + (proc.stderr or "")
    require(proc.returncode == 1, f"truncated model exit {proc.returncode}, expected 1")
    require_contains(output, "corrupt", "truncated-model daemon")
    return "truncated ONNX is rejected before the C API can throw"


def _fake_llama(case: Case, name: str, body: str) -> Path:
    return case.write_script(f"bin/{name}", "#!/bin/sh\n" + body)


def case_llama_server_crash(case: Case) -> str:
    if not case.runner.real_binary_ok:
        raise NotRun(case.runner._real_build_error or "real-feature binary is unavailable")
    binary = _fake_llama(case, "llama-crash", 'echo "fake llama crash" >&2\nexit 3\n')
    model = case.write("dummy.gguf", "dummy")
    config = case.write(
        "llm.toml",
        f'[llm]\nenabled = true\nserver_binary = "{binary}"\nmodel = "{model}"\n',
    )
    proc = case.run(
        [
            case.runner.bin_real,
            "llama-smoke",
            "--config",
            config,
            "--binary",
            binary,
            "--model",
            model,
            "--seconds",
            "1",
        ],
        timeout=30,
    )
    output = (proc.stdout or "") + (proc.stderr or "")
    if case.runner.feature_missing(output):
        raise NotRun("wrone-cli was built without the llama feature")
    require(proc.returncode == 1, f"llama crash exit {proc.returncode}, expected 1")
    require_contains(output, "exited during startup with code 3", "llama crash")
    return "llama-server crash surfaces as an explicit LLM error"


def case_llama_server_hang(case: Case) -> str:
    if not case.runner.real_binary_ok:
        raise NotRun(case.runner._real_build_error or "real-feature binary is unavailable")
    pidfile = case.root / "llama.pid"
    binary = _fake_llama(
        case,
        "llama-hang",
        f'echo $$ > "{pidfile}"\nexec sleep 60\n',
    )
    model = case.write("dummy.gguf", "dummy")
    config = case.write(
        "llm.toml",
        f'[llm]\nenabled = true\nserver_binary = "{binary}"\nmodel = "{model}"\n',
    )
    started = time.monotonic()
    proc = case.run(
        [
            case.runner.bin_real,
            "llama-smoke",
            "--config",
            config,
            "--binary",
            binary,
            "--model",
            model,
            "--seconds",
            "1",
        ],
        timeout=30,
    )
    elapsed = time.monotonic() - started
    output = (proc.stdout or "") + (proc.stderr or "")
    if case.runner.feature_missing(output):
        raise NotRun("wrone-cli was built without the llama feature")
    require(proc.returncode == 1, f"llama hang exit {proc.returncode}, expected 1")
    require_contains(output, "did not become healthy within 10000 ms", "llama hang")
    require(elapsed < 20.0, f"hang timeout took {elapsed:.1f}s, expected ~10s")
    require(pidfile.exists(), "fake llama-server was not spawned")
    pid = int(pidfile.read_text().strip())
    require(not process_alive(pid), f"llama-server child {pid} survived the timeout")
    return f"explicit 10 s startup timeout in {elapsed:.1f}s; child reaped"


def case_pw_record_missing(case: Case) -> str:
    case.ensure_real_models()
    config = case.write(
        "config.toml",
        '[audio]\ncapture_command = "/nonexistent/wrone-pw-record"\nvad_enabled = false\n'
        "[tts]\nenabled = false\n[llm]\nenabled = false\n",
    )
    daemon = case.start_daemon(case.runner.bin_real, config, timeout=60)
    response, _ = case.ipc(
        daemon, {"type": "start_dictation", "mode": "toggle"}, timeout=20
    )
    require(response.get("type") == "error", f"start returned {response.get('type')}")
    require(response.get("code") == "audio", f"error code is {response.get('code')!r}")
    require_contains(
        response.get("message", ""), "cannot start", "missing pw-record"
    )
    code = daemon.stop()
    require(code == 0, f"daemon exit {code} after the audio error")
    return "missing pw-record returns error code=audio and the daemon stays healthy"


def case_pw_record_exit_failure(case: Case) -> str:
    case.ensure_real_models()
    capture = case.write_script(
        "bin/pw-record",
        '#!/bin/sh\necho "fake pw-record failure" >&2\nexit 5\n',
    )
    config = case.write(
        "config.toml",
        f'[audio]\ncapture_command = "{capture}"\nvad_enabled = false\n'
        "[tts]\nenabled = false\n[llm]\nenabled = false\n",
    )
    daemon = case.start_daemon(case.runner.bin_real, config, timeout=60)
    with IpcClient(str(daemon.socket), timeout=20) as client:
        response, _ = client.request(
            {"type": "start_dictation", "mode": "toggle"}, timeout=20
        )
        if response.get("type") == "error":
            message = response.get("message", "")
            require(response.get("code") == "audio", f"error code {response.get('code')!r}")
        else:
            event = client.wait_for_event("error", timeout=15)
            message = event.get("message", "")
        require_contains(message, "exited with", "pw-record failure")
        require_contains(message, "5", "pw-record failure exit code")
        state, _ = client.request({"type": "get_state"}, timeout=10)
        require(
            state.get("type") == "state",
            "daemon did not answer get_state after the capture failure",
        )
        require(
            state.get("state") in ("idle", "error", "listening"),
            f"unexpected state after capture failure: {state.get('state')!r}",
        )
    code = daemon.stop()
    require(code == 0, f"daemon exit {code} after the capture failure")
    return "pw-record exit 5 surfaces as an explicit audio error"


def case_pw_play_exit_failure(case: Case) -> str:
    case.ensure_real_models(tts=True)
    player = case.write_script(
        "bin/pw-play",
        '#!/bin/sh\necho "fake pw-play failure" >&2\nexit 4\n',
    )
    config = case.write(
        "config.toml",
        "[audio]\nvad_enabled = false\n[tts]\nenabled = true\n[llm]\nenabled = false\n",
    )
    env = case.env(PATH=f"{player.parent}:{os.environ.get('PATH', '')}")
    daemon = case.start_daemon(case.runner.bin_real, config, env=env, timeout=90)
    with IpcClient(str(daemon.socket), timeout=90) as client:
        response, _ = client.request(
            {"type": "speak", "text": "fault-probe", "source": "explicit"},
            timeout=90,
        )
        require(response.get("type") == "error", f"speak returned {response.get('type')}")
        require(response.get("code") == "audio", f"error code is {response.get('code')!r}")
        message = response.get("message", "")
        require_contains(message, "pw-play exited with", "pw-play failure")
        require_contains(message, "4", "pw-play failure exit status")
        time.sleep(0.2)
        state, _ = client.request({"type": "get_state"}, timeout=10)
    require(state.get("state") != "speaking", "pipeline stayed in speaking after the error")
    require(state.get("playback") != "playing", "playback stayed playing after the error")
    code = daemon.stop()
    require(code == 0, f"daemon exit {code} after the playback failure")
    return "pw-play exit 4 returns error code=audio and playback returns to idle"


def _bwrap_prefix(
    case: Case, *, tmpfs: tuple[Path, int] | None = None
) -> list[str]:
    bwrap = case.runner.bwrap
    if not bwrap:
        raise NotRun("bubblewrap (bwrap) is unavailable")
    prefix = [
        bwrap,
        "--unshare-all",
        "--die-with-parent",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--proc",
        "/proc",
        "--bind",
        str(case.root),
        str(case.root),
    ]
    if tmpfs is not None:
        path, size = tmpfs
        path.mkdir(mode=0o700, exist_ok=True)
        prefix += ["--size", str(size), "--tmpfs", str(path)]
    return prefix


def _bwrap_works(case: Case) -> str | None:
    prefix = _bwrap_prefix(case)
    probe = subprocess.run(
        [*prefix, "/bin/true"],
        env=case.env(),
        capture_output=True,
        text=True,
        timeout=30,
    )
    if probe.returncode != 0:
        return (probe.stderr or probe.stdout or "bwrap probe failed").strip()
    return None


def case_disk_full_playback(case: Case) -> str:
    case.ensure_real_models(tts=True)
    if not case.runner.bwrap:
        raise NotRun("bubblewrap (bwrap) is unavailable")
    error = _bwrap_works(case)
    if error:
        raise NotRun(f"bwrap cannot create a sandbox here: {error}")
    config = case.write(
        "config.toml",
        "[audio]\nvad_enabled = false\n[tts]\nenabled = true\n[llm]\nenabled = false\n",
    )
    full_tmp = case.root / "full-tmp"
    env = case.env(TMPDIR=str(full_tmp))
    prefix = _bwrap_prefix(case, tmpfs=(full_tmp, 64 * 1024))
    argv = [
        *prefix,
        "/bin/sh",
        "-c",
        'head -c 60000 /dev/zero > "$TMPDIR/fill" 2>/dev/null; '
        'exec "$1" daemon --foreground --config "$2"',
        "sh",
        str(case.runner.bin_real),
        str(config),
    ]
    try:
        daemon = case.start_daemon_argv(argv, env=env, timeout=90)
    except CaseFailure as err:
        text = str(err).lower()
        require(
            "no space left" in text or "space left on device" in text,
            f"disk-full startup failed without an explicit ENOSPC error: {err}",
        )
        return "startup fails explicitly on a full /tmp (ENOSPC)"

    with IpcClient(str(daemon.socket), timeout=90) as client:
        response, _ = client.request(
            {"type": "speak", "text": "disk-full-probe", "source": "explicit"},
            timeout=90,
        )
    require(response.get("type") == "error", "speak succeeded on a full disk")
    message = (response.get("message") or "").lower()
    require(
        "no space left" in message
        or "space left on device" in message
        or "cannot create playback file" in message,
        f"full-disk error was not explicit: {response.get('message')!r}",
    )
    daemon.stop()
    return "speak returns an explicit ENOSPC audio error; no silent success"


def case_network_offline(case: Case) -> str:
    case.ensure_real_models()
    if not case.runner.bwrap:
        raise NotRun("bubblewrap (bwrap) is unavailable")
    error = _bwrap_works(case)
    if error:
        raise NotRun(f"bwrap cannot create a sandbox here: {error}")
    capture = case.write_script(
        "bin/pw-record",
        "#!/bin/sh\n# 10 s of 16 kHz mono s16le silence\nhead -c 320000 /dev/zero\n",
    )
    config = case.write(
        "config.toml",
        f'[audio]\ncapture_command = "{capture}"\nvad_enabled = false\n'
        "[tts]\nenabled = false\n[llm]\nenabled = false\n",
    )
    prefix = _bwrap_prefix(case)
    daemon = case.start_daemon(
        case.runner.bin_real,
        config,
        argv_prefix=prefix,
        timeout=90,
    )
    with IpcClient(str(daemon.socket), timeout=30) as client:
        response, _ = client.request(
            {"type": "start_dictation", "mode": "toggle"}, timeout=30
        )
        require(response.get("type") == "ok", f"offline start returned {response.get('type')}")
        time.sleep(0.3)
        stop, _ = client.request({"type": "stop_dictation"}, timeout=30)
        require(stop.get("type") == "ok", f"offline stop returned {stop.get('type')}")
        deadline = time.monotonic() + 15
        state = {}
        while time.monotonic() < deadline:
            state, _ = client.request({"type": "get_state"}, timeout=10)
            if state.get("state") == "idle":
                break
            time.sleep(0.1)
    require(
        state.get("state") == "idle",
        f"offline dictation did not return to idle: {state.get('state')!r}",
    )
    code = daemon.stop()
    require(code == 0, f"offline daemon exit {code}")
    return "real ASR dictation completes inside an isolated network namespace"


def case_socket_non_socket_path(case: Case) -> str:
    socket_dir = case.socket.parent
    socket_dir.mkdir(parents=True, exist_ok=True)
    os.chmod(socket_dir, 0o700)
    case.socket.write_text("sentinel")
    config = case.write(
        "config.toml",
        "[tts]\nenabled = false\n[llm]\nenabled = false\n",
    )
    proc = case.run(
        [case.runner.bin_default, "daemon", "--foreground", "--mock", "--config", config],
        timeout=15,
    )
    output = (proc.stdout or "") + (proc.stderr or "")
    require(proc.returncode == 1, f"non-socket path exit {proc.returncode}, expected 1")
    require_contains(output, "refusing to replace non-socket path", "non-socket path")
    require(case.socket.read_text() == "sentinel", "the sentinel file was modified")
    return "daemon refuses to replace a non-socket file"


def case_socket_unwritable_runtime(case: Case) -> str:
    os.chmod(case.runtime, 0o500)
    config = case.write(
        "config.toml",
        "[tts]\nenabled = false\n[llm]\nenabled = false\n",
    )
    try:
        proc = case.run(
            [case.runner.bin_default, "daemon", "--foreground", "--mock", "--config", config],
            timeout=15,
        )
    finally:
        os.chmod(case.runtime, 0o700)
    output = (proc.stdout or "") + (proc.stderr or "")
    require(proc.returncode == 1, f"unwritable runtime exit {proc.returncode}, expected 1")
    require_contains(output, "cannot create", "unwritable runtime")
    return "unwritable XDG_RUNTIME_DIR produces an explicit IPC error"


def case_socket_permissions_strict(case: Case) -> str:
    socket_dir = case.socket.parent
    socket_dir.mkdir(parents=True, exist_ok=True)
    os.chmod(case.runtime, 0o755)
    os.chmod(socket_dir, 0o755)
    config = case.write(
        "config.toml",
        "[tts]\nenabled = false\n[llm]\nenabled = false\n",
    )
    daemon = case.start_daemon(
        case.runner.bin_default, config, args=["--mock"], timeout=60
    )
    require(file_mode(case.socket) == 0o600, f"socket mode is {file_mode(case.socket):o}")
    require(file_mode(socket_dir) == 0o700, f"runtime dir mode is {file_mode(socket_dir):o}")
    response, _ = case.ipc(daemon, {"type": "get_state"}, timeout=10)
    require(response.get("type") == "state", "IPC failed with strict permissions")
    daemon.stop()
    return "socket 0600 and runtime directory 0700 even when created permissively"


def case_daemon_kill9_recovery(case: Case) -> str:
    config = case.write(
        "config.toml",
        "[tts]\nenabled = false\n[llm]\nenabled = false\n",
    )
    first = case.start_daemon(
        case.runner.bin_default, config, args=["--mock"], timeout=60
    )
    response, _ = case.ipc(first, {"type": "get_state"}, timeout=10)
    require(response.get("type") == "state", "daemon did not answer before kill -9")
    code = first.kill9()
    require(code == -signal.SIGKILL, f"kill -9 produced exit {code}")
    require(case.socket.exists(), "the stale socket disappeared after kill -9")
    second = case.start_daemon(
        case.runner.bin_default, config, args=["--mock"], timeout=60
    )
    response, _ = case.ipc(second, {"type": "get_state"}, timeout=10)
    require(response.get("type") == "state", "daemon did not recover from a stale socket")
    require(second.stop() == 0, "recovered daemon did not shut down cleanly")
    require(not case.socket.exists(), "socket survived a clean shutdown")
    return "stale socket after kill -9 is removed on restart; IPC recovers"


def case_focus_daemon_unavailable(case: Case) -> str:
    return case.runner.require_ime_tests(
        [
            "tests::focus_in_then_daemon_error_recovers_for_the_next_focus",
            "tests::error_notifies_and_clears_preedit",
            "tests::toggle_without_focus_is_ignored",
        ]
    )


def case_focus_start_focusout_race(case: Case) -> str:
    return case.runner.require_ime_tests(
        [
            "tests::focus_out_drops_late_final_text_and_rejects_late_listening",
            "tests::late_focus_out_for_another_context_keeps_a_pending_start",
            "tests::focus_during_finalization_waits_for_idle",
            "tests::focus_out_id_closes_an_unupgraded_synthetic_focus",
        ]
    )


def case_focus_late_content_type(case: Case) -> str:
    return case.runner.require_ime_tests(
        [
            "tests::late_exclusion_cancels_the_active_session",
            "tests::stale_excluded_content_type_burst_does_not_block_allowed_focus",
            "tests::duplicate_focus_events_are_deduplicated",
            "tests::content_type_before_enable_waits_for_enable",
        ]
    )


def case_focus_input_method_switch(case: Case) -> str:
    return case.runner.require_ime_tests(
        [
            "tests::hide_preedit_survives_focus_loss_but_text_effects_do_not",
            "tests::stale_effects_are_not_current",
            "tests::focus_loss_hide_for_another_engine_survives_new_preedit",
            "tests::disable_and_reset_cancel_and_clear_focus",
            "tests::final_text_after_cancel_is_not_committed",
        ]
    )


def case_focus_dictation_dbus(case: Case) -> str:
    if not which("dbus-daemon"):
        raise NotRun("dbus-daemon is unavailable; cannot run the private D-Bus harness")
    proc = case.runner.cargo(
        ["test", "-p", "wrone-ime", "--test", "focus_dictation_dbus", "--", "--test-threads=1"],
        case.runner.ime_dbus_log,
        900,
    )
    text = case.runner.ime_dbus_log.read_text(errors="replace")
    passed = re.findall(r"test result: ok\. (\d+) passed", text)
    require(proc.returncode == 0, f"focus D-Bus integration tests failed; see {case.runner.ime_dbus_log}")
    total = sum(int(value) for value in passed)
    require(total >= 8, f"only {total} focus D-Bus tests ran")
    return f"{total} private-D-Bus focus tests passed"


def case_suspend_resume(case: Case) -> str:
    return case.runner.graphical_case("suspend_resume")


def case_audio_hotplug(case: Case) -> str:
    return case.runner.graphical_case("audio_hotplug")


def case_live_ibus_focus(case: Case) -> str:
    return case.runner.graphical_case("live_ibus_focus")


def case_daemon_kill_live_dictation(case: Case) -> str:
    return case.runner.graphical_case("daemon_kill_live_dictation")


CASES = [
    ("ipc_daemon_unavailable", case_ipc_daemon_unavailable),
    ("config_invalid", case_config_invalid),
    ("model_missing", case_model_missing),
    ("model_corrupt", case_model_corrupt),
    ("model_truncated", case_model_truncated),
    ("llama_server_crash", case_llama_server_crash),
    ("llama_server_hang", case_llama_server_hang),
    ("pw_record_missing", case_pw_record_missing),
    ("pw_record_exit_failure", case_pw_record_exit_failure),
    ("pw_play_exit_failure", case_pw_play_exit_failure),
    ("disk_full_playback", case_disk_full_playback),
    ("network_offline", case_network_offline),
    ("socket_non_socket_path", case_socket_non_socket_path),
    ("socket_unwritable_runtime", case_socket_unwritable_runtime),
    ("socket_permissions_strict", case_socket_permissions_strict),
    ("daemon_kill9_recovery", case_daemon_kill9_recovery),
    ("focus_daemon_unavailable", case_focus_daemon_unavailable),
    ("focus_start_focusout_race", case_focus_start_focusout_race),
    ("focus_late_content_type", case_focus_late_content_type),
    ("focus_input_method_switch", case_focus_input_method_switch),
    ("focus_dictation_dbus", case_focus_dictation_dbus),
    ("suspend_resume", case_suspend_resume),
    ("audio_hotplug", case_audio_hotplug),
    ("live_ibus_focus", case_live_ibus_focus),
    ("daemon_kill_live_dictation", case_daemon_kill_live_dictation),
]


# --------------------------------------------------------------------- report
def write_json(path: Path, document: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temp = path.with_name(path.name + ".tmp")
    temp.write_text(json.dumps(document, indent=2, ensure_ascii=False) + "\n")
    os.chmod(temp, 0o600)
    temp.replace(path)


def write_markdown(path: Path, document: dict) -> None:
    summary = document["summary"]
    lines = [
        "# Wrone fault-injection summary",
        "",
        f"- label: `{document['label']}`",
        f"- started: {document['started_at']}",
        f"- duration: {document['duration_s']:.1f} s",
        f"- result: **{summary['status'].upper()}**",
        f"- pass: {summary['pass']}  fail: {summary['fail']}  "
        f"not_run: {summary['not_run']}",
        "",
        "## Cases",
        "",
        "| case | status | detail | log |",
        "| --- | --- | --- | --- |",
    ]
    for case in document["cases"]:
        detail = case["detail"].replace("|", "\\|").replace("\n", " ")
        lines.append(
            f"| `{case['name']}` | {case['status'].upper()} | {detail} | "
            f"`{case['log']}` |"
        )
    lines += [
        "",
        "## Notes",
        "",
        "- `PASS` means the expected explicit error or recovery was observed.",
        "- `NOT_RUN` is never counted as `PASS`; see the detail column for the",
        "  missing VM/privilege prerequisite.",
        "- Disk-full and network-off cases run inside a bubblewrap namespace;",
        "  no host mounts, firewall rules or user configuration are changed.",
        "- Logs contain metadata only. Transcript text is never written.",
        "",
    ]
    temp = path.with_name(path.name + ".tmp")
    temp.write_text("\n".join(lines))
    os.chmod(temp, 0o600)
    temp.replace(path)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Wrone W-028 fault injection")
    parser.add_argument("--out-dir", default=str(ROOT / "framework" / "evidence" / "W-028"))
    parser.add_argument("--models-root", default=str(DEFAULT_MODELS))
    parser.add_argument("--label", default="")
    parser.add_argument("--skip-build", action="store_true")
    parser.add_argument("--no-restore", action="store_true")
    parser.add_argument("--keep-work", action="store_true")
    parser.add_argument("--work-dir", default="")
    parser.add_argument("--only", default="", help="comma-separated case names")
    parser.add_argument(
        "--graphical-evidence",
        default="",
        help="validated W-028 graphical-VM JSON report; covers the four VM cases",
    )
    args = parser.parse_args(argv)

    os.umask(0o077)
    runner = Runner(args)
    runner.prepare()
    print(f"fault injection: {runner.out_dir}")
    print(f"sandbox:         {runner.work_root}")
    print(f"models:          {runner.models_root}")
    if runner.graphical:
        print(f"graphical:       {runner.graphical['run_id']} ({runner.graphical['path']})")
    if runner._real_build_error:
        print(f"real build:      {runner._real_build_error}")

    selected = CASES
    if args.only:
        wanted = {name.strip() for name in args.only.split(",") if name.strip()}
        unknown = wanted - {name for name, _ in CASES}
        if unknown:
            print(f"unknown case(s): {', '.join(sorted(unknown))}", file=sys.stderr)
            return 2
        selected = [(name, fn) for name, fn in CASES if name in wanted]
    for name, fn in selected:
        runner.run_case(name, fn)

    duration = time.monotonic() - runner.started_monotonic
    passed = sum(1 for case in runner.cases if case["status"] == "pass")
    failed = sum(1 for case in runner.cases if case["status"] == "fail")
    not_run = sum(1 for case in runner.cases if case["status"] == "not_run")
    if failed:
        status = "fail"
    elif not_run:
        status = "incomplete"
    else:
        status = "pass"
    document = {
        "schema": SCHEMA,
        "label": args.label or f"wrone-faults-{runner.stamp}",
        "started_at": runner.started_at,
        "duration_s": round(duration, 1),
        "summary": {
            "status": status,
            "pass": passed,
            "fail": failed,
            "not_run": not_run,
        },
        "graphical": (
            {
                "run_id": runner.graphical["run_id"],
                "path": runner.graphical["path"],
            }
            if runner.graphical
            else None
        ),
        "cases": runner.cases,
    }
    json_path = runner.out_dir / f"faults-{runner.stamp}.json"
    md_path = runner.out_dir / f"faults-{runner.stamp}.md"
    write_json(json_path, document)
    write_markdown(md_path, document)

    print("")
    print(f"summary: PASS={passed} FAIL={failed} NOT_RUN={not_run}")
    print(f"status:  {status}")
    print(f"json:    {json_path}")
    print(f"markdown:{md_path}")
    for case in runner.cases:
        if case["status"] == "not_run":
            print(f"NOT_RUN: {case['name']}: {case['detail']}")
    if not runner.keep_work:
        shutil.rmtree(runner.work_root, ignore_errors=True)
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
