#!/usr/bin/env python3
"""W-026 supply-chain helpers: license policy, CycloneDX SBOM, CVE summary.

The script only uses the Python standard library so it runs offline in the
release gate. It is intentionally separate from the shell driver so each
report can be regenerated and inspected on its own.

Subcommands:
  licenses  Evaluate every Cargo package license against the allowlist.
  sbom      Write a CycloneDX 1.5 SBOM for Cargo + bundled native libraries.
  audit     Summarise `cargo audit --json` output and fail on vulnerabilities.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys
import tomllib
import uuid
from datetime import datetime, timezone
from pathlib import Path

# Permissive licenses that are acceptable for distributed runtime code.
# MPL-2.0 is a recorded exception: it is file-level copyleft, the dependency is
# unmodified, and its source is available from crates.io. See
# framework/docs/PROJECT-000/03-security.md (W-026).
ALLOWED_LICENSES = {
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "ISC",
    "MIT",
    "MPL-2.0",
    "Unicode-3.0",
    "Unlicense",
    "Zlib",
}
ALLOWED_EXCEPTIONS = {"LLVM-exception"}
LICENSE_EXCEPTIONS = {
    "MPL-2.0": "file-level copyleft; dependency is unmodified and source is on crates.io",
}


def fail(message: str) -> None:
    print(f"FAIL {message}")
    raise SystemExit(1)


# ---------------------------------------------------------------------------
# SPDX expression evaluation


def _normalise(expression: str) -> str:
    expression = expression.strip()
    # A few crates still use the deprecated "MIT/Apache-2.0" spelling.
    expression = re.sub(
        r"([A-Za-z0-9.+-]+)\s*/\s*([A-Za-z0-9.+-]+)", r"\1 OR \2", expression
    )
    expression = expression.replace("(", " ( ").replace(")", " ) ")
    return " ".join(expression.split())


def _tokenize(expression: str) -> list[str]:
    return _normalise(expression).split()


def _parse_atom(tokens: list[str], pos: int):
    if pos >= len(tokens):
        raise ValueError("unexpected end of SPDX expression")
    token = tokens[pos]
    if token == "(":
        node, pos = _parse_or(tokens, pos + 1)
        if pos >= len(tokens) or tokens[pos] != ")":
            raise ValueError("missing ')' in SPDX expression")
        return node, pos + 1
    if token in {"AND", "OR", "WITH", ")"}:
        raise ValueError(f"unexpected token {token!r} in SPDX expression")
    return ("license", token), pos + 1


def _parse_with(tokens: list[str], pos: int):
    node, pos = _parse_atom(tokens, pos)
    if pos < len(tokens) and tokens[pos] == "WITH":
        if pos + 1 >= len(tokens):
            raise ValueError("missing exception after WITH")
        node = ("with", node, tokens[pos + 1])
        pos += 2
    return node, pos


def _parse_and(tokens: list[str], pos: int):
    node, pos = _parse_with(tokens, pos)
    while pos < len(tokens) and tokens[pos] == "AND":
        right, pos = _parse_with(tokens, pos + 1)
        node = ("and", node, right)
    return node, pos


def _parse_or(tokens: list[str], pos: int):
    node, pos = _parse_and(tokens, pos)
    while pos < len(tokens) and tokens[pos] == "OR":
        right, pos = _parse_and(tokens, pos + 1)
        node = ("or", node, right)
    return node, pos


def license_allowed(expression: str) -> tuple[bool, str]:
    """Return (allowed, reason). OR means the user may choose any branch."""
    # Custom SPDX references (including license_file-only fallbacks) are never
    # allowlisted. Reject them before the deprecated-slash rewrite can turn a
    # file path such as LICENSE-MIT/Apache-2.0 into an acceptable OR.
    if "LicenseRef-" in expression or "DocumentRef-" in expression:
        return False, "custom SPDX license references are not allowlisted"
    try:
        node, pos = _parse_or(_tokenize(expression), 0)
    except ValueError as error:
        return False, f"cannot parse SPDX expression: {error}"
    if pos != len(_tokenize(expression)):
        return False, "trailing tokens in SPDX expression"

    def walk(current) -> tuple[bool, str]:
        kind = current[0]
        if kind == "license":
            name = current[1]
            if name in ALLOWED_LICENSES:
                return True, name
            return False, f"{name} is not in the allowlist"
        if kind == "or":
            left, left_reason = walk(current[1])
            if left:
                return True, left_reason
            right, right_reason = walk(current[2])
            if right:
                return True, right_reason
            return False, f"neither {left_reason} nor {right_reason}"
        if kind == "and":
            left, left_reason = walk(current[1])
            right, right_reason = walk(current[2])
            if left and right:
                return True, f"{left_reason} AND {right_reason}"
            return False, f"{left_reason} AND {right_reason}"
        if kind == "with":
            base, base_reason = walk(current[1])
            exception = current[2]
            if base and exception in ALLOWED_EXCEPTIONS:
                return True, f"{base_reason} WITH {exception}"
            return False, f"{base_reason} WITH unsupported exception {exception}"
        return False, f"unsupported node {kind!r}"

    return walk(node)


# ---------------------------------------------------------------------------
# License report


def _package_license(package: dict) -> tuple[str, str]:
    expression = (package.get("license") or "").strip()
    if expression:
        return expression, ""
    license_file = package.get("license_file")
    if license_file:
        return f"LicenseRef-file:{license_file}", "license_file only"
    return "", "no license field"


def cmd_licenses(args: argparse.Namespace) -> int:
    metadata = json.loads(Path(args.metadata).read_text())
    rows: list[str] = []
    failures = 0
    exceptions: list[str] = []
    for package in sorted(metadata["packages"], key=lambda item: (item["name"], item["version"])):
        expression, note = _package_license(package)
        if not expression:
            failures += 1
            rows.append(f"FAIL\t{package['name']}\t{package['version']}\t{note}")
            continue
        if note == "license_file only":
            failures += 1
            rows.append(
                f"FAIL\t{package['name']}\t{package['version']}\t"
                f"{expression}\tlicense_file only; no SPDX license expression"
            )
            continue
        allowed, reason = license_allowed(expression)
        if not allowed:
            failures += 1
        if expression in LICENSE_EXCEPTIONS:
            exceptions.append(f"{package['name']} {package['version']}: {expression}")
        rows.append(
            "\t".join(
                [
                    "PASS" if allowed else "FAIL",
                    package["name"],
                    package["version"],
                    expression,
                    reason if not allowed else "allowed",
                ]
            )
        )
    output = Path(args.out)
    output.parent.mkdir(parents=True, exist_ok=True)
    header = "status\tpackage\tversion\tlicense\treason\n"
    output.write_text(header + "\n".join(rows) + "\n")
    for exception in exceptions:
        print(f"NOTE license exception: {exception}")
    if failures:
        print(f"FAIL license allowlist ({failures} package(s) rejected; see {output})")
        for row in rows:
            if row.startswith("FAIL"):
                print(f"  {row}")
        return 1
    print(f"PASS license allowlist ({len(rows)} packages, 0 rejected; see {output})")
    return 0


# ---------------------------------------------------------------------------
# SBOM


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _lock_checksums(lockfile: Path) -> dict[tuple[str, str], str]:
    data = tomllib.loads(lockfile.read_text())
    checksums: dict[tuple[str, str], str] = {}
    for package in data.get("package", []):
        checksum = package.get("checksum")
        if checksum:
            checksums[(package["name"], package["version"])] = checksum
    return checksums


def _purl(name: str, version: str) -> str:
    return f"pkg:cargo/{name}@{version}"


def cmd_sbom(args: argparse.Namespace) -> int:
    metadata = json.loads(Path(args.metadata).read_text())
    checksums = _lock_checksums(Path(args.lockfile))
    deb_root = Path(args.deb_root) if args.deb_root else None
    native_dir = Path(args.native_dir) if args.native_dir else None

    components: list[dict] = []
    refs: dict[str, str] = {}
    for package in sorted(metadata["packages"], key=lambda item: (item["name"], item["version"])):
        name = package["name"]
        version = package["version"]
        ref = _purl(name, version)
        if ref in refs:
            print(f"FAIL duplicate SBOM component {ref}")
            return 1
        refs[package["id"]] = ref
        component = {
            "type": "library",
            "bom-ref": ref,
            "name": name,
            "version": version,
            "purl": ref,
            "properties": [
                {"name": "wrone:workspace", "value": "true" if package.get("source") is None else "false"},
            ],
        }
        expression, _ = _package_license(package)
        if expression:
            component["licenses"] = [{"expression": expression}]
        checksum = checksums.get((name, version))
        if checksum:
            component["hashes"] = [{"alg": "SHA-256", "content": checksum}]
        source = package.get("source")
        if source:
            component["properties"].append({"name": "wrone:source", "value": source})
        components.append(component)

    native_refs: list[str] = []
    native_manifest = Path(args.native_manifest)
    if native_manifest.is_file():
        native = tomllib.loads(native_manifest.read_text())
        for item in native.get("component", []):
            name = item["name"]
            version = item["version"]
            ref = item.get("purl") or f"pkg:generic/{name}@{version}"
            component = {
                "type": item.get("type", "library"),
                "bom-ref": ref,
                "name": name,
                "version": version,
                "purl": ref,
                "licenses": [{"expression": item["license"]}],
                "properties": [
                    {"name": "wrone:native", "value": "true"},
                ],
            }
            packaged_path = item.get("packaged_path")
            if packaged_path:
                actual = Path(packaged_path)
                if deb_root is not None:
                    actual = deb_root / packaged_path
                elif native_dir is not None:
                    actual = native_dir / Path(packaged_path).name
                expected = item.get("sha256", "")
                if deb_root is not None or native_dir is not None:
                    if not actual.is_file():
                        print(f"FAIL native component file is missing: {actual}")
                        return 1
                    digest = _sha256(actual)
                    if expected and digest != expected:
                        print(f"FAIL native component hash mismatch: {actual}")
                        print(f"  expected {expected}")
                        print(f"  actual   {digest}")
                        return 1
                    component["hashes"] = [{"alg": "SHA-256", "content": digest}]
                    component["properties"].append(
                        {"name": "wrone:packaged-path", "value": packaged_path}
                    )
                elif expected:
                    # CI may not have the native libraries. Keep the expected
                    # hash in the SBOM but never claim it was verified.
                    component["hashes"] = [{"alg": "SHA-256", "content": expected}]
                    component["properties"].append(
                        {"name": "wrone:hash-verified", "value": "false"}
                    )
                    print(
                        "NOTE native library hash was not verified (no package or "
                        f"native directory): {packaged_path}"
                    )
                else:
                    print(f"FAIL native component has no hash: {packaged_path}")
                    return 1
            else:
                component["properties"].append(
                    {"name": "wrone:external-runtime", "value": "true"}
                )
            components.append(component)
            native_refs.append(ref)
    else:
        print(f"NOTE native manifest not found: {native_manifest}")

    version_candidates = sorted(
        {package["version"] for package in metadata["packages"] if package.get("source") is None}
    )
    default_version = version_candidates[0] if version_candidates else "0.0.0"
    workspace_version = os.environ.get("WRONE_VERSION", default_version)
    app_ref = f"pkg:generic/wrone@{workspace_version}"
    dependencies: list[dict] = []
    node_refs: dict[str, list[str]] = {}
    for node in metadata.get("resolve", {}).get("nodes", []):
        source_ref = refs.get(node["id"])
        if not source_ref:
            continue
        targets = sorted(refs[dep] for dep in node.get("dependencies", []) if dep in refs)
        node_refs[source_ref] = targets
    workspace_refs = sorted(
        refs[package["id"]]
        for package in metadata["packages"]
        if package.get("source") is None and package["id"] in refs
    )
    dependencies.append(
        {"ref": app_ref, "dependsOn": sorted(set(workspace_refs + native_refs))}
    )
    for ref, targets in sorted(node_refs.items()):
        dependencies.append({"ref": ref, "dependsOn": targets})

    epoch = os.environ.get("SOURCE_DATE_EPOCH")
    if epoch:
        timestamp = datetime.fromtimestamp(int(epoch), tz=timezone.utc).isoformat().replace("+00:00", "Z")
    else:
        timestamp = datetime.now(tz=timezone.utc).isoformat().replace("+00:00", "Z")
    serial = uuid.uuid5(
        uuid.NAMESPACE_URL,
        f"https://github.com/bilidoger-nicetomeetyou/wrone/sbom/{workspace_version}/{args.commit}",
    )
    sbom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{serial}",
        "version": 1,
        "metadata": {
            "timestamp": timestamp,
            "component": {
                "type": "application",
                "bom-ref": app_ref,
                "name": "wrone",
                "version": workspace_version,
                "licenses": [{"expression": "MIT OR Apache-2.0"}],
            },
            "tools": [
                {"vendor": "Wrone", "name": "verify-supply-chain.sh", "version": "1"}
            ],
        },
        "components": sorted(components, key=lambda item: item["bom-ref"]),
        "dependencies": dependencies,
    }
    output = Path(args.out)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(sbom, indent=2, sort_keys=True) + "\n")
    print(
        f"PASS SBOM ({len(components)} components, {len(native_refs)} native; see {output})"
    )
    return 0


# ---------------------------------------------------------------------------
# CVE summary


def _cvss_severity(vector: str) -> str:
    """Approximate severity from a CVSS v3 vector without the full formula."""
    metrics = dict(part.split(":", 1) for part in vector.split("/") if ":" in part)
    impacts = [metrics.get(key, "N") for key in ("C", "I", "A")]
    if "H" in impacts:
        return "high-or-critical"
    if "L" in impacts:
        return "low-or-medium"
    return "informational"


def cmd_audit(args: argparse.Namespace) -> int:
    raw_path = Path(args.report)
    if not raw_path.is_file() or raw_path.stat().st_size == 0:
        print(f"NOT_RUN cargo audit report is missing: {raw_path}")
        return 2
    try:
        data = json.loads(raw_path.read_text())
    except json.JSONDecodeError as error:
        print(f"FAIL cargo audit report is not valid JSON: {error}")
        return 1
    vulnerabilities = data.get("vulnerabilities", {})
    entries = vulnerabilities.get("list", []) if isinstance(vulnerabilities, dict) else []
    findings = []
    for entry in entries:
        advisory = entry.get("advisory", {})
        vector = advisory.get("cvss", "")
        findings.append(
            {
                "id": advisory.get("id"),
                "package": advisory.get("package"),
                "title": advisory.get("title"),
                "cvss": vector,
                "severity": _cvss_severity(vector) if vector else "unknown",
                "patched": entry.get("versions", {}).get("patched", []),
                "paths": entry.get("paths", []),
            }
        )
    warnings = data.get("warnings", {})
    warning_count = sum(
        len(value) for value in warnings.values() if isinstance(value, list)
    ) if isinstance(warnings, dict) else 0
    report = {
        "schema": "wrone.supply-chain.v1",
        "database": data.get("database", {}),
        "lockfile": data.get("lockfile", {}),
        "vulnerabilities": {
            "count": len(findings),
            "high_or_critical": sum(
                1 for finding in findings if finding["severity"] == "high-or-critical"
            ),
            "entries": findings,
        },
        "warnings": {"count": warning_count, "raw": warnings},
    }
    output = Path(args.out)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")
    if findings:
        print(f"FAIL cargo audit found {len(findings)} vulnerability(ies); see {output}")
        for finding in findings:
            print(
                f"  {finding['id']} {finding['package']} "
                f"severity={finding['severity']} patched={finding['patched']}"
            )
        return 1
    print(
        f"PASS cargo audit (0 vulnerabilities, {warning_count} warning(s); see {output})"
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    subparsers = parser.add_subparsers(dest="command", required=True)

    licenses = subparsers.add_parser("licenses")
    licenses.add_argument("--metadata", required=True)
    licenses.add_argument("--out", required=True)
    licenses.set_defaults(func=cmd_licenses)

    sbom = subparsers.add_parser("sbom")
    sbom.add_argument("--metadata", required=True)
    sbom.add_argument("--lockfile", required=True)
    sbom.add_argument("--deb-root")
    sbom.add_argument("--native-dir")
    sbom.add_argument("--native-manifest", required=True)
    sbom.add_argument("--out", required=True)
    sbom.add_argument("--commit", default="unknown")
    sbom.set_defaults(func=cmd_sbom)

    audit = subparsers.add_parser("audit")
    audit.add_argument("--report", required=True)
    audit.add_argument("--out", required=True)
    audit.set_defaults(func=cmd_audit)

    args = parser.parse_args()
    try:
        return args.func(args)
    except (KeyError, OSError, tomllib.TOMLDecodeError) as error:
        print(f"FAIL supply-chain report error: {error}")
        return 1


if __name__ == "__main__":
    sys.exit(main())
