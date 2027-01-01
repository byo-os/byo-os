"""Glass marbles with colored swirls on a dark table"""

import math

import bpy
from common import area, ball, camera, chance, cube, material, rgb, sky

PAIRS = [("#00d45a", "#eafff0"), ("#ff2f5d", "#ffe3ea"), ("#ffb400", "#fff4cf"), ("#1e8bff", "#dff0ff"), ("#9a4dff", "#f0e2ff"), ("#ff6a2b", "#ffe8d9")]


def ribbon(at, radius, turn, stuff):
    """A twisted band in the middle of a marble"""
    points, faces, long, wide = [], [], 48, 6
    for i in range(long + 1):
        t = i / long * 2 - 1
        half = 0.36 * radius * math.sqrt(max(0.0, 1 - t * t)) * 0.95
        a = t * 2.4 + turn
        for j in range(wide + 1):
            v = (j / wide * 2 - 1) * half
            points.append((v * math.cos(a), v * math.sin(a), t * radius * 0.84))
    for i in range(long):
        for j in range(wide):
            k = i * (wide + 1) + j
            faces.append((k, k + 1, k + wide + 2, k + wide + 1))
    mesh = bpy.data.meshes.new("Ribbon")
    mesh.from_pydata(points, [], faces)
    for face in mesh.polygons:
        face.use_smooth = True
    made = bpy.data.objects.new("Ribbon", mesh)
    made.location, made.rotation_euler = at, (turn, turn * 1.7, turn * 0.6)
    made.data.materials.append(stuff)
    made.modifiers.new("Thick", "SOLIDIFY").thickness = 0.05 * radius
    bpy.context.collection.objects.link(made)


def make(scene):
    sky(rgb("#1a1c2b"), rgb("#3a3f60"), 0.5)
    cube("Table", (0, 0, -0.05), (80, 80, 0.1), material("Table", rgb("#20222f"), rough=0.28))
    glass = material("Glass", (0.97, 0.99, 1.0), rough=0.0, glass=1.0)
    colors = [material(f"Swirl {i}", rgb(a), rough=0.35, glow=0.5) for i, (a, _) in enumerate(PAIRS)]
    pick, all_ = chance(21), []
    for _ in range(9000):
        r = pick.choice((0.42, 0.55, 0.55, 0.72, 0.95))
        x, y = pick.uniform(-8.5, 8.5), pick.uniform(-4, 9)
        if all(math.hypot(x - a, y - b) > 2 * math.sqrt(r * s) + 0.02 for a, b, s in all_):
            all_.append((x, y, r))
        if len(all_) == 46:
            break
    for i, (x, y, r) in enumerate(all_):
        ball("Marble", (x, y, r), r, glass, 96)
        for k in range(1 + i % 2):
            ribbon((x, y, r), r, pick.uniform(0, 6) + k * 1.57, colors[(i + 2 * k) % len(colors)])
    area((-5, 3, 7), (0, 1, 0), 900, 3, rgb("#fff0dd"))
    area((7, 7, 4), (0, 1, 0), 700, 4, rgb("#9fb8ff"))
    area((0, -8, 7), (0, 1, 0), 260, 6)
    camera((0, -8.6, 4.6), (0, 1.0, 0.4), lens=42, blur=2.4, focus=(0, -0.6, 0.6))
