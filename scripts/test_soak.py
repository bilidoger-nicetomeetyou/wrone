#!/usr/bin/env python3
"""Unit tests for the W-028 soak driver."""

import argparse
import json
import os
import stat
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import soak  # noqa: E402


def sample(
    t: float,
    rss: int | None = 100_000,
    vram: int | None = 1_000,
    fds: int | None = 20,
    threads: int | None = 10,
) -> dict:
    return {
        "t": t,
        "rss_kb": rss,
        "vram_mb": vram,
        "fds": fds,
        "threads": threads,
        "children": [],
        "state": None,
    }


def summarize(samples, **overrides):
    kwargs = {
        "warmup_s": 0.0,
        "errors": [],
        "cycles": 1,
        "events": {},
        "daemon_alive": True,
        "require_vram": False,
    }
    kwargs.update(overrides)
    return soak.summarize(samples, **kwargs)


class ParseDurationTest(unittest.TestCase):
    def test_plain_seconds(self) -> None:
        self.assertEqual(soak.parse_duration("30"), 30.0)
        self.assertEqual(soak.parse_duration(" 30 "), 30.0)

    def test_units(self) -> None:
        self.assertEqual(soak.parse_duration("1500ms"), 1.5)
        self.assertEqual(soak.parse_duration("30s"), 30.0)
        self.assertEqual(soak.parse_duration("2m"), 120.0)
        self.assertEqual(soak.parse_duration("2h"), 7200.0)

    def test_zero_is_allowed_for_warmup(self) -> None:
        self.assertEqual(soak.parse_duration("0"), 0.0)

    def test_invalid_values_are_rejected(self) -> None:
        for value in ("", "abc", "-1", "2x"):
            with self.assertRaises(argparse.ArgumentTypeError, msg=value):
                soak.parse_duration(value)


class SummarizeTest(unittest.TestCase):
    def test_flat_series_passes(self) -> None:
        result = summarize([sample(0), sample(60), sample(120)])
        self.assertEqual(result["status"], "pass")
        self.assertEqual(result["failures"], [])
        self.assertTrue(result["warmup_complete"])

    def test_rss_growth_over_limit_fails(self) -> None:
        result = summarize([sample(0, rss=100_000), sample(60, rss=111_000)])
        self.assertEqual(result["status"], "fail")
        self.assertTrue(
            any("RSS growth" in failure for failure in result["failures"])
        )

    def test_fd_and_thread_growth_fail(self) -> None:
        result = summarize(
            [
                sample(0, fds=20, threads=10),
                sample(60, fds=29, threads=19),
            ]
        )
        self.assertEqual(result["status"], "fail")
        self.assertTrue(
            any("fd count grew" in failure for failure in result["failures"])
        )
        self.assertTrue(
            any("thread count grew" in failure for failure in result["failures"])
        )

    def test_vram_is_optional_in_mock_mode(self) -> None:
        result = summarize(
            [sample(0, vram=None), sample(60, vram=None)],
            require_vram=False,
        )
        self.assertEqual(result["status"], "pass")
        self.assertFalse(result["vram_measured"])

    def test_required_vram_must_be_measured(self) -> None:
        result = summarize(
            [sample(0, vram=0), sample(60, vram=0)],
            require_vram=True,
        )
        self.assertEqual(result["status"], "fail")
        self.assertIn("VRAM was not measurable", result["failures"])

    def test_vram_growth_over_limit_fails(self) -> None:
        result = summarize(
            [sample(0, vram=1_000), sample(60, vram=1_060)],
            require_vram=True,
        )
        self.assertEqual(result["status"], "fail")
        self.assertTrue(
            any("VRAM growth" in failure for failure in result["failures"])
        )

    def test_warmup_window_uses_the_baseline_samples(self) -> None:
        result = summarize(
            [
                sample(0, rss=100_000),
                sample(30, rss=100_000),
                sample(60, rss=101_000),
            ],
            warmup_s=60.0,
        )
        self.assertEqual(result["status"], "pass")
        self.assertEqual(result["baseline"]["rss_kb"], 100_000.0)

    def test_short_run_with_warmup_fails(self) -> None:
        result = summarize([sample(0), sample(10)], warmup_s=30.0)
        self.assertEqual(result["status"], "fail")
        self.assertFalse(result["warmup_complete"])
        self.assertIn("run ended before the warmup window", result["failures"])

    def test_errors_and_dead_daemon_fail(self) -> None:
        result = summarize(
            [sample(0), sample(10)],
            errors=[{"cycle": 0, "error": "boom"}],
            daemon_alive=False,
        )
        self.assertEqual(result["status"], "fail")
        self.assertIn("1 cycle error(s)", result["failures"])
        self.assertIn("daemon was not alive at the final sample", result["failures"])

    def test_missing_metrics_fail_instead_of_being_ignored(self) -> None:
        result = summarize(
            [
                sample(0, rss=None, fds=None, threads=None),
                sample(10, rss=None, fds=None, threads=None),
            ]
        )
        self.assertEqual(result["status"], "fail")
        self.assertIn("RSS was not measurable", result["failures"])
        self.assertIn("fd count was not measurable", result["failures"])


class EvidenceTest(unittest.TestCase):
    def test_json_is_private_and_leaves_no_temporary_file(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "evidence" / "soak.json"
            soak.write_json_atomic(path, {"schema": soak.SOAK_SCHEMA})
            mode = stat.S_IMODE(os.stat(path).st_mode)
            self.assertEqual(mode, 0o600)
            self.assertEqual(json.loads(path.read_text()), {"schema": soak.SOAK_SCHEMA})
            self.assertFalse(path.with_name(path.name + ".tmp").exists())

    def test_summary_has_no_event_text(self) -> None:
        document = {
            "label": "test",
            "mode": "mock",
            "started_at": "2026-01-01T00:00:00+00:00",
            "requested_duration_s": 0,
            "duration_s": 1,
            "cycles": 1,
            "samples": [sample(0)],
            "summary": summarize([sample(0)]),
        }
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "summary.md"
            soak.write_summary(path, document)
            text = path.read_text(encoding="utf-8")
            self.assertIn("## Thresholds", text)
            self.assertIn("result: **PASS**", text)
            self.assertNotIn("你好", text)


if __name__ == "__main__":
    unittest.main()
