#!/usr/bin/env python3
"""Make the fonts of whole pixels for Chinese, Japanese and Korean, from fonts that others drew. See TUNED.md.

Needs fonttools, brotli, freetype-py and cffsubr. `sources` has one folder for each package, unpacked, without running anything in them:

    npm pack @fontsource/fusion-pixel-12px-proportional-{jp,sc,tc}@6.0.3 galmuri@2.40.3
    apt-get download xfonts-shinonome fonts-unifont      # Ubuntu 24.04, with dpkg -x

    python3 make.py <sources> <out> [name...]

All are made of squares, have as many units as 8 for each pixel, and are only right at the size in their name, and at whole
multiples of it. They are OpenType fonts with CFF outlines, which takes half the space of TrueType ones. How they are drawn isn't
changed, except for `centered`. Names are ours, as “Fusion Pixel” is reserved for the original.
"""
import gzip
import io
import pathlib
import sys

import cffsubr
import freetype
from fontTools.cffLib import FDArrayIndex, FDSelect, FontDict, PrivateDict
from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
from fontTools.fontBuilder import FontBuilder
from fontTools.misc.psCharStrings import T2CharString
from fontTools.ttLib import TTFont

PIXEL = 8
OFL = "This Font Software is licensed under the SIL Open Font License, Version 1.1. https://openfontlicense.org"
PUBLIC = "Public domain"
# Of the original Shinonome and others, each character has two bytes in one of these.
DOUBLE = range(0x21, 0x7F)


def face(path, size=None):
    data = path.read_bytes()
    if path.suffix == ".gz":
        data = gzip.decompress(data)
    if path.suffix == ".woff2":
        font, plain = TTFont(io.BytesIO(data)), io.BytesIO()
        font.flavor = None
        font.save(plain)
        data = plain.getvalue()
    found = freetype.Face(io.BytesIO(data))
    if size:
        found.set_pixel_sizes(0, size)
    else:
        found.select_size(0)
    return found


