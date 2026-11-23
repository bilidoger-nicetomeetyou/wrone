#!/usr/bin/env python3
"""W-009: batch CER/RTF evaluation for the shipped Wrone ASR pipeline.

The W-009 card originally named a `wrone-cli bench asr --manifest` entry
point. That batch mode was never implemented; this harness drives the shipped
`wrone transcribe` command once per clip, then computes CER (Chinese
characters + English words), streaming RTF, second-pass latency and peak RSS.
It refuses to report PASS unless the 20-clip language mix is present and the
second pass is not worse than streaming in aggregate.

Run `--selftest` for the Levenshtein/tokenizer/path checks; those do not need
a model or a binary.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import time
import tomllib
import unicodedata
from pathlib import Path

ANSI = re.compile(r"\x1b\[[0-9;]*m")
HAN = re.compile(r"[\u3400-\u4dbf\u4e00-\u9fff]")
STREAMING = re.compile(
    r'streaming: "(.*)" \(audio (\d+) ms, partials (\d+), decode (\d+) ms, rtf ([0-9.]+)\)'
)
SECOND = re.compile(r'second-pass: "(.*)" \((\d+) ms\)')
RSS = re.compile(r"peak_rss_kb: (\d+)")


def normalize(text: str) -> str:
    """Normalize for CER without hiding real recognition errors.

    - NFKC + lower case + strip punctuation.
    - A run of one-letter words is treated as a spelled acronym
      ("i s m" -> "ism", "u g" -> "ug"). This matches the ASCEND annotation
      style and avoids counting each letter as a separate reference word.
    - Han characters stay separate; Latin/digit runs are one token.
    """
    text = unicodedata.normalize("NFKC", text).lower()
    text = text.replace("’", "'").replace("‘", "'")

    def merge_acronym(match: re.Match[str]) -> str:
        return re.sub(r"\s+", "", match.group(0))

    text = re.sub(r"(?<![a-z])(?:[a-z] ){1,}[a-z](?![a-z])", merge_acronym, text)

    kept: list[str] = []
    for char in text:
        if HAN.match(char):
            kept.append(f" {char} ")
        elif char.isascii() and (char.isalnum() or char == "'"):
            kept.append(char)
        else:
            kept.append(" ")
    return " ".join("".join(kept).split())


def tokenize(text: str) -> list[str]:
    text = normalize(text)
    tokens: list[str] = []
    index = 0
    while index < len(text):
        char = text[index]
        if HAN.match(char):
            tokens.append(char)
            index += 1
        elif char.isascii() and (char.isalnum() or char == "'"):
            end = index
            while (
                end < len(text)
                and text[end].isascii()
                and (text[end].isalnum() or text[end] == "'")
            ):
                end += 1
            tokens.append(text[index:end].replace("'", ""))
            index = end
        else:
            index += 1
    return tokens


def levenshtein(reference: list[str], hypothesis: list[str]) -> int:
    """Unit-cost insert/delete/substitute edit distance."""
    if len(reference) < len(hypothesis):
        reference, hypothesis = hypothesis, reference
    previous = list(range(len(hypothesis) + 1))
    for row, ref_token in enumerate(reference, start=1):
        current = [row] + [0] * len(hypothesis)
        for column, hyp_token in enumerate(hypothesis, start=1):
            current[column] = min(
                previous[column] + 1,
                current[column - 1] + 1,
                previous[column - 1] + (ref_token != hyp_token),
            )
        previous = current
    return previous[-1]


def resolve_wav(base: Path, relative: str) -> Path:
    if os.path.isabs(relative):
        raise ValueError(f"manifest wav path must be relative: {relative}")
    candidate = (base / relative).resolve()
    if base != candidate and base not in candidate.parents:
        raise ValueError(f"manifest wav path escapes the corpus directory: {relative}")
    return candidate


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def parse_output(output: str) -> dict:
    output = ANSI.sub("", output)
    streaming = STREAMING.search(output)
    second = SECOND.search(output)
    rss = RSS.search(output)
    if not streaming or not second or not rss:
        raise RuntimeError("transcribe output is missing streaming/second-pass/RSS fields")
    return {
        "streaming_text": streaming.group(1),
        "audio_ms": int(streaming.group(2)),
        "partials": int(streaming.group(3)),
        "decode_ms": int(streaming.group(4)),
        "rtf": float(streaming.group(5)),
        "second_pass_text": second.group(1),
        "second_pass_ms": int(second.group(2)),
        "peak_rss_kb": int(rss.group(1)),
    }


def load_manifest(path: Path) -> tuple[dict, list[dict]]:
    with path.open("rb") as handle:
        document = tomllib.load(handle)
    if document.get("schema") != "wrone.asr-corpus.v1":
        raise ValueError("unsupported corpus manifest schema")
    clips = document.get("clips")
    if not isinstance(clips, list):
        raise ValueError("manifest has no [[clips]] entries")
    base = path.parent.resolve()
    seen: set[str] = set()
    for clip in clips:
        for key in ("id", "wav", "reference", "language"):
            if not clip.get(key):
                raise ValueError(f"clip is missing {key}: {clip!r}")
        if clip["id"] in seen:
            raise ValueError(f"duplicate clip id: {clip['id']}")
        seen.add(clip["id"])
        if clip["language"] not in {"zh", "en", "mixed"}:
            raise ValueError(f"unsupported language {clip['language']!r}")
        wav = resolve_wav(base, str(clip["wav"]))
        if not wav.is_file():
            raise ValueError(f"missing wav: {wav}")
        if clip.get("sha256"):
            actual = sha256_file(wav)
            if actual != clip["sha256"]:
                raise ValueError(f"sha256 mismatch for {clip['id']}: {actual}")
            clip["sha256"] = actual
        clip["_path"] = str(wav)
    counts = {language: 0 for language in ("zh", "en", "mixed")}
    for clip in clips:
        counts[clip["language"]] += 1
    if len(clips) < 20 or counts["zh"] < 10 or counts["en"] < 5 or counts["mixed"] < 5:
        raise ValueError(f"corpus does not meet 10 zh / 5 en / 5 mixed: {counts}")
    return document, clips


def aggregate(rows: list[dict]) -> dict:
    reference_tokens = sum(len(row["reference_tokens"]) for row in rows)
    streaming_edits = sum(row["streaming_edits"] for row in rows)
    second_edits = sum(row["second_pass_edits"] for row in rows)
    rtfs = [row["rtf"] for row in rows]
    seconds = [row["second_pass_ms"] for row in rows]
    return {
        "clips": len(rows),
        "reference_tokens": reference_tokens,
        "streaming": {
            "edits": streaming_edits,
            "cer": streaming_edits / reference_tokens,
        },
        "second_pass": {
            "edits": second_edits,
            "cer": second_edits / reference_tokens,
        },
        "rtf_mean": sum(rtfs) / len(rtfs),
        "rtf_max": max(rtfs),
        "second_pass_ms_mean": sum(seconds) / len(seconds),
        "second_pass_ms_max": max(seconds),
        "peak_rss_mb": max(row["peak_rss_kb"] for row in rows) / 1024.0,
    }


def write_markdown(path: Path, document: dict, clips: list[dict], metrics: dict) -> None:
    speakers = sorted({tag for clip in clips for tag in clip.get("tags", []) if tag.startswith("speaker-")})
    lines = [
        "# W-009 ASR CER / RTF report",
        "",
        f"- Status: **{document['status'].upper()}**",
        f"- Clips: {document['sentences']} "
        f"({document['languages']['zh']} zh, {document['languages']['en']} en, "
        f"{document['languages']['mixed']} mixed) from {len(speakers)} speakers",
        f"- Corpus: {document['corpus']['source']}",
        f"- License: {document['corpus']['license']}",
        f"- Engine: {document['engine']['version']} (`{document['engine']['binary_sha256'][:12]}`)",
        "",
        "## Aggregate",
        "",
        "| Set | Clips | Ref tokens | Streaming CER | Second-pass CER | RTF mean | RTF max | Second pass mean | Peak RSS |",
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for name in ("all", "zh", "en", "mixed"):
        metric = metrics[name]
        lines.append(
            f"| {name} | {metric['clips']} | {metric['reference_tokens']} | "
            f"{metric['streaming']['cer']:.2%} ({metric['streaming']['edits']}/{metric['reference_tokens']}) | "
            f"{metric['second_pass']['cer']:.2%} ({metric['second_pass']['edits']}/{metric['reference_tokens']}) | "
            f"{metric['rtf_mean']:.3f} | {metric['rtf_max']:.3f} | "
            f"{metric['second_pass_ms_mean']:.0f} ms | {metric['peak_rss_mb']:.0f} MiB |"
        )
    lines += [
        "",
        "CER is unit-cost Levenshtein on Chinese characters and English words: "
        "NFKC, lower case, punctuation removed, one-letter runs merged as spelled "
        "acronyms, Han characters kept separate. RTF is streaming decode time / "
        "audio duration from `wrone transcribe`; RSS is the maximum reported "
        "`peak_rss_kb`.",
        "",
        "## Per clip",
        "",
        "| id | lang | duration | streaming CER | second-pass CER | second pass |",
        "|---|---|---:|---:|---:|---:|",
    ]
    for clip in clips:
        lines.append(
            f"| {clip['id']} | {clip['language']} | {clip['duration_s']:.2f}s | "
            f"{clip['streaming_cer']:.2%} | {clip['second_pass_cer']:.2%} | "
            f"{clip['second_pass_ms']} ms |"
        )
    lines += [
        "",
        "## Disclosure",
        "",
        "ASCEND is spontaneous Hong Kong bilingual conversation, not a "
        "representative sample of all Mandarin/English speakers. The 20 "
        "utterances come from 5 speakers (4 clips each) in the test and "
        "validation splits: 10 Chinese-only, 5 English-only and 5 labelled "
        "mixed, so these numbers describe this corpus, not a global accuracy "
        "claim. The English subset is only 49 reference tokens: a single word "
        "error moves its CER by about 2 percentage points, so 5 clips are a "
        "smoke bound, not a stable English estimate. "
        "The corpus is CC-BY-SA-4.0; the audio under `corpus/` is attributed "
        "in `corpus/LICENSE-ASCEND.md` and is not covered by the Wrone code "
        "license.",
        "",
    ]
    path.write_text("\n".join(lines), encoding="utf-8")


def selftest() -> int:
    assert levenshtein(list("abc"), list("abc")) == 0
    assert levenshtein(list("abc"), list("axc")) == 1  # substitution
    assert levenshtein(list("abc"), list("ab")) == 1  # deletion
    assert levenshtein(list("ab"), list("abc")) == 1  # insertion
    assert tokenize("你好hello世界") == ["你", "好", "hello", "世", "界"]
    assert tokenize("i s m information systems") == ["ism", "information", "systems"]
    assert tokenize("what's up") == ["whats", "up"]
    assert tokenize("你 好，world!") == ["你", "好", "world"]
    try:
        resolve_wav(Path("/tmp/wrone-cer-base"), "../escape.wav")
    except ValueError:
        pass
    else:
        raise AssertionError("path traversal was not rejected")
    print("selftest: PASS (Levenshtein insert/delete/substitute, tokenizer, path traversal)")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--selftest", action="store_true")
    parser.add_argument("--manifest", type=Path)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--model-dir", type=Path)
    parser.add_argument("--final-dir", type=Path)
    parser.add_argument("--out-json", type=Path)
    parser.add_argument("--out-md", type=Path)
    parser.add_argument("--out-jsonl", type=Path)
    args = parser.parse_args()

    if args.selftest:
        return selftest()
    if not all((args.manifest, args.binary, args.model_dir, args.final_dir, args.out_json)):
        parser.error("--manifest, --binary, --model-dir, --final-dir and --out-json are required")
    if not args.binary.is_file():
        parser.error(f"binary not found: {args.binary}")
    if not args.model_dir.is_dir():
        parser.error(f"streaming model directory not found: {args.model_dir}")
    if not args.final_dir.is_dir():
        parser.error(f"second-pass model directory not found: {args.final_dir}")

    manifest, clips = load_manifest(args.manifest)
    binary_sha = sha256_file(args.binary)
    version = subprocess.run(
        [str(args.binary), "--version"], capture_output=True, text=True, check=True
    ).stdout.strip()
    rows: list[dict] = []
    failures: list[str] = []

    for index, clip in enumerate(clips, start=1):
        command = [
            str(args.binary),
            "transcribe",
            "--wav",
            clip["_path"],
            "--model-dir",
            str(args.model_dir),
            "--final-dir",
            str(args.final_dir),
        ]
        started = time.time()
        print(f"[{index:02d}/{len(clips)}] {clip['id']} ({clip['language']})", file=sys.stderr)
        try:
            completed = subprocess.run(
                command, capture_output=True, text=True, timeout=180, check=False
            )
        except subprocess.TimeoutExpired:
            failures.append(f"{clip['id']}: transcribe timed out")
            continue
        output = completed.stdout + "\n" + completed.stderr
        if completed.returncode != 0:
            failures.append(f"{clip['id']}: transcribe exited {completed.returncode}")
            continue
        parsed = parse_output(output)
        reference_tokens = tokenize(clip["reference"])
        streaming_tokens = tokenize(parsed["streaming_text"])
        second_tokens = tokenize(parsed["second_pass_text"])
        if not reference_tokens:
            failures.append(f"{clip['id']}: reference tokenizes to zero tokens")
            continue
        streaming_edits = levenshtein(streaming_tokens, reference_tokens)
        second_edits = levenshtein(second_tokens, reference_tokens)
        rows.append(
            {
                **parsed,
                "id": clip["id"],
                "language": clip["language"],
                "duration_s": float(clip.get("duration_s", parsed["audio_ms"] / 1000.0)),
                "reference": clip["reference"],
                "reference_tokens": reference_tokens,
                "streaming_tokens": streaming_tokens,
                "second_pass_tokens": second_tokens,
                "streaming_edits": streaming_edits,
                "second_pass_edits": second_edits,
                "streaming_cer": streaming_edits / len(reference_tokens),
                "second_pass_cer": second_edits / len(reference_tokens),
                "wall_s": round(time.time() - started, 3),
                "sha256": clip.get("sha256", ""),
                "tags": clip.get("tags", []),
            }
        )

    if failures:
        for failure in failures:
            print(f"FAIL: {failure}", file=sys.stderr)
        return 1

    metrics = {"all": aggregate(rows)}
    for language in ("zh", "en", "mixed"):
        metrics[language] = aggregate([row for row in rows if row["language"] == language])

    gate_pass = (
        len(rows) == len(clips)
        and len(rows) >= 20
        and metrics["all"]["second_pass"]["cer"] <= metrics["all"]["streaming"]["cer"]
    )
    document = {
        "schema": "wrone.cer.v1",
        "status": "pass" if gate_pass else "fail",
        "sentences": len(rows),
        "languages": {
            language: sum(1 for row in rows if row["language"] == language)
            for language in ("zh", "en", "mixed")
        },
        "corpus": {
            "source": manifest.get("source", ""),
            "source_url": manifest.get("source_url", ""),
            "source_parquet_sha256": manifest.get("source_parquet_sha256", ""),
            "license": manifest.get("license", ""),
            "manifest": str(args.manifest),
        },
        "engine": {
            "version": version,
            "binary": str(args.binary),
            "binary_sha256": binary_sha,
            "streaming_model_dir": str(args.model_dir),
            "second_pass_model_dir": str(args.final_dir),
        },
        "normalization": (
            "NFKC, lower case, punctuation removed, one-letter runs merged as "
            "spelled acronyms, Han characters separate, English words separate"
        ),
        "metrics": metrics,
        "clips": rows,
    }
    args.out_json.write_text(json.dumps(document, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    if args.out_md:
        write_markdown(args.out_md, document, rows, metrics)
    if args.out_jsonl:
        with args.out_jsonl.open("w", encoding="utf-8") as handle:
            for row in rows:
                handle.write(json.dumps(row, ensure_ascii=False) + "\n")
    print(
        f"RESULT {document['status'].upper()} sentences={document['sentences']} "
        f"streaming_cer={metrics['all']['streaming']['cer']:.4f} "
        f"second_pass_cer={metrics['all']['second_pass']['cer']:.4f} "
        f"rtf_mean={metrics['all']['rtf_mean']:.4f} "
        f"peak_rss_mb={metrics['all']['peak_rss_mb']:.1f}",
        file=sys.stderr,
    )
    return 0 if gate_pass else 1


if __name__ == "__main__":
    raise SystemExit(main())
