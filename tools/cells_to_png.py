#!/usr/bin/env python3
"""Turn a cell dump from the gallery (`p`, or `cargo test snapshots -- --ignored`) into a PNG.

Each cell becomes a 10x20 block. Block elements (U+2580-259F) are drawn as exact shapes so
half-block pixel art looks as it does in a terminal; other glyphs come from a monospace font.
Usage: cells_to_png.py FILE.cells [...]   (writes FILE.png beside each)
"""
import sys
from PIL import Image, ImageDraw, ImageFont

CW, CH = 10, 20
FONTS = ["/usr/share/fonts/TTF/DejaVuSansMono.ttf", "/usr/share/fonts/TTF/Hack-Regular.ttf"]
BOLD = ["/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf", "/usr/share/fonts/TTF/Hack-Bold.ttf"]


def font(paths):
    for path in paths:
        try:
            return ImageFont.truetype(path, 16)
        except OSError:
            pass
    return ImageFont.load_default()


REGULAR, STRONG = font(FONTS), font(BOLD)


def block_rects(ch):
    """Rectangles (x0, y0, x1, y1) in eighths of a cell for a block element, or None."""
    o = ord(ch)
    if o == 0x2580:
        return [(0, 0, 8, 4)]
    if 0x2581 <= o <= 0x2588:  # lower 1/8 .. full
        n = o - 0x2580
        return [(0, 8 - n, 8, 8)]
    if 0x2589 <= o <= 0x258F:  # left 7/8 .. 1/8
        n = 8 - (o - 0x2588)
        return [(0, 0, n, 8)]
    if o == 0x2590:
        return [(4, 0, 8, 8)]
    if o == 0x2594:
        return [(0, 0, 8, 1)]
    if o == 0x2595:
        return [(7, 0, 8, 8)]
    quads = {  # upper-left, upper-right, lower-left, lower-right
        0x2596: "0010", 0x2597: "0001", 0x2598: "1000", 0x2599: "1011", 0x259A: "1001",
        0x259B: "1110", 0x259C: "1101", 0x259D: "0100", 0x259E: "0110", 0x259F: "0111",
    }
    if o in quads:
        boxes = [(0, 0, 4, 4), (4, 0, 8, 4), (0, 4, 4, 8), (4, 4, 8, 8)]
        return [b for b, on in zip(boxes, quads[o]) if on == "1"]
    return None


def render(path):
    with open(path, encoding="utf-8") as f:
        lines = f.read().split("\n")
    cols, rows = map(int, lines[0].split())
    img = Image.new("RGB", (cols * CW, rows * CH))
    draw = ImageDraw.Draw(img)
    for i in range(cols * rows):
        fg, bg, flags, sym = lines[1 + i].split(" ", 3)
        fg, bg = "#" + fg, "#" + bg
        x, y = (i % cols) * CW, (i // cols) * CH
        draw.rectangle([x, y, x + CW - 1, y + CH - 1], fill=bg)
        if not sym or sym == " ":
            continue
        rects = block_rects(sym[0]) if len(sym) == 1 else None
        if rects is not None:
            for (a, b, c, d) in rects:
                draw.rectangle([x + a * CW // 8, y + b * CH // 8, x + c * CW // 8 - 1, y + d * CH // 8 - 1], fill=fg)
        else:
            draw.text((x, y + 1), sym, fill=fg, font=STRONG if flags == "b" else REGULAR)
    out = path.rsplit(".", 1)[0] + ".png"
    img.save(out)
    print(out)


for p in sys.argv[1:]:
    render(p)