def bitmap(found, glyph):
    """Its rows from top to bottom as sets of columns, with 0 at the origin: {(x, y)}, and how wide it is"""
    flags = freetype.FT_LOAD_RENDER | freetype.FT_LOAD_TARGET_MONO | freetype.FT_LOAD_NO_HINTING
    found.load_glyph(glyph, flags)
    slot = found.glyph
    b, left, top = slot.bitmap, slot.bitmap_left, slot.bitmap_top
    rows = bytes(b.buffer)
    pixels = {
        (left + x, top - 1 - y)
        for y in range(b.rows)
        for x in range(b.width)
        if rows[y * b.pitch + x // 8] >> (7 - x % 8) & 1
    }
    return pixels, round(slot.advance.x / 64)


def unicode(path, size=None):
    found = face(path, size)
    return {c: bitmap(found, g) for c, g in found.get_chars()}


def double(path, codec, prefix=b""):
    """A font for a character set of two bytes"""
    found, all = face(path), {}
    found.set_charmap(found.charmaps[0])
    for high in DOUBLE:
        for low in DOUBLE:
            glyph = found.get_char_index(high << 8 | low)
            try:
                text = (prefix + bytes([high | 0x80, low | 0x80])).decode(codec)
            except UnicodeDecodeError:
                continue
            if glyph and len(text) == 1:
                all.setdefault(ord(text), bitmap(found, glyph))
    return all


def single(path, codec):
    found, all = face(path), {}
    found.set_charmap(found.charmaps[0])
    for code in (*range(0x20, 0x7F), *range(0xA0, 0x100)):
        glyph = found.get_char_index(code)
        try:
            text = bytes([code]).decode(codec)
        except UnicodeDecodeError:
            continue
        # In the character set of 1969, two of ASCII are others.
        if glyph and not (codec == "shift_jis" and code < 0x80):
            all[ord(text)] = bitmap(found, glyph)
    return all


def contours(pixels):
    """The edges of an area, with what is inside on their left. Areas that only share a corner stay apart."""
    edges = {}
    for x, y in pixels:
        for there, start, end in (
            ((x, y - 1), (x, y), (x + 1, y)),
            ((x + 1, y), (x + 1, y), (x + 1, y + 1)),
            ((x, y + 1), (x + 1, y + 1), (x, y + 1)),
            ((x - 1, y), (x, y + 1), (x, y)),
        ):
            if there not in pixels:
                edges.setdefault(start, []).append(end)
    found = []
    while edges:
        start = min(edges, key=lambda p: (p[1], p[0]))
        at, points, last = start, [], None
        while True:
            ends = edges[at]
            # Where two meet, go left, which stays at the same pixel.
            best = ends[0]
            if last and len(ends) > 1:
                left = (at[0] - last[1], at[1] + last[0])
                best = left if left in ends else ends[0]
            ends.remove(best)
            if not ends:
                del edges[at]
            way = (best[0] - at[0], best[1] - at[1])
            if way != last:
                points.append(at)
            at, last = best, way
            if at == start:
                break
        found.append(points)
    return found


def charstring(pixels, width, usual):
    program, at = [] if width == usual else [width * PIXEL], (0, 0)
    for points in contours(pixels):
        dx, dy = ((a - b) * PIXEL for a, b in zip(points[0], at))
        program += [dx, dy, "rmoveto"] if dx and dy else [dx, "hmoveto"] if dx else [dy, "vmoveto"]
        # The last line back to the start is there by itself. All others take turns.
        steps = [((b[0] - a[0]) or (b[1] - a[1])) * PIXEL for a, b in zip(points, points[1:])]
        across = points[0][1] == points[1][1]
        for i in range(0, len(steps), 48):
            program += [*steps[i : i + 48], "hlineto" if across else "vlineto"]
        at = points[-1]
    return program + ["endchar"]


def make(path, family, size, glyphs, copyright, license, url, descent, features=None, extra=()):
    """`extra` has glyphs without a character of their own: {name: glyph}, and `features` uses them."""
    usual = size
    glyphs = {c: g for c, g in glyphs.items() if g[0] or c in (0x20, 0xA0, 0x3000)}
    if 0x3000 in glyphs:
        glyphs[0x3000] = (set(), size)
    glyphs.setdefault(0x20, (set(), size // 3))
    # Those as wide as the font is high come last, as then only one of them has to say so.
    codes = sorted(glyphs, key=lambda c: (glyphs[c][1] == usual, c))
    box = {(x, y) for x in range(1, size // 2) for y in range(size - descent - 2)}
    hole = {(x, y) for x, y in box if 1 < x < size // 2 - 1 and 0 < y < size - descent - 3}
    shapes = [(box - hole, size // 2 + 1), *(glyphs[c] for c in codes), *dict(extra).values()]
    order = [".notdef", *(f"cid{i:05}" for i in range(1, len(shapes)))]
    cmap = dict(zip(codes, order[1:]))

    fb = FontBuilder(size * PIXEL, isTTF=False)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    private = PrivateDict()
    private.defaultWidthX, private.nominalWidthX = usual * PIXEL, 0
    strings = {
        name: T2CharString(program=charstring(pixels, width, usual), private=private)
        for name, (pixels, width) in zip(order, shapes)
    }
    postscript = family.replace(" ", "")
    fb.setupCFF(postscript, {"FullName": family, "FamilyName": family, "Weight": "Regular"}, strings, {})
    by_number(fb.font["CFF "].cff, private, strings)
    metrics = {
        name: (width * PIXEL, min((x for x, _ in pixels), default=0) * PIXEL)
        for name, (pixels, width) in zip(order, shapes)
    }
    fb.setupHorizontalMetrics(metrics)
    up, down = (size - descent) * PIXEL, descent * PIXEL
    fb.setupHorizontalHeader(ascent=up, descent=-down)
    fb.setupOS2(
        sTypoAscender=up, sTypoDescender=-down, sTypoLineGap=0, usWinAscent=up, usWinDescent=down, fsSelection=0xC0,
        sxHeight=size // 2 * PIXEL, sCapHeight=(size * 3 // 4) * PIXEL, version=4,
    )
    fb.setupNameTable(
        {
            "copyright": copyright, "familyName": family, "styleName": "Regular", "fullName": family,
            "uniqueFontIdentifier": f"1.0;BYO;{postscript}", "version": "Version 1.0", "psName": postscript,
            "licenseDescription": license, "vendorURL": url,
        },
        mac=False,
    )
    fb.setupPost(keepGlyphNames=False)
    if features:
        addOpenTypeFeaturesFromString(fb.font, features(cmap, dict(zip(dict(extra), order[len(codes) + 1 :]))))
    fb.font["head"].created = fb.font["head"].modified = 3850000000
    fb.font.recalcTimestamp = False
    # What several glyphs have in common, such as a part of a syllable, is only stored once, which takes away a half or more.
    cffsubr.subroutinize(fb.font, cff_version=1, keep_glyph_names=False).save(path)
    print(f"{path.name}: {len(codes)} characters, {path.stat().st_size / 1024:.0f} KB")


def by_number(cff, private, strings):
    """Glyphs have numbers instead of names, which would be a tenth of the file."""
    top = cff.topDictIndex[0]
    top.ROS = ("Adobe", "Identity", 0)
    top.CIDCount = len(strings)
    only = FontDict()
    only.Private = private
    only.FontName = "Regular"
    top.FDArray = FDArrayIndex()
    top.FDArray.append(only)
    top.FDSelect = FDSelect()
    top.FDSelect.format = 3
    top.FDSelect.gidArray = [0] * len(strings)
    top.CharStrings.fdArray, top.CharStrings.fdSelect = top.FDArray, top.FDSelect
    for name in ("Private",):
        top.rawDict.pop(name, None)
        top.__dict__.pop(name, None)
    private.rawDict.pop("Subrs", None)


def within(glyphs, *ranges):
    return {c: g for c, g in glyphs.items() if any(c in r for r in ranges)}


def codec(name, first, second):
    found = set()
    for a in first:
        for b in second:
            try:
                text = bytes([a, b]).decode(name)
            except UnicodeDecodeError:
                continue
            found |= {ord(text)} if len(text) == 1 else set()
    return found


HIGH = range(0xA1, 0xFF)
HAN = range(0x4E00, 0xA000)
# Latin for those who choose such a font itself, and all that is as wide as an ideograph
COMMON = [range(0x20, 0x7F), range(0xA0, 0x100), range(0x2010, 0x2040), range(0x3000, 0x3100), range(0x31F0, 0x3400), range(0xFF00, 0xFFF0)]
WIDE = [range(0x2100, 0x2780), range(0x3100, 0x3130), range(0x31A0, 0x31C0), range(0xFE30, 0xFE50), range(0xF900, 0xFB00)]
JIS = codec("euc_jp", HIGH, HIGH)
GB = codec("gb2312", HIGH, HIGH)
BIG5 = codec("big5", HIGH, (*range(0x40, 0x7F), *HIGH))


def centered(glyphs, size, descent):
    """In Taiwan and Hong Kong, these are in the middle of their square, and not in the corner."""
    moved = {}
    for c in "，。、；：！？":
        pixels, width = glyphs[ord(c)]
        xs, ys = [x for x, _ in pixels], [y for _, y in pixels]
        x = (size - (max(xs) - min(xs) + 1)) // 2 - min(xs)
        y = (size - (max(ys) - min(ys) + 1)) // 2 - descent - min(ys)
        moved[c] = {(a + x, b + y) for a, b in pixels}, width
    return moved


def in_the_middle(cmap, extra):
    rules = " ".join(f"sub {cmap[ord(c)]} by {name};" for c, name in extra.items())
    tags = " ".join(f"language {tag} exclude_dflt; {rules}" for tag in ("ZHT", "ZHH"))
    return f"languagesystem DFLT dflt; languagesystem hani dflt; feature locl {{ script hani; {tags} }} locl;"


class Sources:
    def __init__(self, folder):
        self.folder = pathlib.Path(folder)

    def all(self, pattern):
        found = sorted(self.folder.glob(pattern))
        assert found, f"{pattern} isn't there"
        return found

    def one(self, pattern):
        return self.all(pattern)[0]

    def fusion(self, language):
        glyphs = {}
        for path in self.all(f"**/*fusion-pixel-12px-proportional-{language}/**/*-400-normal.woff2"):
            glyphs |= unicode(path, 12)
        return glyphs

    def shinonome(self, size):
        width = size // 2
        glyphs = single(self.one(f"**/shnm{width}x{size}r.pcf.gz"), "shift_jis")
        glyphs |= single(self.one(f"**/shnm{width}x{size}a.pcf.gz"), "latin-1")
        return glyphs | double(self.one(f"**/shnmk{size}.pcf.gz"), "euc_jp")


FUSION = "Copyright (c) 2022, TakWolf (https://takwolf.com), with Reserved Font Name 'Fusion Pixel'. See LICENSE-FusionPixel.txt for the fonts it is made of."
SHINONOME = "Shinonome by Yasuyuki Furukawa and /efont/. Public domain."


def jp12(s, out):
    glyphs = s.fusion("jp")
    glyphs = {c: g for c, g in glyphs.items() if c in JIS and c not in range(0x370, 0x460)} | within(glyphs, *COMMON)
    make(out / "ByoPixelJP-12.otf", "BYO Pixel JP 12", 12, glyphs, FUSION, OFL, "https://github.com/TakWolf/fusion-pixel-font", 2)


def sc12(s, out):
    glyphs = within(s.fusion("sc"), *COMMON, *WIDE, HAN)
    make(out / "ByoPixelSC-12.otf", "BYO Pixel SC 12", 12, glyphs, FUSION, OFL, "https://github.com/TakWolf/fusion-pixel-font", 2)


def tc12(s, out):
    glyphs = s.fusion("tc")
    glyphs = {c: g for c, g in glyphs.items() if c in BIG5 and c not in range(0x370, 0x460)} | within(glyphs, *COMMON, range(0x3100, 0x3130))
    make(out / "ByoPixelTC-12.otf", "BYO Pixel TC 12", 12, glyphs, FUSION, OFL, "https://github.com/TakWolf/fusion-pixel-font", 2)


def jp14(s, out):
    glyphs = {c: g for c, g in s.shinonome(14).items() if c not in range(0x370, 0x460)}
    make(out / "ByoPixelJP-14.otf", "BYO Pixel JP 14", 14, glyphs, SHINONOME, PUBLIC, "http://openlab.ring.gr.jp/efont/shinonome/", 2)


def jp16(s, out):
    glyphs = {c: g for c, g in s.shinonome(16).items() if c not in range(0x370, 0x460)}
    make(out / "ByoPixelJP-16.otf", "BYO Pixel JP 16", 16, glyphs, SHINONOME, PUBLIC, "http://openlab.ring.gr.jp/efont/shinonome/", 2)


def han16(s, out):
    glyphs = within(unicode(s.one("**/unifont.otf"), 16), *COMMON, *WIDE, HAN)
    extra = centered(glyphs, 16, 2)
    copyright = "Copyright (C) 1998-2023 Roman Czyborra, Paul Hardy, Qianqian Fang, Andrew Miller, Johnnie Weaver, David Corbett, et al."
    make(out / "ByoPixelHan-16.otf", "BYO Pixel Han 16", 16, glyphs, copyright, OFL, "https://unifoundry.com/unifont/", 2, in_the_middle, extra)


HANGUL = [range(0x3000, 0x3020), range(0x3130, 0x3190), range(0xAC00, 0xD7A4), range(0x3200, 0x3280), range(0xFF01, 0xFF5F), *COMMON[:3]]
GALMURI = "Copyright (c) 2019-2025 Lee Minseo (quiple@quiple.dev)"


def kr12(s, out):
    glyphs = within(unicode(s.one("**/dist/Galmuri11.ttf"), 12), *HANGUL)
    make(out / "ByoPixelKR-12.otf", "BYO Pixel KR 12", 12, glyphs, GALMURI, OFL, "https://quiple.dev/galmuri", 2)


def kr15(s, out):
    glyphs = within(unicode(s.one("**/dist/Galmuri14.ttf"), 15), *HANGUL)
    make(out / "ByoPixelKR-15.otf", "BYO Pixel KR 15", 15, glyphs, GALMURI, OFL, "https://quiple.dev/galmuri", 3)


ALL = [jp12, sc12, tc12, kr12, jp14, kr15, jp16, han16]

if __name__ == "__main__":
    sources, out, *names = sys.argv[1:]
    for one in ALL:
        if not names or one.__name__ in names:
            one(Sources(sources), pathlib.Path(out))
