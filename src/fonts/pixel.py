"""Makes pixel.ttf, the desktop's own small letters as a font, for the pages that are dressed as programs.
Use:  cargo test font_dots -- --ignored --nocapture | python3 src/fonts/pixel.py src/fonts/pixel.ttf   (needs fonttools)"""
import re, sys
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

D, EM = 100, 900  # a dot, and nine of them
glyphs, widths, cmap = {}, {}, {}


def add(name, cols):
    used = [i for i, c in enumerate(cols) if c]
    cols = cols[used[0]:used[-1] + 1] if used else []
    pen = TTGlyphPen(None)
    for i, col in enumerate(cols):
        j = 0
        while j < 8:  # dots that lie on each other become one
            k = j
            while k < 8 and col >> k & 1: k += 1
            if k > j:
                x0, x1, y1, y0 = i * D, (i + 1) * D, (7 - j) * D, (7 - k) * D
                pen.moveTo((x0, y0)); pen.lineTo((x0, y1)); pen.lineTo((x1, y1)); pen.lineTo((x1, y0)); pen.closePath()
            j = k + 1
    glyphs[name] = pen.glyph(); widths[name] = (max(len(cols), 1) * D + D, 0)


add(".notdef", [0x7F, 0x41, 0x41, 0x7F])
for m in re.finditer(r"dots (\d+) \[([\d, ]+)\]", sys.stdin.read()):
    c, cols = int(m[1]), [int(v) for v in m[2].split(",")]
    if any(cols) and cols != [0x3C, 0x24, 0x24, 0x3C, 0]:
        add(f"u{c:04X}", cols); cmap[c] = f"u{c:04X}"
for c in (0x20, 0xA0):
    add(f"u{c:04X}", []); widths[f"u{c:04X}"] = (4 * D, 0); cmap[c] = f"u{c:04X}"
f = FontBuilder(EM, isTTF=True)
f.setupGlyphOrder(list(glyphs)); f.setupCharacterMap(cmap); f.setupGlyf(glyphs); f.setupHorizontalMetrics(widths)
f.setupHorizontalHeader(ascent=8 * D, descent=-2 * D); f.setupOS2(sTypoAscender=8 * D, sTypoDescender=-2 * D, usWinAscent=8 * D, usWinDescent=2 * D)
f.setupNameTable({"familyName": "PaperDesk Pixel", "styleName": "Regular"}); f.setupPost()
f.save(sys.argv[1])
