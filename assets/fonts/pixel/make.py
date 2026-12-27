#!/usr/bin/env python3
"""Make ByoPixelSans-Regular.ttf and -Bold.ttf, for the theme Redmond Classic. They are W95FA, whose
pixels are a bit off the grid, with all of them in whole ones at a size of 11 pixels. The bold one is
the regular one twice, one pixel apart, as it was done in those days.

Needs fonttools and brotli. W95FA is from https://registry.npmjs.org/@fontsource/win95fa

    python3 make.py win95fa-latin-400-normal.woff2
"""
import pathlib
import sys

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

PIXEL = 80
EM = 11 * PIXEL
ASCENT, DESCENT = 11 * PIXEL, 2 * PIXEL
# Where the first pixel of its glyphs is
LEFT = 50

here = pathlib.Path(__file__).parent
source = TTFont(sys.argv[1])
glyphs = source.getGlyphSet()


def snap(value):
    return round(value / PIXEL) * PIXEL


def contours(name):
    pen = DecomposingRecordingPen(glyphs)
    glyphs[name].draw(pen)
    found = []
    for op, args in pen.value:
        if op == "moveTo":
            found.append([])
        if op in ("moveTo", "lineTo"):
            x, y = args[0]
            found[-1].append((snap(x - LEFT), snap(y)))
        elif op != "closePath":
            # Some, such as §, aren't made of pixels at all. The next font has them.
            return None
    return [c for c in found if len(set(c)) > 2]


def box(x, y, width, height):
    x, y, right, top = (n * PIXEL for n in (x, y, x + width, y + height))
    return [(x, y), (x, top), (right, top), (right, y)]


all = {}
for code, name in source.getBestCmap().items():
    shape = contours(name)
    if shape is None:
        print("without", chr(code))
        continue
    edge = max((x for c in shape for x, _ in c), default=0)
    # There is always a pixel between two letters.
    width = max(snap(glyphs[name].width), edge + PIXEL) if shape else 3 * PIXEL
    all[code] = (shape, width)
# Some that it doesn't have, but our programs do
all[0x2026] = ([box(1 + 2 * i, 0, 1, 1) for i in range(3)], 7 * PIXEL)
all[0x2013] = ([box(0, 3, 5, 1)], 6 * PIXEL)
all[0x2014] = ([box(0, 3, 10, 1)], 11 * PIXEL)
all[0x2022] = ([box(1, 3, 3, 3)], 5 * PIXEL)
all[0x00B7] = ([box(1, 3, 1, 1)], 3 * PIXEL)

for style, weight in (("Regular", 400), ("Bold", 700)):
    drawn, widths, cmap = {}, {}, {}
    empty = TTGlyphPen(None)
    for x, y, w, h in ((1, 0, 5, 1), (1, 8, 5, 1), (1, 1, 1, 7), (5, 1, 1, 7)):
        empty.moveTo((x * PIXEL, y * PIXEL))
        for point in box(x, y, w, h)[1:]:
            empty.lineTo(point)
        empty.closePath()
    drawn[".notdef"], widths[".notdef"] = empty.glyph(), 7 * PIXEL
    for code, (shape, width) in sorted(all.items()):
        name = f"uni{code:04X}"
        pen = TTGlyphPen(None)
        for shift in (0, PIXEL) if style == "Bold" else (0,):
            for contour in shape:
                pen.moveTo((contour[0][0] + shift, contour[0][1]))
                for x, y in contour[1:]:
                    pen.lineTo((x + shift, y))
                pen.closePath()
        drawn[name] = pen.glyph()
        widths[name] = width + (PIXEL if style == "Bold" and shape else 0)
        cmap[code] = name
    font = FontBuilder(EM, isTTF=True)
    font.setupGlyphOrder(list(drawn))
    font.setupCharacterMap(cmap)
    font.setupGlyf(drawn)
    # Overlapping parts are filled, too.
    for glyph in drawn.values():
        if glyph.numberOfContours > 0:
            glyph.flags[0] |= 0x40
    left = {n: (widths[n], getattr(g, "xMin", 0) if g.numberOfContours else 0) for n, g in drawn.items()}
    font.setupHorizontalMetrics(left)
    font.setupHorizontalHeader(ascent=ASCENT, descent=-DESCENT)
    font.setupNameTable({
        "copyright": "W95FA by Alina Sava, FontsArena, changed for BYO/OS",
        "familyName": "BYO Pixel Sans",
        "styleName": style,
        "uniqueFontIdentifier": f"BYO Pixel Sans {style} 1.0",
        "fullName": f"BYO Pixel Sans {style}",
        "psName": f"ByoPixelSans-{style}",
        "version": "Version 1.0",
        "licenseDescription": "This Font Software is licensed under the SIL Open Font License, Version 1.1.",
        "licenseInfoURL": "https://openfontlicense.org",
    })
    font.setupOS2(
        sTypoAscender=ASCENT, sTypoDescender=-DESCENT, sTypoLineGap=0, usWinAscent=ASCENT,
        usWinDescent=DESCENT, sxHeight=6 * PIXEL, sCapHeight=9 * PIXEL, usWeightClass=weight,
        fsSelection=0x20 if style == "Bold" else 0x40,
    )
    font.setupPost()
    font.font["head"].macStyle = int(style == "Bold")
    font.updateHead(created=0, modified=0)
    font.font.recalcTimestamp = False
    font.save(here / f"ByoPixelSans-{style}.ttf")
    print(style, len(cmap), "characters")
