"""Writes `verbs.txt`: the outlines of the few letters that “Build Your Own” needs, in Urbanist, as on our website.

pip install fonttools brotli; python libs/scenes/src/savers/verbs.py <urbanist-latin-wght-normal.woff2>

The file is in the npm package `@fontsource-variable/urbanist`.
"""

import pathlib
import sys

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

here = pathlib.Path(__file__).parent
font = TTFont(sys.argv[1])
font = instantiateVariableFont(font, {"wght": 880})
glyphs, names = font.getGlyphSet(), font.getBestCmap()
lines = [f"{font['OS/2'].sCapHeight}"]
for c in sorted(set("uild ring ake lend rew ootstrap undle ack Up oot roadcast ench oost e our wn")):
    pen = SVGPathPen(glyphs, ntos=lambda v: str(round(v)))
    glyphs[names[ord(c)]].draw(pen)
    lines.append(f"{c}|{glyphs[names[ord(c)]].width}|{pen.getCommands()}")
(here / "verbs.txt").write_text("\n".join(lines) + "\n")
