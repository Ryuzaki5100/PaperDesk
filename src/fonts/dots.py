"""Makes dots.bin: letters for web pages that lie exactly on the dots of the screen, one font for each height, so that
nothing has to be smoothed. They are DejaVu Sans Condensed and Mono (see DEJAVU.txt), drawn in black and white.
Use:  python3 src/fonts/dots.py <folder with the DejaVu fonts> src/fonts/dots.bin   (needs pillow, fonttools, brotli)"""
import io, struct, sys
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from PIL import Image, ImageDraw, ImageFont

D = 64  # a dot
SIGNS = [*range(0x20, 0x7F), *range(0xA0, 0x180), 0x218, 0x219, 0x21A, 0x21B, *range(0x2010, 0x2016), *range(0x2018, 0x201F), 0x2020, 0x2021, 0x2022, 0x2026, 0x2030,
         0x2032, 0x2033, 0x2039, 0x203A, 0x20AC, 0x20B9, 0x2122, *range(0x2190, 0x2194), 0x21B3, 0x2212, 0x2260, 0x2264, 0x2265, 0x25B2, 0x25B6, 0x25BC, 0x25CF, 0x2713, 0x2717]


def font(path, px):
    face = ImageFont.truetype(path, px)
    up, down = face.getmetrics()
    glyphs, widths, cmap = {}, {}, {}
    for c in [None, *SIGNS]:
        name = f"u{c:04X}" if c else ".notdef"
        t = chr(c) if c else "\uFFFF"
        wide = max(round(face.getlength(t)), 1)
        im = Image.new("1", (wide + 3 * px, up + down + 8)); d = ImageDraw.Draw(im); d.fontmode = "1"
        d.text((px, 4), t, font=face, fill=1)
        dots, pen = im.load(), TTGlyphPen(None)
        open_ = {}  # runs of dots that go on in the next row
        for y in range(im.height + 1):
            runs, x = set(), 0
            while y < im.height and x < im.width:
                if dots[x, y]:
                    a = x
                    while x < im.width and dots[x, y]: x += 1
                    runs.add((a, x))
                x += 1
            for r in [r for r in open_ if r not in runs]:
                x0, x1, y1, y0 = (r[0] - px) * D, (r[1] - px) * D, (up + 4 - open_.pop(r)) * D, (up + 4 - y) * D
                pen.moveTo((x0, y0)); pen.lineTo((x0, y1)); pen.lineTo((x1, y1)); pen.lineTo((x1, y0)); pen.closePath()
            for r in runs: open_.setdefault(r, y)
        glyphs[name] = pen.glyph(); widths[name] = (wide * D, 0)
        if c: cmap[c] = name
    f = FontBuilder(px * D, isTTF=True)
    f.setupGlyphOrder(list(glyphs)); f.setupCharacterMap(cmap); f.setupGlyf(glyphs)
    f.setupHorizontalMetrics({k: (w, getattr(f.font["glyf"][k], "xMin", 0)) for k, (w, _) in widths.items()})
    a, b = up * D, -down * D
    f.setupHorizontalHeader(ascent=a, descent=b); f.setupOS2(sTypoAscender=a, sTypoDescender=b, sTypoLineGap=0, usWinAscent=a, usWinDescent=-b)
    f.setupNameTable({"familyName": f"PaperDesk Dots {px}", "styleName": "Regular"}); f.setupPost(keepGlyphNames=False)
    f.font.flavor = "woff2"
    out = io.BytesIO(); f.save(out)
    return out.getvalue()


at, all_ = sys.argv[1], []
for kind, file, sizes in ((0, "DejaVuSansCondensed", (10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 24)), (1, "DejaVuSansCondensed-Bold", (10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 24)), (2, "DejaVuSansMono", (10, 11, 12, 13, 14, 15, 16, 18))):
    for px in sizes:
        b = font(f"{at}/{file}.ttf", px); all_.append((kind, px, b)); print(kind, px, len(b))
# how many; of each its kind, its height, its length; then all of them
with open(sys.argv[2], "wb") as o:
    o.write(bytes([len(all_)]) + b"".join(struct.pack("<BBI", k, p, len(b)) for k, p, b in all_) + b"".join(b for *_, b in all_))
