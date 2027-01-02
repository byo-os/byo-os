"""Our three letters as thick blocks of shiny plastic, photographed in a studio"""

import math

from common import GREEN, PINK, area, around, bumpy, camera, graded, grid, letter, material, rgb, soft


def backdrop(x, y):
    """A roll of paper that hangs down and goes on as the floor"""
    bend = max(0.0, y + 1.0 - 2.0)
    return bend**2 * 0.35 if bend < 4 else 5.6 + (bend - 4) * 2.8


def make(scene):
    around("studio_small_09.hdr", 20, 0.3)
    paper = bumpy(material("Paper", rgb("#7d88ea"), rough=0.62), 260, 0.0006, 2)
    grid("Paper", (40, 16), (40, 160), backdrop, paper, (0, 4, 0))
    places = [(-1.14, 0.12, 0.16), (0.0, -0.16, -0.08), (1.17, 0.14, -0.2)]
    for i, (color, (x, y, turn)) in enumerate(zip((GREEN, PINK, (1.0, 0.7, 0.01)), places)):
        # No plastic has such full colors as a screen.
        color = tuple(0.012 + 0.74 * c for c in color)
        stuff = soft(material(f"Plastic {i}", color, rough=0.2, coat=0.35), 0.12, 0.06)
        stuff.node_tree.nodes["Principled BSDF"].inputs["Coat Roughness"].default_value = 0.04
        # From a mold, touched a few times since
        made = letter(i, bumpy(stuff, 5.5, 0.0016, 2, dull=0.16), deep=0.5, round_=0.045)
        made.location = (x, y, 0.5)
        made.rotation_euler[2] = turn
    area((-3.6, -2.8, 4.6), (0, 0, 0.4), 520, 1.5, rgb("#fff3e4"))
    area((4.6, -1.6, 2.2), (0, 0, 0.5), 120, 0.9, rgb("#dbe8ff"))
    camera((-1.7, -6.9, 1.15), (0.0, 0, 0.52), lens=66, blur=1.1, focus=(0, -0.42, 0.5))
    graded(scene)
