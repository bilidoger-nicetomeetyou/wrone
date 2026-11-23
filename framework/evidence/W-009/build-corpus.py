#!/usr/bin/env python3
"""Rebuild the W-009 ASCEND corpus from pinned parquet shards.

The 20-clip selection is fixed in `SELECTION` so the corpus is reproducible:
download the two pinned parquet files, run this script, and the resulting WAV
bytes and manifest must match what is committed. The script needs `pyarrow`;
it is not part of the product build and is never run by default CI.

Selection design: 10 Chinese, 5 English, 5 mixed, covering all five speakers
available in the test+validation splits (2 utterances per speaker in each
Chinese pair, 1 per speaker for English and mixed). Clips are 2.2-6.5 s,
contain no `[UNK]`, and have at least six non-space reference characters.
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import wave
from collections import Counter
from pathlib import Path

import pyarrow.parquet as pq

TEST_SHA256 = "a4c81d2b5ed6124f052089a695972808c16e0ce0c365ec9773c5d1a8fcf043a7"
VALIDATION_SHA256 = "3bdec53d2abfd3dd4f0d86a6df4e27e60f20660edc9b66055ae0ef8ec05cf7e2"

SELECTION = {
    "zh": [
        ("test", "00007", 17),
        ("test", "00152", 17),
        ("test", "00210", 3),
        ("test", "00223", 3),
        ("validation", "00361", 7),
        ("validation", "00362", 7),
        ("validation", "00113", 12),
        ("validation", "00116", 12),
        ("validation", "00042", 20),
        ("validation", "00253", 20),
    ],
    "en": [
        ("test", "00318", 3),
        ("validation", "00357", 7),
        ("validation", "00097", 12),
        ("test", "00039", 17),
        ("validation", "00017", 20),
    ],
    "mixed": [
        ("test", "00215", 3),
        ("validation", "00378", 7),
        ("validation", "00134", 12),
        ("test", "00009", 17),
        ("validation", "00004", 20),
    ],
}


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def load_split(path: Path, expected_sha256: str) -> dict[str, dict]:
    actual = sha256_file(path)
    if actual != expected_sha256:
        raise SystemExit(f"{path}: sha256 {actual} != pinned {expected_sha256}")
    return {row["id"]: row for row in pq.read_table(path).to_pylist()}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--test-parquet", type=Path, required=True)
    parser.add_argument("--validation-parquet", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    args = parser.parse_args()

    splits = {
        "test": load_split(args.test_parquet, TEST_SHA256),
        "validation": load_split(args.validation_parquet, VALIDATION_SHA256),
    }

    corpus = args.out_dir / "corpus"
    corpus.mkdir(parents=True, exist_ok=True)
    for stale in corpus.glob("*.wav"):
        stale.unlink()

    clips: list[dict] = []
    speakers: Counter[int] = Counter()
    for language, entries in SELECTION.items():
        for split, row_id, speaker in entries:
            row = splits[split][row_id]
            assert row["language"] == language, (split, row_id, row["language"])
            assert row["original_speaker_id"] == speaker, (split, row_id, row["original_speaker_id"])
            assert "[UNK]" not in row["transcription"], (split, row_id)
            data = row["audio"]["bytes"]
            assert data[:4] == b"RIFF", (split, row_id, data[:4])
            with wave.open(io.BytesIO(data), "rb") as handle:
                duration = handle.getnframes() / handle.getframerate()
                assert handle.getnchannels() == 1 and handle.getframerate() == 16000
            assert abs(duration - row["duration"]) < 0.01, (split, row_id, duration, row["duration"])
            clip_id = f"ascend-{split[:2]}-{row_id}"
            target = corpus / f"{clip_id}.wav"
            target.write_bytes(data)
            speakers[speaker] += 1
            clips.append(
                {
                    "id": clip_id,
                    "wav": f"corpus/{clip_id}.wav",
                    "sha256": hashlib.sha256(data).hexdigest(),
                    "reference": row["transcription"],
                    "language": language,
                    "duration_s": round(duration, 3),
                    "tags": ["ascend", split, f"speaker-{speaker}", row["topic"]],
                }
            )

    counts = Counter(clip["language"] for clip in clips)
    assert len(clips) == 20 and counts == {"zh": 10, "en": 5, "mixed": 5}, counts
    assert len(speakers) == 5, speakers

    lines = [
        'schema = "wrone.asr-corpus.v1"',
        'name = "ASCEND test+validation, 20 clips, 5 speakers"',
        'source = "ASCEND: A Spontaneous Chinese-English Dataset for Code-switching in Multi-turn Conversation (Lovenia et al., LREC 2022)"',
        'source_url = "https://hf-mirror.com/datasets/CAiRE/ASCEND"',
        'source_splits = "test+validation"',
        f'source_parquet_sha256 = "test:{TEST_SHA256};validation:{VALIDATION_SHA256}"',
        'license = "CC-BY-SA-4.0"',
        'license_file = "corpus/LICENSE-ASCEND.md"',
        "",
    ]
    for clip in clips:
        lines += [
            "[[clips]]",
            f'id = {json.dumps(clip["id"])}',
            f'wav = {json.dumps(clip["wav"])}',
            f'sha256 = {json.dumps(clip["sha256"])}',
            f'reference = {json.dumps(clip["reference"], ensure_ascii=False)}',
            f'language = {json.dumps(clip["language"])}',
            f'duration_s = {clip["duration_s"]}',
            f'tags = {json.dumps(clip["tags"], ensure_ascii=False)}',
            "",
        ]
    (args.out_dir / "corpus-manifest.toml").write_text("\n".join(lines), encoding="utf-8")

    print(f"clips: {len(clips)} {dict(counts)}")
    print(f"speakers: {dict(sorted(speakers.items()))}")
    for clip in clips:
        print(f"{clip['id']} {clip['language']:5s} {clip['duration_s']:.2f}s {clip['reference']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
