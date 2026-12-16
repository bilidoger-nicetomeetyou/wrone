#!/usr/bin/env python3
"""Reproducible gettext catalog checks for Wrone (standard library only).

Checks:
  * every file in po/POTFILES.in exists;
  * every gettext()/gettext_args() literal msgid in those files is present in
    both po/en.po and po/zh_CN.po with a non-empty msgstr;
  * dynamic msgids (constant tables, clap help text, runtime-selected fields)
    are present in both catalogs;
  * {placeholder} sets are identical between msgid and msgstr;
  * catalogs have identical msgid sets.
"""
from __future__ import annotations

import ast
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PO_DIR = ROOT / "po"
GETTEXT_RE = re.compile(r'gettext(?:_args)?\s*\(\s*"((?:[^"\\]|\\.)*)"', re.S)
PLACEHOLDER_RE = re.compile(r"\{[A-Za-z_][A-Za-z0-9_]*\}")

# Values passed to gettext() indirectly instead of as a literal.
DYNAMIC_MSGIDS = [
    # settings/form.rs: SETTINGS_GROUPS, *QUALITY_LABELS, parse_number_error call sites
    "Audio",
    "Recognition",
    "Text to speech",
    "Local polish",
    "Privacy",
    "Dictation",
    "Configuration",
    "Fast",
    "Balanced",
    "High",
    "Auto (visible fallback)",
    "{field} must be a whole number, got {raw}",
    "{field} must be a number, got {raw}",
    # clap help for feature-gated commands (cargo test extracts the default set)
    "Rewrite transcripts through the local llama-server.",
    "Override llm.server_binary.",
    "Override llm.model (a local .gguf file).",
    "Transcript to clean; repeat for several inputs.",
    "How many times each input is measured.",
    "Expected transcript language (auto, zh, en, mixed).",
    "Start the managed llama-server, probe /health and shut it down.",
    "How long to keep the server alive before shutdown.",
    "Synthesize speech with the local Kokoro model and write a WAV.",
    "Text to speak. Multiple arguments are joined with spaces.",
    "Kokoro model directory (defaults to tts.model_dir).",
    "Voice: numeric speaker id, zh, en or default.",
    "Speaking speed (0.5-2.0).",
    "Bypass the WAV cache for this run.",
    "Quality tier: fast, balanced, high or auto (defaults to tts.quality).",
    "Override the llama-tts executable (HQ tier).",
    "Override the Qwen3-TTS GGUF (HQ tier).",
    "Override the Qwen3-TTS mmproj GGUF (HQ tier).",
    "HQ language hint: auto, zh or en.",
    "HQ synthesis timeout in seconds (1-300).",
    "Transcribe a WAV file with the real streaming + second-pass models.",
    "SenseVoice profile directory (omit to skip the second pass).",
    "Print the SenseVoice result without running the streaming pass.",
]


