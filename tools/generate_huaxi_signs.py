#!/usr/bin/env python3
"""Bake the 華西街觀光夜市 sign atlas (Web `src/map/huaxi.ts` `signAtlas`).

1024 x 512. The top half holds sixteen 256 x 64 stall boards (left to right, top
to bottom, in the order of `STALLS` in `game/src/map/huaxi.rs`): a coloured board
with a light band, a pale frame and the name in bold sans-serif. The bottom half
is the gate plaque: red to dark red, a gold frame and 華西街觀光夜市 in gold.
Text needs a CJK font, so the atlas is rendered once here (Noto Sans CJK TC Bold,
SIL OFL 1.1) and the PNG is embedded in the game binary.

    python3 tools/generate_huaxi_signs.py   # writes assets/textures/huaxi_signs.png
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "assets" / "textures" / "huaxi_signs.png"
FONT = "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc"

STALLS = [
    ("海產", "#0f5f8a"), ("當歸鴨", "#7a2a12"), ("鱔魚麵", "#b33a14"), ("魯肉飯", "#8a4a12"),
    ("米粉湯", "#c8141a"), ("麵線", "#a8551a"), ("肉粥", "#1f6f5a"), ("蜜餞", "#c2337a"),
    ("青草茶", "#2c7a3a"), ("藥燉排骨", "#5a2f14"), ("甜不辣", "#c88a12"), ("足底按摩", "#3a3f8a"),
    ("腳底按摩", "#5a2f7a"), ("古早味", "#8a1f1f"), ("水果", "#d0641a"), ("金飾", "#a8831a"),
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


def fitted(draw, text, size, width):
    f = font(size)
    while draw.textlength(text, font=f) > width and size > 12:
        size -= 2
        f = font(size)
    return f


def main():
    img = Image.new("RGBA", (1024, 512), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img, "RGBA")
    for i, (text, board) in enumerate(STALLS):
        x, y = (i % 4) * 256, (i // 4) * 64
        draw.rectangle([x, y, x + 255, y + 63], fill=board)
        draw.rectangle([x, y, x + 255, y + 9], fill=(255, 255, 255, 36))
        draw.rectangle([x + 3, y + 3, x + 252, y + 60], outline=(255, 235, 170, 191), width=3)
        draw.text((x + 128, y + 33), text, font=fitted(draw, text, 42, 236), fill="#fff6d8", anchor="mm")
    # the gate plaque: a vertical red gradient across the lower half
    for row in range(256):
        t = row / 255
        c = tuple(round(a + (b - a) * t) for a, b in zip((0xD8, 0x2A, 0x1C), (0xA0, 0x18, 0x10)))
        draw.line([(0, 256 + row), (1023, 256 + row)], fill=c + (255,))
    draw.rectangle([12, 268, 1012, 500], outline="#f2cf5a", width=14)
    text = "華西街觀光夜市"
    draw.text((512, 386), text, font=fitted(draw, text, 120, 960), fill="#ffe36a", anchor="mm")
    OUT.parent.mkdir(parents=True, exist_ok=True)
    img.save(OUT, optimize=True)
    print(f"wrote {OUT} ({OUT.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
