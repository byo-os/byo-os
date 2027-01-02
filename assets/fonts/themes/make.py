#!/usr/bin/env python3
"""Make the fonts that only some themes have. They are here, as all of them are made of what is in the repository:

- BYO Squeezed Sans and Caps: Liberation Sans, as narrow as if a machine had squeezed it, the more the larger it is. The latter only has
  capital letters.
- BYO Crooked: Liberation Serif Bold, as if each letter was made by hand. There are four of each, which take turns (`calt`).
- BYO Wedge: our own letters, each of which is pressed from wedges, as on clay tablets
- BYO Pixel Mono, Tall and Square: our own letters of 5 by 7 pixels, in the cells of old text modes and consoles
- BYO Pixel Serif: DejaVu Serif, as its instructions draw it with 12 whole pixels. This one needs fonts that aren't here:
  those of the package `fonts-dejavu-core`.

Needs fonttools, and Pillow for the last one.

    python3 make.py
"""
import math
import pathlib
import random

from fontTools import subset, varLib
from fontTools.designspaceLib import AxisDescriptor, DesignSpaceDocument, SourceDescriptor
from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

here = pathlib.Path(__file__).parent
fonts = here.parent
LATIN = [*range(0x20, 0x7F), *range(0xA0, 0x180), 0x2013, 0x2014, 0x2018, 0x2019, 0x201A, 0x201C, 0x201D, 0x201E,
         0x2020, 0x2022, 0x2026, 0x2030, 0x2039, 0x203A, 0x20AC, 0x2122, 0x2190, 0x2191, 0x2192, 0x2193, 0x2212]
OFL = "Licensed under the SIL Open Font License, Version 1.1"
DEJAVU = pathlib.Path("/usr/share/fonts/truetype/dejavu")
VERA = "Licensed like the Bitstream Vera fonts, see LICENSE-DejaVu.txt"


def names(font, family, weight, note, terms=(OFL, "https://openfontlicense.org")):
    """The name of the original is reserved, so nothing may be left of it."""
    style = "Bold" if weight == 700 else "Regular"
    table = font["name"]
    table.names = []
    for number, text in ((0, note), (1, family), (2, style), (3, f"{family} {style}"), (4, f"{family} {style}"),
                         (6, f"{family.replace(' ', '')}-{style}"), (13, terms[0]), (14, terms[1])):
        table.setName(text, number, 3, 1, 0x409)
    font["OS/2"].usWeightClass = weight
    font["OS/2"].achVendID = "BYO "


def smaller(name):
    options = subset.Options(layout_features=["kern", "mark", "mkmk"], hinting=False, name_IDs=[], notdef_outline=True)
    font = TTFont(fonts / name)
    cut = subset.Subsetter(options)
    cut.populate(unicodes=LATIN)
    cut.subset(font)
    return font


def squeezed(source, by, closer=0, higher=1, is_caps=False):
    font = smaller(source)
    glyf = font["glyf"]
    if is_caps:
        # Small letters look like large ones.
        for table in font["cmap"].tables:
            for code in list(table.cmap):
                large = chr(code).upper()
                if len(large) == 1 and ord(large) in table.cmap:
                    table.cmap[code] = table.cmap[ord(large)]
    for name in font.getGlyphOrder():
        glyph = glyf[name]
        if glyph.isComposite():
            for part in glyph.components:
                part.x, part.y = round(part.x * by), round(part.y * higher)
        elif glyph.numberOfContours > 0:
            glyph.coordinates.scale((by, higher))
            glyph.coordinates.toInt()
        wide, left = font["hmtx"][name]
        font["hmtx"][name] = (max(round(wide * by) - closer, 0), round(left * by))
    for name in font.getGlyphOrder():
        glyf[name].recalcBounds(glyf)
    if "GPOS" in font:
        # Distances between letters that were measured at the old width
        del font["GPOS"]
    return font


