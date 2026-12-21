#!/usr/bin/env python3
"""Generate the Chibi Mail logo PNGs (icon set) from the vector design.

Design: a deep-teal rounded tile carrying a warm-paper envelope glyph
(rectangle outline + flap chevron), matching the app's "writing desk"
palette. Rendered at 512 and downscaled for crisp small sizes.
"""
import os

from PIL import Image, ImageDraw

TEAL = (15, 118, 110, 255)    # #0f766e  deep teal ink
PAPER = (253, 251, 247, 255)  # #fdfbf7  warm paper

SIZES = [16, 32, 48, 64, 128, 256, 512]


def draw(size: int) -> Image.Image:
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    s = size
    # rounded tile
    d.rounded_rectangle([0, 0, s - 1, s - 1], radius=round(s * 0.22), fill=TEAL)
    # envelope body
    x0, y0 = round(s * 0.22), round(s * 0.31)
    x1, y1 = round(s * 0.78), round(s * 0.69)
    w = max(2, round(s * 0.055))
    d.rounded_rectangle(
        [x0, y0, x1, y1], radius=round(s * 0.05), outline=PAPER, width=w
    )
    # flap chevron
    cx, cy = s // 2, round(s * 0.53)
    inset = round(s * 0.03)
    d.line(
        [(x0 + inset, y0 + inset), (cx, cy), (x1 - inset, y0 + inset)],
        fill=PAPER,
        width=w,
        joint="curve",
    )
    return img


def main() -> None:
    out = os.path.join(
        os.path.dirname(os.path.abspath(__file__)), "..", "assets", "icons"
    )
    os.makedirs(out, exist_ok=True)
    base = draw(512)
    for s in SIZES:
        im = base if s == 512 else base.resize((s, s), Image.LANCZOS)
        im.save(os.path.join(out, f"chibi-mail-{s}.png"))
    print("wrote", len(SIZES), "icons to", os.path.abspath(out))


if __name__ == "__main__":
    main()
