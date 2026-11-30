#!/usr/bin/env python3
"""Render only the Wave 3 infected clips and refresh their manifest entries.

`generate_audio.py` renders every clip (and needs the pinned Web recordings);
this helper re-renders just the outbreak voices with the same synthesis and
encoder, leaving every other committed clip byte-identical.

    python3 tools/generate_outbreak_audio.py
"""

from __future__ import annotations

import hashlib
import json
import subprocess
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import generate_audio as ga  # noqa: E402

CLIPS = [
    ("groan.ogg", lambda: ga.groan(0), "32k", "Infected groan"),
    ("groan2.ogg", lambda: ga.groan(1), "32k", "Infected groan 2"),
    ("scream.ogg", ga.scream, "32k", "Infected scream"),
]


def main() -> None:
    manifest_path = ga.OUT / "manifest.json"
    manifest = json.loads(manifest_path.read_text())
    entries = {entry["path"]: entry for entry in manifest["clips"]}
    for name, render, bitrate, title in CLIPS:
        path = ga.OUT / name
        ga.write_ogg(path, render(), bitrate, title)
        decoded = subprocess.run(
            ["ffmpeg", "-v", "error", "-i", str(path), "-f", "f32le", "-ac", "1", "-ar", str(ga.SR), "pipe:1"],
            capture_output=True,
            check=True,
        )
        pcm = np.frombuffer(decoded.stdout, dtype=np.float32)
        if len(pcm) == 0 or not np.isfinite(pcm).all() or np.max(np.abs(pcm)) < 0.001:
            raise RuntimeError(f"Invalid/silent decoded clip: {name}")
        entries["audio/" + name] = {
            "path": "audio/" + name,
            "duration": len(pcm) / ga.SR,
            "bytes": path.stat().st_size,
            "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
            "sample_rate": ga.SR,
            "channels": 1,
            "decoded_peak": float(np.max(np.abs(pcm))),
            "decoded_rms": float(np.sqrt(np.mean(pcm**2))),
            "license": "CC0-1.0",
            "source": "tools/generate_audio.py",
        }
        print(f"{name} {path.stat().st_size} bytes")
    manifest["clips"] = [entries[key] for key in sorted(entries)]
    manifest_path.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n")
    total = sum(entry["bytes"] for entry in manifest["clips"])
    if total > 5 * 1024 * 1024:
        raise RuntimeError(f"audio {total} bytes exceeds 5 MB")
    print(f"total_bytes {total} files {len(manifest['clips'])}")


if __name__ == "__main__":
    main()