def squeeze(source, family, file, weight, usual, masters, **more):
    """A font that is squeezed more the larger it is (`opsz`), as small letters couldn't be read otherwise. Each master is for a
    size, and has its width, how much closer letters are, and their height. `usual` is for whoever doesn't know about sizes."""
    space = DesignSpaceDocument()
    sizes = [size for size, *_ in masters]
    space.addAxis(AxisDescriptor(name="Optical Size", tag="opsz", minimum=sizes[0], default=usual, maximum=sizes[-1]))
    for size, *by in masters:
        font = squeezed(source, *by, **more)
        names(font, family, weight, "Made from Liberation fonts for BYO/OS. (c) 2010 Google Corporation, 2012 Red Hat, Inc.")
        for table in ("DSIG", "GDEF", "GSUB", "kern", "gasp", "prep", "cvt ", "fpgm"):
            if table in font:
                del font[table]
        for name in font.getGlyphOrder():
            font["glyf"][name].removeHinting()
        space.addSource(SourceDescriptor(font=font, name=f"{size}", location={"Optical Size": size}, familyName=family,
                                         styleName="Bold" if weight == 700 else "Regular"))
    font, _, _ = varLib.build(space)
    font.save(here / file)


def cycle(plain, others):
    """Each letter is another one than that before it."""
    sets = [plain, *([f"{n}.{i}" for n in plain] for i in range(1, others + 1))]
    lines = [f"@s{i} = [{' '.join(s)}];" for i, s in enumerate(sets)]
    rules = [f"sub @s{i} @s0' by @s{i + 1};" for i in range(others)]
    return "\n".join([*lines, "languagesystem DFLT dflt;", "languagesystem latn dflt;", "feature calt {", *rules, "} calt;"])


def crooked():
    font = smaller("LiberationSerif-Bold.ttf")
    glyf, order = font["glyf"], font.getGlyphOrder()
    cmap = font.getBestCmap()
    plain = [n for n in order if glyf[n].numberOfContours != 0 and n != ".notdef"]
    shapes = {}
    for name in order:
        pen = TTGlyphPen(None)
        # Without parts, as each of them would lean to another side
        from fontTools.pens.recordingPen import DecomposingRecordingPen
        whole = DecomposingRecordingPen(font.getGlyphSet())
        font.getGlyphSet()[name].draw(whole)
        whole.replay(pen)
        shapes[name] = pen.glyph()

    def bend(name, seed):
        chance = random.Random(f"{name}{seed}")
        old = shapes[name]
        turn = math.radians(chance.uniform(-5.0, 5.0))
        up, large = chance.uniform(-70, 70), chance.uniform(0.94, 1.07)
        lean = chance.uniform(-0.07, 0.07)
        waves = [(chance.uniform(0.003, 0.0065), chance.uniform(0, 7), chance.uniform(12, 26)) for _ in range(4)]
        middle = font["hmtx"][name][0] / 2
        import copy
        new = copy.deepcopy(old)
        for i, (x, y) in enumerate(new.coordinates):
            a, b, c, d = waves
            x2 = x + a[2] * math.sin(y * a[0] + a[1]) + b[2] * math.sin(x * b[0] + b[1])
            y2 = y + c[2] * math.sin(x * c[0] + c[1]) + d[2] * math.sin(y * d[0] + d[1])
            x2, y2 = (x2 - middle) * large + lean * y2, (y2 - 600) * large
            new.coordinates[i] = (middle + x2 * math.cos(turn) - y2 * math.sin(turn),
                                  600 + up + x2 * math.sin(turn) + y2 * math.cos(turn))
        new.coordinates.toInt()
        return new

    metrics = dict(font["hmtx"].metrics)
    new_order, glyphs = [".notdef"], {".notdef": shapes[".notdef"]}
    for name in order[1:]:
        new_order.append(name)
        glyphs[name] = bend(name, 0) if name in plain else shapes[name]
    for i in (1, 2, 3):
        for name in plain:
            new_order.append(f"{name}.{i}")
            glyphs[f"{name}.{i}"] = bend(name, i)
            metrics[f"{name}.{i}"] = metrics[name]
    build(font["head"].unitsPerEm, new_order, cmap, glyphs, {n: metrics[n][0] for n in new_order},
          font["hhea"].ascent, font["hhea"].descent, "BYO Crooked", 400, "Crooked.ttf",
          "Made from Liberation Serif for BYO/OS. (c) 2010 Google Corporation, 2012 Red Hat, Inc.", cycle(plain, 3))


