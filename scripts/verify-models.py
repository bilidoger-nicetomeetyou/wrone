#!/usr/bin/env python3
"""Verify a model profile against framework/models.toml (F-05).

Usage:
    scripts/verify-models.py <profile-id> <model-dir>

Exits non-zero on a missing file, size mismatch, or SHA-256 mismatch.
Prints a short line per file so evidence logs show what was checked.
"""

from __future__ import annotations

import hashlib
import sys
import tomllib
from pathlib import Path


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print("usage: verify-models.py <profile-id> <model-dir>", file=sys.stderr)
        return 2
    profile_id, model_dir_arg = argv[1], argv[2]
    root = Path(__file__).resolve().parent.parent
    manifest_path = root / "framework/models.toml"
    manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))

    profiles = {profile["id"]: profile for profile in manifest.get("profiles", [])}
    profile = profiles.get(profile_id)
    if profile is None:
        print(f"unknown model profile: {profile_id}", file=sys.stderr)
        return 2

    model_dir = Path(model_dir_arg)
    failures = 0
    for entry in profile.get("files", []):
        path = model_dir / entry["path"]
        if not path.is_file():
            print(f"MISSING  {entry['path']}", file=sys.stderr)
            failures += 1
            continue
        data = path.read_bytes()
        if len(data) != entry["size"]:
            print(
                f"SIZE     {entry['path']}: {len(data)} != {entry['size']}",
                file=sys.stderr,
            )
            failures += 1
            continue
        digest = hashlib.sha256(data).hexdigest()
        if digest != entry["sha256"]:
            print(
                f"SHA256   {entry['path']}: {digest} != {entry['sha256']}",
                file=sys.stderr,
            )
            failures += 1
            continue
        print(f"ok  {entry['path']}  {digest[:12]}  {entry['size']}")

    if failures:
        return 1
    print(f"model profile verified: {profile_id}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
