"""A field of dark columns with light between them, where three colors meet"""

import math

import bpy
from common import GREEN, PINK, YELLOW, area, camera, chance, material, rgb, sky


def make(scene):
    sky(rgb("#05060b"), rgb("#11131f"), 0.5)
    pick = chance(12)
    dark = material("Dark", rgb("#1b1d27"), rough=0.3, metal=0.5)
    centers = ((-4.5, 1.0, GREEN), (0.6, 4.6, PINK), (4.8, 0.0, YELLOW))
    bpy.ops.mesh.primitive_cylinder_add(vertices=6, radius=0.56, depth=3)
    first = bpy.context.object
    edge = first.modifiers.new("Round", "BEVEL")
    edge.width, edge.segments, edge.limit_method = 0.05, 3, "ANGLE"
    first.data.materials.append(dark)
    glows = [material(f"Glow {i}", color, glow=2.6) for i, (*_, color) in enumerate(centers)]
    for j in range(-9, 20):
        for i in range(-16, 17):
            x, y = i * 1.0 + (j % 2) * 0.5, j * 0.87
            near = [math.exp(-((x - a) ** 2 + (y - b) ** 2) / 5.5) for a, b, _ in centers]
            z = 0.45 * math.sin(x * 0.55) * math.cos(y * 0.5) + pick.uniform(-0.2, 0.2) + 0.5 * max(near)
            made = first.copy()
            made.location = (x, y, z - 1.5)
            made.rotation_euler = (0, 0, 0)
            best = max(range(3), key=near.__getitem__)
            if pick.random() < near[best] * 0.42:
                made.data = first.data.copy()
                made.data.materials[0] = glows[best]
            bpy.context.collection.objects.link(made)
    bpy.data.objects.remove(first)
    area((0, 12, 9), (0, 2, 0), 800, 8, rgb("#8ea2ff"))
    area((-9, -6, 8), (0, 2, 0), 300, 5)
    camera((0, -9.5, 7.2), (0, 2.1, 0), lens=36)