def build(em, order, cmap, glyphs, widths, ascent, descent, family, weight, file, note, features=None, is_fixed=False, **more):
    builder = FontBuilder(em, isTTF=True)
    builder.setupGlyphOrder(order)
    builder.setupCharacterMap(cmap)
    builder.setupGlyf(glyphs)
    table = builder.font["glyf"]
    builder.setupHorizontalMetrics({n: (widths[n], getattr(table[n], "xMin", 0) or 0) for n in order})
    builder.setupHorizontalHeader(ascent=ascent, descent=descent)
    builder.setupOS2(sTypoAscender=ascent, sTypoDescender=descent, sTypoLineGap=0, usWinAscent=ascent,
                     usWinDescent=-descent, sxHeight=round(em * 0.5), sCapHeight=round(em * 0.7))
    builder.setupPost(isFixedPitch=int(is_fixed), keepGlyphNames=False)
    builder.setupNameTable({})
    names(builder.font, family, weight, note, **more)
    if features:
        addOpenTypeFeaturesFromString(builder.font, features)
    # The same file each time
    builder.font["head"].created = builder.font["head"].modified = 3881000000
    builder.font.recalcTimestamp = False
    builder.save(here / file)


# -- Wedges ---------------------------------------------------------------------------------------

# Where each wedge goes from and to, in a box of 4 by 6. The head is at the start.
WEDGES = {
    "A": "0.3,0-2,6 3.7,0-2,6 0.9,2-3.3,2", "B": "0.4,6-0.4,0 0.4,6-3.2,4.6 3.2,4.6-0.6,3.2 0.6,3.2-3.5,1.6 3.5,1.6-0.4,0",
    "C": "3.6,5.4-1,5.9 1.1,6-0.4,2.8 0.4,3.2-1.2,0 1,0.1-3.7,0.7", "D": "0.4,6-0.4,0 0.4,6-3.6,3.6 3.6,3.9-0.5,0",
    "E": "0.5,6-0.5,0 0.5,5.8-3.6,5.8 0.5,3.1-3,3.1 0.5,0.2-3.6,0.2", "F": "0.5,6-0.5,0 0.5,5.8-3.6,5.8 0.5,3.1-3,3.1",
    "G": "3.6,5.4-1,5.9 1.1,6-0.4,2.8 0.4,3.2-1.2,0 1,0.1-3.6,0.4 3.5,2.6-3.5,0 3.7,2.7-2,2.7",
    "H": "0.5,6-0.5,0 3.5,6-3.5,0 0.5,3-3.5,3", "I": "2,6-2,0", "J": "3,6-3,0.8 3,0.6-0.5,0.9",
    "K": "0.5,6-0.5,0 3.6,6-0.7,3 0.8,3.3-3.7,0", "L": "0.6,6-0.6,0 0.6,0.2-3.6,0.2",
    "M": "0.3,6-0.3,0 0.3,6-2,2.4 3.7,6-2,2.4 3.7,6-3.7,0", "N": "0.5,6-0.5,0 0.5,6-3.5,0 3.5,6-3.5,0",
    "O": "2,6-0.3,2.8 0.3,3.2-2.1,0 2,6-3.7,2.8 3.7,3.2-1.9,0", "P": "0.5,6-0.5,0 0.5,6-3.6,4.3 3.6,4.5-0.5,2.7",
    "Q": "2,6-0.3,2.8 0.3,3.2-2.1,0 2,6-3.7,2.8 3.7,3.2-1.9,0 2.3,1.8-3.8,-0.5",
    "R": "0.5,6-0.5,0 0.5,6-3.6,4.4 3.6,4.6-0.6,2.9 1.2,3.1-3.7,0",
    "S": "3.5,5.5-0.5,4.7 0.5,4.9-3.5,1.8 3.5,1.8-0.4,0.3", "T": "0.2,5.8-3.8,5.8 2,5.8-2,0",
    "U": "0.5,6-0.5,0.6 0.5,0.6-3.5,0.3 3.5,6-3.5,0", "V": "0.3,6-2,0 3.7,6-2,0",
    "W": "0.1,6-1.1,0 2,5-1.1,0 2,5-2.9,0 3.9,6-2.9,0", "X": "0.4,6-3.6,0 3.6,6-0.4,0", "Y": "0.3,6-2,3 3.7,6-2,3 2,3.3-2,0",
    "Z": "0.4,5.8-3.6,5.8 3.5,5.9-0.5,0.2 0.5,0.2-3.7,0.2",
    "0": "2,6-0.5,2.8 0.5,3.2-2.1,0 2,6-3.5,2.8 3.5,3.2-1.9,0 2,3.8-2,2.2", "1": "2,6-2,0 2,6-0.9,4.7",
    "2": "0.6,4.8-2.4,6 2.2,6-3.3,4 3.4,4.4-0.5,0.2 0.5,0.2-3.7,0.2", "3": "0.6,5.8-3.3,5.2 3.3,5.4-1.3,3.2 1.3,3.3-3.5,1.6 3.5,1.9-0.5,0.1",
    "4": "2.8,6-0.4,2 0.4,2-3.8,2 2.9,6-2.9,0", "5": "0.7,5.8-3.5,5.8 0.7,6-0.7,3.1 0.7,3.4-3.5,2 3.5,2.2-0.5,0.1",
    "6": "3.1,6-0.5,2.4 0.5,2.6-2,0 2,3.6-0.6,2.2 2,3.6-3.6,1.6 3.5,2-1.9,0", "7": "0.4,5.8-3.6,5.8 3.5,6-1.4,0",
    "8": "2,6-0.7,4.4 2,6-3.3,4.4 0.7,4.6-3.5,1.4 3.3,4.6-0.5,1.4 0.5,1.7-2.1,0 3.5,1.7-1.9,0",
    "9": "3.5,3.6-0.9,0 3.5,3.4-2,6 2,6-0.4,4 0.5,4.4-2,2.4 2,2.5-3.4,3.8",
    ".": "1.5,0.9-2.4,0.1", ",": "2,0.9-1.2,-0.9", ":": "1.5,4.4-2.4,3.6 1.5,1.4-2.4,0.6", ";": "1.5,4.4-2.4,3.6 2,1.2-1.2,-0.6",
    "!": "2,6-2,2 1.6,0.9-2.4,0.1", "?": "0.6,4.9-2.4,6 2.2,6-3.3,4.2 3.3,4.5-1.9,2.2 1.6,0.9-2.4,0.1",
    "-": "0.6,3-3.4,3", "+": "0.5,3-3.5,3 2,4.6-2,1.4", "=": "0.5,3.9-3.5,3.9 0.5,2.1-3.5,2.1", "/": "3.4,6.3-0.6,-0.5",
    "\\": "0.6,6.3-3.4,-0.5", "(": "2.8,6.5-1.2,2.8 1.2,3.2-2.8,-0.6", ")": "1.2,6.5-2.8,2.8 2.8,3.2-1.2,-0.6",
    "[": "1.2,6.4-1.2,-0.5 1.2,6.3-3,6.3 1.2,-0.4-3,-0.4", "]": "2.8,6.4-2.8,-0.5 2.8,6.3-1,6.3 2.8,-0.4-1,-0.4",
    "'": "2,6.4-2,4.4", '"': "1.2,6.4-1.2,4.4 2.8,6.4-2.8,4.4", "*": "2,5.8-2,2.6 0.6,5-3.4,3.4 3.4,5-0.6,3.4", "_": "0,-0.7-4,-0.7",
    "&": "2.9,5-1.7,6 1.8,6-0.9,4.4 1,4.7-3.8,0 2.2,3.2-0.4,1.4 0.4,1.7-2,0 2,0.1-3.7,2.4",
    "#": "1.2,5.6-1.2,0.4 2.8,5.6-2.8,0.4 0.2,4-3.8,4 0.2,2-3.8,2", "%": "3.6,6-0.4,0 0.6,5.8-1.4,4.6 2.6,1.4-3.4,0.2",
    "<": "3.3,5-0.7,3 0.7,3-3.3,1", ">": "0.7,5-3.3,3 3.3,3-0.7,1", "@": "2,6-0.3,2.8 0.3,3.2-2.1,0 2,6-3.7,2.8 2.2,4.2-1.4,2.4 2.4,4-3,2 3.7,3.2-2.6,2",
    "$": "3.5,5.2-0.5,4.5 0.5,4.7-3.5,1.8 3.5,1.8-0.4,0.6 2,6.6-2,-0.6", "|": "2,6.5-2,-0.8", "^": "2,6-0.7,4.2 2,6-3.3,4.2",
    "~": "0.4,2.6-2,3.6 2,3.6-3.6,2.8", "`": "1.2,6.4-2.4,5", "{": "2.8,6.5-1.8,3.2 1.8,3.2-0.9,3 1.8,3-2.8,-0.6",
    "}": "1.2,6.5-2.2,3.2 2.2,3.2-3.1,3 2.2,3-1.2,-0.6", "•": "1.2,3.6-2.8,2.6", "·": "1.5,3.4-2.4,2.6", "–": "0.4,3-3.6,3",
    "—": "0,3-4,3", "…": "0.1,0.9-0.9,0.1 1.5,0.9-2.3,0.1 2.9,0.9-3.7,0.1", "’": "2.2,6.4-1.5,4.8", "‘": "1.8,6.4-2.5,4.8",
    "“": "1,6.4-1.6,4.8 2.5,6.4-3.1,4.8", "”": "1.5,6.4-0.9,4.8 3,6.4-2.4,4.8", "×": "0.8,4.6-3.2,1.4 3.2,4.6-0.8,1.4",
}
MARKS = {0x300: "1.3,8-2.5,6.9", 0x301: "2.7,8-1.5,6.9", 0x302: "2,8-0.9,6.9 2,8-3.1,6.9", 0x303: "0.7,7.1-2,7.8 2,7.8-3.3,7.2",
         0x308: "0.9,7.8-1.7,7 2.3,7.8-3.1,7", 0x30A: "2,8.1-1.3,7 2,8.1-2.8,7 1.3,7.1-2.8,7.1", 0x30C: "0.9,8-2,6.9 3.1,8-2,6.9",
         0x327: "2,0-1.5,-1.3", 0x328: "2.6,0-3.2,-1.2", 0x304: "0.8,7.4-3.2,7.4", 0x307: "1.6,7.9-2.4,7"}
