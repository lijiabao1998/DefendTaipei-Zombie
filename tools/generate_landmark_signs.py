#!/usr/bin/env python3
"""Bake the walk-in landmark sign atlas (Web `src/map/landmarks.ts` `signAtlas`).

1024 x 512, sixteen 256 x 128 cells, read left to right, top to bottom:
cells 0-8 are the nine shop signs of 剝皮寮 (shop names invented or generic, as in
the Web build), cell 9 is 西門紅樓's plaque and cell 10 its cross hall. Each cell is
the Web's sign: a coloured board, a pale inset frame and the name in bold serif.
Text needs a CJK font, so the atlas is rendered once here (Noto Serif CJK TC Bold,
SIL OFL 1.1) and the PNG is embedded in the game binary.

    python3 tools/generate_landmark_signs.py   # writes assets/textures/landmark_signs.png

The Zombie build adds `assets/textures/outbreak_signs.png` (512 wide, two
256 x 128 cells a row): the hand-painted boards, banners and spray marks of the
outbreak, whose texts are `PAINTED` in `game/src/map/landmarks.rs`. They are drawn with the
game's own bundled UI font (`assets/fonts/DefendTaipeiUI.otf`, the Noto Sans CJK
TC subset, SIL OFL 1.1), so rebuild that subset first when a text changes:

    python3 tools/subset_ui_font.py
    python3 tools/generate_landmark_signs.py outbreak   # only outbreak_signs.png
"""
import random
import re
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "assets" / "textures" / "landmark_signs.png"
FONT = "/usr/share/fonts/opentype/noto/NotoSerifCJK-Bold.ttc"

# (text, board, letters): the Web's OLD_SHOPS and the Red House signs
CELLS = [
    ("中藥行", "#3a2a1a", "#f0dcae"),
    ("老旅社", "#1f3a4a", "#f4efe0"),
    ("鹹粥", "#8a2a1a", "#fff3c8"),
    ("柑仔店", "#2f5a3a", "#fff3c8"),
    ("碾米行", "#5a4a2a", "#fff3c8"),
    ("理髮廳", "#2a3f6a", "#ffffff"),
    ("舊書店", "#4a2a4a", "#f0e0c0"),
    ("布行", "#7a3a2a", "#fff3c8"),
    ("雜貨", "#3a4a5a", "#fff3c8"),
    ("紅  樓", "#7a1f14", "#ffe9b0"),
    ("十字樓", "#7a1f14", "#ffe9b0"),
]


def font(size):
    for index in range(0, 10):
        try:
            f = ImageFont.truetype(FONT, size, index=index)
        except OSError:
            break
        if "TC" in " ".join(f.getname()):
            return f
    return ImageFont.truetype(FONT, size)


# Each painted cell: the surface, the paint and how it looks (cloth, plywood,
# cardboard, paper), in the order of `PAINTED`.
SURFACES = [
    ("#ebe5d4", "#a3241a", "cloth"),
    ("#b89a6a", "#9a1e12", "plywood"),
    ("#b08a5a", "#1c1a18", "cardboard"),
    ("#f1eee5", "#1c1a18", "paper"),
    # 華西街
    ("#e9e2cf", "#a3241a", "cloth"),
    ("#b08a5a", "#1c1a18", "cardboard"),
    ("#5a5f63", "#c42a1c", "shutter"),
    ("#f1eee5", "#1c1a18", "paper"),
]


def painted_texts():
    src = (ROOT / "game" / "src" / "map" / "landmarks.rs").read_text(encoding="utf-8")
    body = re.search(r"pub const PAINTED: \[&str; \d+\] = \[(.*?)\];", src, re.S).group(1)
    # Rust's "\n" (a line break on a banner) stays a line break here
    return [t.replace("\\n", "\n") for t in re.findall(r'"((?:[^"\\]|\\.)*)"', body)]


