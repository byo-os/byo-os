"""Foil balloons of our three letters that have got away"""

import math

from common import GREEN, PINK, YELLOW, area, around, bumpy, camera, graded, material
from filled import FOIL, filled, line, tabs


def make(scene):
    around("kloofendal_48d_partly_cloudy_puresky.hdr", power=1.15, sun_at=232)
    string = material("String", (0.85, 0.85, 0.88), rough=0.35)
    places = [(-1.12, 0.1, 0.14, 0.24, -0.13), (0.02, -0.28, -0.1, -0.16, 0.07), (1.15, 0.16, 0.2, -0.3, 0.12)]
    for i, (color, (x, y, z, turn, lean)) in enumerate(zip((GREEN, PINK, YELLOW), places)):
        foil = material(f"Foil {i}", tuple(0.05 + 0.95 * c for c in color), rough=0.12, metal=1.0, coat=0.35)
        foil.node_tree.nodes["Principled BSDF"].inputs["Coat Roughness"].default_value = 0.03
        bumpy(foil, 9, 0.0012)
        made = filled(i, foil, **FOIL[i])
        made.location, made.rotation_euler = (x, y, z), (0.05, lean, turn)
        _, knot = tabs(i, made, foil)
        x0, y0, z0 = knot
        way = [(x0 + 0.05 * math.sin(k * 0.9 + i) * min(1, k / 3), y0 + 0.04 * math.cos(k * 0.7 + i) * min(1, k / 3), z0 - k * 0.16) for k in range(18)]
        line(way, 0.0016, string).parent = made
    # Light from below, as from a bright square
    area((-2.5, -4, -2.5), (0, 0, 0), 200, 5, (1.0, 0.97, 0.93))
    area((4, -3.5, 1.5), (0, 0, 0), 70, 3)
    camera((0.25, -5.6, -1.15), (0.06, 0, 0.0), lens=50, blur=5.6, focus=(0, -0.3, 0))
    graded(scene)