NARROW = set("I1.,:;!'`|()[]·’‘{}")


def wedges():
    import unicodedata
    em, unit = 1000, 112

    def wedge(pen, line, chance, by):
        (x1, y1), (x2, y2) = (map(float, p.split(",")) for p in split(line))
        shake = lambda most: chance.uniform(-most, most)
        x1, y1, x2, y2 = x1 + shake(0.16), y1 + shake(0.16), x2 + shake(0.2), y2 + shake(0.2)
        long = math.hypot(x2 - x1, y2 - y1) or 1
        dx, dy = (x2 - x1) / long, (y2 - y1) / long
        head = min(1.3, 0.95 + long * 0.07) + shake(0.08)
        deep = min(1.15, long * 0.6)
        tail = 0.58
        # A triangle that gets a thin tail, with a flat head that leans a bit
        lean = shake(0.14)
        points = [(-0.16, -head + lean), (0.12, 0), (-0.16, head + lean), (deep, tail), (long, 0.4), (long + 0.16, 0), (long, -0.4), (deep, -tail)]
        points = [points[0], points[2], *points[3:]]
        at = [((x1 + a * dx - b * dy) * unit * by + 30, (y1 + a * dy + b * dx) * unit * by) for a, b in points]
        # All have to go around in the same direction, as they are on top of each other.
        area = sum(p[0] * q[1] - q[0] * p[1] for p, q in zip(at, at[1:] + at[:1]))
        at = [(round(x), round(y)) for x, y in (at if area < 0 else at[::-1])]
        pen.moveTo(at[0])
        for point in at[1:]:
            pen.lineTo(point)
        pen.closePath()

    def split(line):
        # `3,0--1,2`: a minus can be the first thing of a number.
        for i in range(1, len(line)):
            if line[i] == "-" and line[i - 1].isdigit():
                return line[:i], line[i + 1:]
        raise ValueError(line)

    def glyph(char, seed):
        parts = unicodedata.normalize("NFD", char)
        base, marks = parts[0], parts[1:]
        by = 0.86 if base.islower() else 1.0
        chance = random.Random(f"{char}{seed}")
        up, turn = chance.uniform(-0.28, 0.28), math.radians(chance.uniform(-7, 7))
        pen = TTGlyphPen(None)
        lines = WEDGES[base.upper() if base.islower() else base].split()
        lines += [l for m in marks for l in MARKS[ord(m)].split()]
        for line in lines:
            wedge(pen, line, chance, by)
        new = pen.glyph()
        # Whoever has pressed them wasn't careful.
        new.coordinates.translate((-200, -300))
        new.coordinates.transform(((math.cos(turn), math.sin(turn)), (-math.sin(turn), math.cos(turn))))
        new.coordinates.translate((200, 300))
        new.coordinates.toInt()
        left = min(x for x, _ in new.coordinates)
        new.coordinates.translate((36 - left, round(up * unit)))
        wide = max(x for x, _ in new.coordinates) + 44
        return new, max(wide, 250 if base in NARROW else 380)

    chars = [chr(c) for c in LATIN if c not in (0x20, 0xA0)]
    glyphs, widths, cmap, plain = {}, {}, {}, []
    empty = TTGlyphPen(None).glyph()
    for name, wide in ((".notdef", 500), ("space", 300)):
        glyphs[name], widths[name] = empty, wide
    cmap[0x20] = cmap[0xA0] = "space"
    for char in chars:
        parts = unicodedata.normalize("NFD", char)
        if parts[0].upper() not in WEDGES or len(parts[0].upper()) > 1 or any(ord(m) not in MARKS for m in parts[1:]):
            continue
        name = f"u{ord(char):04X}"
        plain.append(name)
        cmap[ord(char)] = name
        glyphs[name], widths[name] = glyph(char, 0)
    for i in (1, 2, 3):
        for name in plain:
            glyphs[f"{name}.{i}"], widths[f"{name}.{i}"] = glyph(chr(int(name[1:], 16)), i)
    build(em, list(glyphs), cmap, glyphs, widths, 930, -240, "BYO Wedge", 400, "Wedge.ttf",
          "(c) 2027 The BYO/OS authors", cycle(plain, 3))