def outbreak():
    out = ROOT / "assets" / "textures" / "outbreak_signs.png"
    ui = str(ROOT / "assets" / "fonts" / "DefendTaipeiUI.otf")
    texts = painted_texts()
    assert len(texts) == len(SURFACES), texts
    rng = random.Random(20261204)
    rows = (len(texts) + 1) // 2
    img = Image.new("RGBA", (512, 128 * rows), (0, 0, 0, 255))
    draw = ImageDraw.Draw(img)
    for i, (text, (surface, paint, kind)) in enumerate(zip(texts, SURFACES)):
        x, y = (i % 2) * 256, (i // 2) * 128
        draw.rectangle([x, y, x + 255, y + 127], fill=surface)
        # the surface's own marks: folds in cloth, grain in plywood, a seam in cardboard
        for _ in range(40):
            if kind == "cloth":
                u = x + rng.randrange(254)
                draw.rectangle([u, y, u + 1, y + 127], fill=(214, 206, 186))
            elif kind == "plywood":
                v = y + rng.randrange(128)
                draw.line([x, v, x + 255, v + rng.randrange(-3, 4)], fill=(160, 130, 88), width=rng.randrange(1, 3))
            elif kind == "cardboard":
                v = y + rng.randrange(128)
                draw.line([x, v, x + 255, v], fill=(168, 128, 82), width=1)
        if kind == "shutter":
            # the slats of a rolling shutter, and grime
            for v in range(y + 6, y + 128, 11):
                draw.line([x, v, x + 255, v], fill=(70, 75, 79), width=2)
                draw.line([x, v + 2, x + 255, v + 2], fill=(112, 118, 122), width=1)
            for _ in range(30):
                u, v = x + rng.randrange(250), y + rng.randrange(120)
                draw.rectangle([u, v, u + rng.randrange(2, 9), v + rng.randrange(1, 4)], fill=(64, 60, 54))
        if kind == "cardboard":
            draw.line([x, y + 64, x + 255, y + 64], fill=(140, 104, 64), width=3)
        lines = text.split("\n")
        size = 58 if len(lines) == 1 else 46
        f = ImageFont.truetype(ui, size)
        while max(draw.textlength(t, font=f) for t in lines) > 228 and size > 20:
            size -= 2
            f = ImageFont.truetype(ui, size)
        step = size + 8
        top = y + 64 - step * (len(lines) - 1) / 2
        for k, t in enumerate(lines):
            cy = top + k * step
            # painted by hand: heavy strokes, a little crooked
            draw.text((x + 128 + rng.randrange(-3, 4), cy), t, font=f, fill=paint, anchor="mm",
                      stroke_width=2, stroke_fill=paint)
        if kind in ("plywood", "shutter"):
            # paint that ran
            for _ in range(5):
                u = x + 40 + rng.randrange(176)
                v = y + 78 + rng.randrange(10)
                draw.rectangle([u, v, u + 2, v + rng.randrange(8, 22)], fill=paint)
    img.save(out, optimize=True)
    print(f"wrote {out} ({out.stat().st_size} bytes)")


def main():
    if sys.argv[1:] == ["outbreak"]:
        outbreak()
        return
    img = Image.new("RGBA", (1024, 512), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    for i, (text, board, letters) in enumerate(CELLS):
        x, y = (i % 4) * 256, (i // 4) * 128
        draw.rectangle([x, y, x + 255, y + 127], fill=board)
        draw.rectangle([x + 5, y + 5, x + 250, y + 122], outline=(255, 240, 200, 140), width=4)
        size = 66
        f = font(size)
        # shrink to the Web's 232 px max width
        while draw.textlength(text, font=f) > 232 and size > 20:
            size -= 2
            f = font(size)
        draw.text((x + 128, y + 68), text, font=f, fill=letters, anchor="mm")
    OUT.parent.mkdir(parents=True, exist_ok=True)
    img.save(OUT, optimize=True)
    print(f"wrote {OUT} ({OUT.stat().st_size} bytes)")
    outbreak()


if __name__ == "__main__":
    main()
