#!/usr/bin/env python3
"""Unit tests for the W-026 SPDX policy evaluator."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from supply_chain import license_allowed  # noqa: E402


class LicensePolicyTest(unittest.TestCase):
    def assert_allowed(self, expression: str) -> None:
        allowed, reason = license_allowed(expression)
        self.assertTrue(allowed, f"{expression}: {reason}")

    def assert_rejected(self, expression: str) -> None:
        allowed, _ = license_allowed(expression)
        self.assertFalse(allowed, expression)

    def test_simple_permissive_licenses(self) -> None:
        for expression in ("MIT", "Apache-2.0", "BSD-3-Clause", "ISC", "Unicode-3.0"):
            self.assert_allowed(expression)

    def test_or_accepts_one_permissive_branch(self) -> None:
        self.assert_allowed("MIT OR Apache-2.0")
        self.assert_allowed("MIT OR Apache-2.0 OR LGPL-2.1-or-later")

    def test_and_requires_every_branch(self) -> None:
        self.assert_allowed("(MIT OR Apache-2.0) AND Unicode-3.0")
        self.assert_rejected("MIT AND GPL-3.0")

    def test_with_exception(self) -> None:
        self.assert_allowed("Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT")
        self.assert_rejected("Apache-2.0 WITH Classpath-exception-2.0")

    def test_deprecated_slash_spelling(self) -> None:
        self.assert_allowed("MIT/Apache-2.0")

    def test_copyleft_and_unknown_licenses_are_rejected(self) -> None:
        self.assert_rejected("GPL-3.0")
        self.assert_rejected("AGPL-3.0-only")
        self.assert_rejected("LicenseRef-Proprietary")

    def test_malformed_expression_is_rejected(self) -> None:
        self.assert_rejected("MIT OR")
        self.assert_rejected("(MIT")

    def test_license_file_only_is_not_an_spdx_expression(self) -> None:
        # A path such as LICENSE-MIT/Apache-2.0 must never be rewritten into
        # an OR expression and accepted by the deprecated-slash rule.
        self.assert_rejected("LicenseRef-file:LICENSE-MIT/Apache-2.0")
        self.assert_rejected("LicenseRef-file:/usr/share/doc/copyright")
        self.assert_rejected("DocumentRef-x:LicenseRef-y")

    def test_license_file_only_packages_fail_the_report(self) -> None:
        import json
        import tempfile
        from types import SimpleNamespace

        from supply_chain import cmd_licenses

        with tempfile.TemporaryDirectory() as tmp:
            metadata = Path(tmp) / "metadata.json"
            out = Path(tmp) / "licenses.txt"
            metadata.write_text(
                json.dumps(
                    {
                        "packages": [
                            {
                                "name": "mystery",
                                "version": "1.0.0",
                                "license_file": "LICENSE-MIT/Apache-2.0",
                            }
                        ]
                    }
                )
            )
            rc = cmd_licenses(SimpleNamespace(metadata=str(metadata), out=str(out)))
            self.assertEqual(rc, 1)
            report = out.read_text()
            self.assertIn("FAIL\tmystery", report)
            self.assertIn("license_file only", report)


if __name__ == "__main__":
    unittest.main()