# -- Pixels ---------------------------------------------------------------------------------------

# Seven rows of five pixels, as hexadecimal numbers, and more if it goes below the line
PIXELS = """
A 0E11111F111111 B 1E11111E11111E C 0E11101010110E D 1E11111111111E E 1F10101E10101F F 1F10101E101010 G 0E11101711110F
H 1111111F111111 I 0E04040404040E J 0702020202120C K 11121418141211 L 1010101010101F M 111B1515111111 N 11191513111111
O 0E11111111110E P 1E11111E101010 Q 0E11111115120D R 1E11111E141211 S 0F10100E01011E T 1F040404040404 U 1111111111110E
V 11111111110A04 W 11111115151B11 X 11110A040A1111 Y 11110A04040404 Z 1F01020408101F
a 00000E010F110F b 10101E1111111E c 00000E1010110E d 01010F1111110F e 00000E111F100E f 0609081C080808 g 00000F11110F010E
h 10101619111111 i 04000C0404040E j 020006020202120C k 10101214181412 l 0C04040404040E m 00001A15151111 n 00001619111111
o 00000E1111110E p 00001E11111E1010 q 00000F11110F0101 r 00001619101010 s 00000E100E011E t 08081C08080906 u 0000111111130D
v 00001111110A04 w 0000111115150A x 0000110A040A11 y 00001111110F010E z 00001F0204081F
0 0E11131519110E 1 040C040404040E 2 0E11010204081F 3 1F02040201110E 4 02060A121F0202 5 1F101E0101110E 6 0608101E11110E
7 1F010204080808 8 0E11110E11110E 9 0E11110F01020C
! 04040404040004 " 0A0A0A00000000 # 0A0A1F0A1F0A0A $ 040F140E051E04 % 18190204081303 & 0C12140815120D ' 04040800000000
( 02040808080402 ) 08040202020408 * 0004150E150400 + 0004041F040400 , 00000000000C0408 - 0000001F000000 . 00000000000C0C
/ 00010204081000 : 000C0C000C0C00 ; 000C0C000C0408 < 02040810080402 = 00001F001F0000 > 08040201020408 ? 0E110102040004
@ 0E11010D15150E [ 0E08080808080E \\ 00100804020100 ] 0E02020202020E ^ 040A1100000000 _ 000000000000001F ` 08040200000000
{ 02040408040402 | 04040404040404 } 08040402040408 ~ 00000815020000 • 00000E0E0E0000 · 0000000C0C0000 – 0000001F000000
— 0000001F000000 … 00000000000015 ’ 04040800000000 ‘ 02040400000000 “ 0A140A00000000 ” 0A0A1400000000 × 0000110A040A11
← 0004081F080400 → 0004021F020400 ↑ 00040E15040404 ↓ 0404150E040000 ß 0C12121412111600 © 0E111715171100 ° 0C12120C000000
€ 06091C081C0906 £ 0609081C08081F ¿ 0400040810110E ¡ 04000404040404 æ 00001A051E141B ø 00010E1315190E Ø 0F11131519111E
"""
ABOVE = {0x300: [8, 4], 0x301: [2, 4], 0x302: [4, 10], 0x303: [13, 22], 0x308: [0, 10], 0x30A: [4, 4], 0x30C: [10, 4], 0x304: [0, 14], 0x307: [0, 4]}


