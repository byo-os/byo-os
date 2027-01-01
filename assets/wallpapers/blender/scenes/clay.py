"""Green hills under a blue sky, as if someone had made them from clay"""

import math

import bpy
from common import area, ball, camera, chance, cube, material, rgb, sky, sun


def rough(stuff, size, height):
    """Prints of fingers"""
    nodes, links = stuff.node_tree.nodes, stuff.node_tree.links
    noise, bump = nodes.new("ShaderNodeTexNoise"), nodes.new("ShaderNodeBump")
    noise.inputs["Scale"].default_value = size
    bump.inputs["Strength"].default_value = height
    links.new(noise.outputs["Fac"], bump.inputs["Height"])
    links.new(bump.outputs["Normal"], nodes["Principled BSDF"].inputs["Normal"])
    return stuff


def hill(at, size, stuff):
    made = ball("Hill", at, 1, stuff, 128)
    made.scale = size
    return made


def cloud(x, y, z, size, stuff, seed):
    pick = chance(seed)
    for i in range(7):
        t = i / 6 - 0.5
        r = size * (0.62 - abs(t) * 0.7 + pick.uniform(-0.05, 0.08))
        ball("Puff", (x + t * size * 2.6, y + pick.uniform(-0.2, 0.2), z + r * 0.35), r, stuff, 48)


def make(scene):
    sky(rgb("#9fd4f7"), rgb("#3d8fe0"), 0.75)
    greens = [rough(material(f"Green {i}", rgb(c), rough=0.75), 3.2, 0.35) for i, c in enumerate(("#6cc13f", "#57ab38", "#86cf4a", "#3f9142"))]
    white = rough(material("White", rgb("#fbfaf5"), rough=0.8), 2.2, 0.3)
    wall = rough(material("Sky", rgb("#55a5ea"), rough=0.9), 1.1, 0.22)
    cube("Sky", (0, 34, 10), (140, 0.5, 80), wall)
    hill((-7, 17, -3.2), (15, 8, 6.2), greens[3])
    hill((11, 19, -4.2), (17, 8, 6.3), greens[1])
    hill((3.6, 8, -3.9), (13, 8, 5.7), greens[0])
    hill((-9, 4, -4.3), (12, 7.5, 5.3), greens[2])
    cloud(-7, 24, 9.6, 2.3, white, 3)
    cloud(5.4, 25, 12.0, 2.9, white, 8)
    cloud(14.4, 24, 8.6, 1.7, white, 5)
    ball("Sun", (-14.6, 28, 14.2), 2.0, rough(material("Sun", rgb("#ffcf33"), rough=0.6), 2, 0.3))
    trunk = rough(material("Trunk", rgb("#8a5a3c"), rough=0.8), 6, 0.3)
    top = rough(material("Top", rgb("#2f8f4e"), rough=0.75), 4, 0.4)
    for x, y, z, s in ((7.2, 6.2, 1.15, 1.15), (8.7, 7.2, 0.85, 0.8), (-4.6, 15, 2.7, 0.9), (-11.6, 4, 0.95, 1.0)):
        bpy.ops.mesh.primitive_cylinder_add(radius=0.13 * s, depth=1.3 * s, location=(x, y, z + 0.4 * s))
        bpy.context.object.data.materials.append(trunk)
        made = ball("Tree", (x, y, z + 1.6 * s), 0.85 * s, top, 48)
        made.scale = (1, 1, 1.15)
    # A house, and a few sheep
    cube("House", (1.6, 7.0, 2.25), (1.5, 1.2, 1.1), white, 0.12)
    bpy.ops.mesh.primitive_cone_add(vertices=4, radius1=1.35, radius2=0.1, depth=0.95, location=(1.6, 7.0, 3.25), rotation=(0, 0, math.pi / 4))
    roof = bpy.context.object
    roof.data.materials.append(rough(material("Roof", rgb("#e2513f"), rough=0.7), 4, 0.3))
    cube("Door", (1.6, 6.38, 2.05), (0.34, 0.08, 0.6), trunk, 0.05)
    for x in (1.13, 2.07):
        cube("Window", (x, 6.38, 2.4), (0.28, 0.06, 0.28), material("Window", rgb("#ffdf7e"), glow=1.2), 0.04)
    black = material("Black", rgb("#33302f"), rough=0.7)
    for x, y, z, turn in ((-4.9, 0.6, 0.42, 1), (-6.6, 1.4, 0.84, 1), (-3.0, 1.6, 0.2, -1), (4.5, 2.6, 0.72, -1)):
        made = ball("Sheep", (x, y, z + 0.3), 0.36, white, 32)
        made.scale = (1.3, 1, 0.95)
        ball("Head", (x + 0.48 * turn, y - 0.06, z + 0.42), 0.16, black, 24)
        for dx in (-0.24, 0.24):
            for dy in (-0.14, 0.14):
                cube("Leg", (x + dx, y + dy, z - 0.08), (0.08, 0.08, 0.34), black, 0.02)
    sun((math.radians(46), math.radians(-24), 0), 3.6, rgb("#fff1d6"), 6)
    area((10, -12, 12), (0, 6, 2), 900, 8, rgb("#d6e8ff"))
    camera((0, -15, 3.6), (0, 8, 4.1), lens=38)
