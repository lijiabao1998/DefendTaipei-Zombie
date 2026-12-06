#!/usr/bin/env python3
"""Shrink the captured game pictures for the loading screen.

The pictures are frames of the game itself, saved without the HUD by

    DEFEND_TAIPEI_ZOMBIE_QA_BACKDROPS=<folder> defend-taipei-zombie --qa

(see `game/src/qa_backdrops.rs`). This script scales each square capture to
SIZE and reduces it to an adaptive 256-colour palette with dithering, so the
pictures embedded in the APK stay small; they sit under a dark wash, where the
palette does not show.

    python3 tools/make_backdrops.py <folder>   # writes assets/backdrops/<name>.png
"""
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "assets" / "backdrops"
SIZE = 1024
NAMES = ["longshan", "redhouse", "bopiliao", "huaxi", "street-morning", "street-night"]


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    source = Path(sys.argv[1])
    OUT.mkdir(parents=True, exist_ok=True)
    for name in NAMES:
        picture = Image.open(source / f"{name}.png").convert("RGB")
        picture = picture.resize((SIZE, SIZE), Image.Resampling.LANCZOS)
        small = picture.quantize(
            colors=256,
            method=Image.Quantize.MEDIANCUT,
            dither=Image.Dither.FLOYDSTEINBERG,
        )
        path = OUT / f"{name}.png"
        small.save(path, optimize=True)
        print(f"{path.relative_to(ROOT)} {path.stat().st_size // 1024} KiB")


if __name__ == "__main__":
    main()