def rows():
    import unicodedata
    words = PIXELS.split()
    found = {}
    for char, digits in zip(words[::2], words[1::2]):
        found[char] = [0, 0, 0] + [int(digits[i:i + 2], 16) for i in range(0, len(digits), 2)]
    for code in LATIN:
        parts = unicodedata.normalize("NFD", chr(code))
        if len(parts) != 2 or parts[0] not in found:
            continue
        base = list(found[parts[0]])
        mark = ord(parts[1])
        if mark in ABOVE:
            if parts[0] in "ij":
                base[3] = 0
            first = 3 if parts[0].islower() and parts[0] not in "bdfhklt" else 1
            base[first - 0 if first == 3 else 0] |= ABOVE[mark][0]
            base[first + 1 if first == 3 else 1] |= ABOVE[mark][1]
        elif mark == 0x327:
            base += [0] * (11 - len(base))
            base[10] |= 4
        else:
            continue
        found[chr(code)] = base
    return found


def pixels(family, file, is_bold, stretch, high, below):
    """`stretch`: `mono` has 10 rows for 7, `tall` two for each, and `square` one."""
    size = 8 if stretch == "square" else 16
    unit = 1024 // size
    glyphs, widths, cmap = {}, {}, {}
    everything = {" ": [0], **rows()}
    for char, all in {"\0": [0], **everything}.items():
        # Stems are two pixels wide, as far as there is a gap next to them.
        wide = []
        for row in all + [0] * (12 - len(all)):
            bits = [bool(row >> (4 - i) & 1) for i in range(5)] + [False] * 3
            if is_bold:
                bits = [b or (i > 0 and bits[i - 1] and not (i < 7 and bits[i + 1])) for i, b in enumerate(bits)]
            wide.append(bits)
        # The line that letters are on is below the row 10.
        if stretch == "tall":
            lines = [(20 - 2 * i - k, r) for i, r in enumerate(wide) for k in (1, 2)]
        elif stretch == "square":
            lines = [(9 - i, r) for i, r in enumerate(wide)]
        else:
            # Between two rows is what both have, so that only stems get longer.
            more = []
            for i, row in enumerate(wide):
                more.append(row)
                if i in (4, 6, 8):
                    both = [a and b for a, b in zip(row, wide[i + 1])]
                    more.append(both if any(both) else row)
            lines = [(12 - i, r) for i, r in enumerate(more)]
        pen = TTGlyphPen(None)
        for y, row in lines:
            x = 0
            while x < 8:
                if not row[x]:
                    x += 1
                    continue
                end = x
                while end < 8 and row[end]:
                    end += 1
                box = [(x, y), (x, y + 1), (end, y + 1), (end, y)]
                box = [((a + 1) * unit, b * unit) for a, b in box]
                pen.moveTo(box[0])
                for point in box[1:]:
                    pen.lineTo(point)
                pen.closePath()
                x = end
        name = ".notdef" if char == "\0" else f"u{ord(char):04X}"
        glyphs[name], widths[name] = pen.glyph(), 8 * unit
        if char != "\0":
            cmap[ord(char)] = name
    cmap[0xA0] = "u0020"
    build(1024, list(glyphs), cmap, glyphs, widths, high * unit, -below * unit, family, 400, file,
          "(c) 2027 The BYO/OS authors", is_fixed=True)