def parse_po(path: Path) -> dict[str, str]:
    """Parse the single-line escaped PO format used by po/*.po."""
    entries: dict[str, str] = {}
    msgid = None
    msgstr = None
    field = None
    counter = 0
    for lineno, raw in enumerate(path.read_text().splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("msgid "):
            if msgid is not None and msgstr is not None and msgid:
                entries[msgid] = msgstr
            msgid = ast.literal_eval(line[len("msgid "):])
            msgstr = None
            field = "id"
        elif line.startswith("msgstr "):
            if msgid is None:
                raise SystemExit(f"{path}:{lineno}: msgstr without msgid")
            msgstr = ast.literal_eval(line[len("msgstr "):])
            field = "str"
        elif line.startswith('"'):
            text = ast.literal_eval(line)
            if field == "id":
                msgid += text
            elif field == "str":
                msgstr += text
            else:
                raise SystemExit(f"{path}:{lineno}: continuation without field")
        else:
            raise SystemExit(f"{path}:{lineno}: unexpected syntax: {line}")
        counter += 1
    if msgid is not None and msgstr is not None:
        if msgstr == "" and msgid != "":
            raise SystemExit(f"{path}: empty msgstr for {msgid!r}")
        if msgid:
            entries[msgid] = msgstr
    return entries


def source_msgids(files: list[Path]) -> set[str]:
    msgids: set[str] = set(DYNAMIC_MSGIDS)
    for path in files:
        text = path.read_text()
        for match in GETTEXT_RE.finditer(text):
            msgids.add(ast.literal_eval('"' + match.group(1) + '"'))
    return msgids


def main() -> int:
    errors: list[str] = []
    potfiles = [
        line.strip()
        for line in (PO_DIR / "POTFILES.in").read_text().splitlines()
        if line.strip() and not line.lstrip().startswith("#")
    ]
    sources = []
    for rel in potfiles:
        path = ROOT / rel
        if not path.is_file():
            errors.append(f"POTFILES.in entry is missing: {rel}")
        else:
            sources.append(path)

    linguas = [
        token
        for line in (PO_DIR / "LINGUAS").read_text().splitlines()
        for token in line.split("#", 1)[0].split()
    ]
    if sorted(linguas) != ["en", "zh_CN"]:
        errors.append(f"po/LINGUAS should list en and zh_CN, got {linguas}")

    catalogs = {}
    for lang in linguas:
        po_path = PO_DIR / f"{lang}.po"
        if not po_path.is_file():
            errors.append(f"missing catalog: {po_path}")
            continue
        catalogs[lang] = parse_po(po_path)
    if not catalogs:
        print("\n".join(errors), file=sys.stderr)
        return 1

    source_ids = source_msgids(sources)
    for lang, entries in catalogs.items():
        for msgid in sorted(source_ids):
            if msgid not in entries:
                errors.append(f"{lang}.po is missing msgid: {msgid!r}")
            elif not entries[msgid].strip():
                errors.append(f"{lang}.po has an empty msgstr for: {msgid!r}")
        for msgid, msgstr in entries.items():
            if not msgid or not msgstr.strip():
                errors.append(f"{lang}.po has an empty msgid/msgstr entry")
            if sorted(PLACEHOLDER_RE.findall(msgid)) != sorted(
                PLACEHOLDER_RE.findall(msgstr)
            ):
                errors.append(
                    f"{lang}.po placeholder mismatch for {msgid!r}: {msgstr!r}"
                )

    if "en" in catalogs and "zh_CN" in catalogs:
        only_en = sorted(set(catalogs["en"]) - set(catalogs["zh_CN"]))
        only_zh = sorted(set(catalogs["zh_CN"]) - set(catalogs["en"]))
        if only_en:
            errors.append(f"zh_CN.po is missing entries from en.po: {only_en[:5]}")
        if only_zh:
            errors.append(f"en.po is missing entries from zh_CN.po: {only_zh[:5]}")
        # zh_CN must actually translate user-facing strings, not copy English
        # catalogs. A few technical ids may legitimately stay identical.
        # Product/command strings stay literal because users copy them or
        # because they are log/protocol markers.
        identity_ok = {
            "Wrone — {status}",
            "wrone config set asr.model_dir {quoted}",
            "wrone config set llm.model {quoted}",
            "wrone config set tts.model_dir {quoted}",
        }
        untranslated = sorted(
            msgid
            for msgid, msgstr in catalogs["zh_CN"].items()
            if msgstr == msgid
            and msgid not in identity_ok
            and not re.fullmatch(r"[A-Za-z0-9_.:/{}-]+", msgid)
        )
        if untranslated:
            errors.append(f"zh_CN.po has untranslated entries: {untranslated[:10]}")

    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print(
        f"i18n check PASS: {len(catalogs)} catalogs, {len(source_ids)} source msgids, "
        f"{len(catalogs.get('zh_CN', {}))} zh_CN entries"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
