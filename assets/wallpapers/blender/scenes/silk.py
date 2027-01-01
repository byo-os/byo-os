"""Bands of cloth that turn around each other, dark blue to pink"""

import math

import bpy
from common import area, camera, material, rgb, sky

COLORS = ["#0b1a6b", "#1d3fd1", "#3e7bff", "#8a5cff", "#d14fd6", "#ff5f8f", "#ff9a6b"]


def band(k, count):
    """A wide band whose height and turn change along its way"""
    long, wide = 260, 40
    points, faces = [], []
    shift = k / (count - 1)
    for i in range(long + 1):
        u = i / long
        x = -9 + 18 * u
        for j in range(wide + 1):
            v = j / wide - 0.5
            turn = 0.9 * math.sin(2.1 * u * math.pi + shift * 1.9) + shift * 1.1 - 0.5
            lift = 1.35 * math.sin(1.35 * u * math.pi * 1.2 + shift * 1.3 + 0.4) + 1.9 * (shift - 0.5)
            fold = 0.12 * math.sin(7 * v + 5 * u + k)
            points.append((x, 2.6 * v * math.sin(turn) + 0.9 * k - 2.5 + fold, lift + 2.6 * v * math.cos(turn)))
    for i in range(long):
        for j in range(wide):
            a = i * (wide + 1) + j
            faces.append((a, a + 1, a + wide + 2, a + wide + 1))
    mesh = bpy.data.meshes.new(f"Band {k}")
    mesh.from_pydata(points, [], faces)
    mesh.shade_smooth() if hasattr(mesh, "shade_smooth") else [setattr(p, "use_smooth", True) for p in mesh.polygons]
    made = bpy.data.objects.new(f"Band {k}", mesh)
    bpy.context.collection.objects.link(made)
    made.modifiers.new("Thick", "SOLIDIFY").thickness = 0.03
    return made


def make(scene):
    sky(rgb("#070b2c"), rgb("#101a52"), 0.9)
    for k, color in enumerate(COLORS):
        stuff = material(f"Cloth {k}", rgb(color), rough=0.34, sheen=0.5)
        band(k, len(COLORS)).data.materials.append(stuff)
    area((-6, -7, 7), (0, 0, 0), 1400, 5, rgb("#ffe7da"))
    area((7, -5, -3), (0, 0, 0), 500, 4, rgb("#86a7ff"))
    area((0, 8, 6), (0, 0, 0), 700, 6, rgb("#ff9ad0"))
    camera((0, -11, 0.6), (0, 0, 0.1), lens=46)
