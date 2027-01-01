"""Arches and stairs at a calm sea, with a large ball in the evening sun"""

import math

import bpy
from common import around, ball, bumpy, camera, cube, graded, grid, material, rgb, smooth_sides, sun, surface


def arch(x, y, width, height, deep, stuff):
    """A wall with an opening that is round above"""
    made = cube("Arch", (x, y, height / 2), (width, deep, height), stuff)
    w = width * 0.3
    # In one piece, as two would leave a line where they meet
    middle = height * 0.6 + 0.1
    line = [(x - w, -0.1), (x + w, -0.1)] + [(x + w * math.cos(math.pi * i / 64), middle + w * math.sin(math.pi * i / 64)) for i in range(65)]
    count = len(line)
    shape = bpy.data.meshes.new("Hole")
    front, back = ([(a, y + side * deep * 1.5, b) for a, b in line] for side in (-1, 1))
    sides = [(i, i + count, (i + 1) % count + count, (i + 1) % count) for i in range(count)]
    shape.from_pydata(front + back, [], [tuple(range(count)), tuple(range(2 * count - 1, count - 1, -1)), *sides])
    hole = bpy.data.objects.new("Hole", shape)
    bpy.context.scene.collection.objects.link(hole)
    hole.hide_render = True
    cut = made.modifiers.new("Cut", "BOOLEAN")
    cut.operation, cut.object, cut.solver = "DIFFERENCE", hole, "EXACT"
    edge = made.modifiers.new("Round", "BEVEL")
    edge.width, edge.segments, edge.limit_method = 0.025, 3, "ANGLE"


def sea(x, y):
    """Calm, with long waves, and smaller ones close to us"""
    near = 1 / (1 + 0.02 * (y + 40) ** 2 / 40)
    high = 0.07 * math.sin(0.5 * y + 0.16 * x) + 0.05 * math.sin(0.9 * y - 0.3 * x + 1)
    return high + near * 0.05 * math.sin(2.1 * y + 0.8 * x + math.sin(0.7 * x))


def make(scene):
    around("belfast_sunset_puresky.hdr", power=1.0, sun_at=170)
    wet = material("Sea", rgb("#0d3a4c"), rough=0.07)
    wet.node_tree.nodes["Principled BSDF"].inputs["IOR"].default_value = 1.33
    grid("Sea", (420, 380), (420, 760), sea, bumpy(wet, 1.1, 0.12, 6), (0, 185, -0.75))

    def plaster(color, turn=0):
        return surface("beige_wall_001", 2.6, tint=tuple(c * 2.3 for c in rgb(color)), depth=1.7, turn=turn, box=True)

    rose, sand = plaster("#f0b3a6"), plaster("#f7e0c8")
    floor = surface("terrazzo_tiles", 4.2, tint=(2.1, 1.95, 1.85), rough=0.55, box=True)
    cube("Ground", (-1, 1.5, -0.65), (15, 9, 1.5), floor, 0.03)
    for i, (x, y, w, h) in enumerate(((-5.2, 3.6, 3.4, 5.6), (-2.0, 4.6, 3.0, 4.5), (0.9, 5.2, 2.6, 3.5))):
        arch(x, y, w, h, 0.9, (rose, sand, rose)[i])
    for i in range(7):
        cube("Step", (4.1, 1.0 + i * 0.5, 0.1 + 0.16 * (i + 1)), (2.6, 0.5, 0.32 * (i + 1)), sand, 0.015)
    ball("Ball", (-1.6, 0.6, 1.1), 1.0, bumpy(material("Ball", rgb("#e8402f"), rough=0.2, coat=0.5), 3, 0.004, dull=0.16), 128)
    gold = material("Gold", (1.0, 0.72, 0.32), rough=0.12, metal=1.0)
    ball("Small", (0.7, -0.4, 0.42), 0.32, bumpy(gold, 6, 0.0015, dull=0.14), 96)
    ball("On top", (4.1, 4.0, 2.79), 0.45, bumpy(material("Blue", rgb("#2c55b8"), rough=0.35), 40, 0.001, dull=0.2), 96)
    bpy.ops.mesh.primitive_cone_add(radius1=0.55, depth=1.5, location=(2.1, 0.7, 0.85), vertices=128)
    bpy.context.object.data.materials.append(plaster("#3f9f92"))
    smooth_sides(bpy.context.object)
    sun((math.radians(74), 0, math.radians(-100)), 5.0, (1.0, 0.62, 0.34), 0.7)
    camera((0.4, -13.5, 2.5), (-0.3, 2, 2.35), lens=38, blur=5.6, focus=(-1.6, -0.3, 1))
    graded(scene, 1.0)
