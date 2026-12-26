#!/usr/bin/env python3
"""Make ByoSymbols.ttf: arrows, shapes and so on that our own programs use, and that the fonts for
text here don't have. It is a part of Noto Sans Symbols, Symbols 2 and Math, which ../fetch.sh gets
in full. Needs fonttools."""
import io
import pathlib

from fontTools import merge, subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

here = pathlib.Path(__file__).parent
RANGES = [
    (0x2190, 0x21FF),  # arrows
    (0x2200, 0x22FF),  # mathematical operators
    (0x2300, 0x23FF),  # keys and other technical things
    (0x2500, 0x25FF),  # lines, blocks and shapes
    (0x2600, 0x27BF),  # miscellaneous symbols, dingbats
    (0x2B00, 0x2BFF),  # more arrows
]
wanted = {c for first, last in RANGES for c in range(first, last + 1)}
parts = []
for name in ["NotoSansSymbols", "NotoSansSymbols2", "NotoSansMath"]:
    font = TTFont(here.parent / "noto" / f"{name}.ttf", recalcTimestamp=False)
    if "fvar" in font:
        instancer.instantiateVariableFont(font, {"wght": 400}, inplace=True)
    options = subset.Options(layout_features=[], hinting=False, notdef_outline=True)
    options.drop_tables += ["MATH", "STAT", "GSUB", "GPOS", "GDEF", "vhea", "vmtx", "VORG", "gasp", "prep", "fpgm", "cvt ", "meta"]
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=wanted & set(font.getBestCmap()))
    wanted -= set(font.getBestCmap())
    subsetter.subset(font)
    # The merger needs all of them to have the same fields.
    font["maxp"].recalc(font)
    if font["OS/2"].version > 4:
        font["OS/2"].version = 4
    data = io.BytesIO()
    font.save(data)
    data.seek(0)
    parts.append(data)
font = merge.Merger().merge(parts)
font["head"].created = font["head"].modified = 0
names = {1: "BYO Symbols", 2: "Regular", 3: "BYO Symbols", 4: "BYO Symbols", 6: "ByoSymbols-Regular"}
for record in list(font["name"].names):
    if record.nameID in names:
        record.string = names[record.nameID]
    elif record.nameID not in (0, 13, 14):
        font["name"].names.remove(record)
font.recalcTimestamp = False
font.save(here / "ByoSymbols.ttf")
print(len(font.getBestCmap()), "characters")