def serif(source, file, weight, size=12):
    """Letters of whole pixels, from a font that has instructions for that"""
    from PIL import Image, ImageDraw, ImageFont

    font = ImageFont.truetype(str(DEJAVU / source), size)
    known = TTFont(DEJAVU / source).getBestCmap()
    unit, line = 100, 16
    glyphs, widths, cmap = {}, {}, {}
    for code in [0, *(c for c in LATIN if c in known)]:
        image = Image.new("1", (40, 30))
        draw = ImageDraw.Draw(image)
        draw.fontmode = "1"
        if code:
            draw.text((8, line), chr(code), font=font, fill=1, anchor="ls")
        pen = TTGlyphPen(None)
        for y in range(image.height):
            x = 0
            while x < image.width:
                end = x
                while end < image.width and image.getpixel((end, y)):
                    end += 1
                if end > x:
                    low = line - y - 1
                    for i, (a, b) in enumerate(((x, low), (x, low + 1), (end, low + 1), (end, low))):
                        (pen.lineTo if i else pen.moveTo)(((a - 8) * unit, b * unit))
                    pen.closePath()
                x = end + 1
        name = f"u{code:04X}" if code else ".notdef"
        glyphs[name] = pen.glyph()
        widths[name] = round(font.getlength(chr(code) if code else " ")) * unit
        if code:
            cmap[code] = name
    build(size * unit, list(glyphs), cmap, glyphs, widths, 11 * unit, -3 * unit, "BYO Pixel Serif", weight, file,
          "Made from DejaVu Serif for BYO/OS. (c) 2003 Bitstream, Inc. DejaVu changes are in public domain.",
          terms=(VERA, "https://dejavu-fonts.github.io/License.html"))


squeeze("LiberationSans-Bold.ttf", "BYO Squeezed Caps", "SqueezedCaps.ttf", 700, 20,
        [(9, 0.92, 0, 1), (14, 0.76, 6, 1.06), (20, 0.62, 14, 1.16), (36, 0.52, 20, 1.22)], is_caps=True)
squeeze("LiberationSans-Regular.ttf", "BYO Squeezed Sans", "SqueezedSans-Regular.ttf", 400, 14,
        [(9, 0.94), (14, 0.8), (24, 0.66)])
squeeze("LiberationSans-Bold.ttf", "BYO Squeezed Sans", "SqueezedSans-Bold.ttf", 700, 14,
        [(9, 0.92), (14, 0.78), (24, 0.62)])
crooked()
wedges()
pixels("BYO Pixel Mono", "PixelMono.ttf", True, "mono", 13, 3)
pixels("BYO Pixel Tall", "PixelTall.ttf", True, "tall", 15, 3)
pixels("BYO Pixel Square", "PixelSquare.ttf", True, "square", 8, 2)
serif("DejaVuSerif.ttf", "PixelSerif-Regular.ttf", 400)
serif("DejaVuSerif-Bold.ttf", "PixelSerif-Bold.ttf", 700)
