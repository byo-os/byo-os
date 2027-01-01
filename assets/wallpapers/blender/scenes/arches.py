"""Arches and stairs at a calm sea, with a large ball in the evening sun"""

import math

import bpy
from common import area, ball, camera, cube, material, rgb, sky, sun


def arch(x, y, width, height, deep, stuff):
    """A wall with an opening that is round above"""
    made = cube("Arch", (x, y, height / 2), (width, deep, height), stuff)
    w = width * 0.3
    hole = cube("Hole", (x, y, height * 0.3), (2 * w, deep * 3, height * 0.6 + 0.2), stuff)
    bpy.ops.mesh.primitive_cylinder_add(radius=w, depth=deep * 3, location=(x, y, height * 0.6 + 0.1), rotation=(math.pi / 2, 0, 0), vertices=128)
    top = bpy.context.object
    for other in (hole, top):
        cut = made.modifiers.new("Cut", "BOOLEAN")
        cut.operation, cut.object, cut.solver = "DIFFERENCE", other, "EXACT"
        other.hide_render = True
    edge = made.modifiers.new("Round", "BEVEL")
    edge.width, edge.segments, edge.limit_method = 0.04, 3, "ANGLE"


def make(scene):
    sky(rgb("#ffb48f"), rgb("#7f9be0"), 1.0)
    sea = material("Sea", rgb("#2b6f8f"), rough=0.06)
    nodes, links = sea.node_tree.nodes, sea.node_tree.links
    noise, bump = nodes.new("ShaderNodeTexNoise"), nodes.new("ShaderNodeBump")
    noise.inputs["Scale"].default_value, bump.inputs["Strength"].default_value = 26, 0.05
    links.new(noise.outputs["Fac"], bump.inputs["Height"])
    links.new(bump.outputs["Normal"], nodes["Principled BSDF"].inputs["Normal"])
    cube("Sea", (0, 200, -0.35), (900, 900, 0.1), sea)
    rose = material("Rose", rgb("#f2a79b"), rough=0.85)
    sand = material("Sand", rgb("#f7d8b9"), rough=0.9)
    cream = material("Cream", rgb("#fdeee0"), rough=0.8)
    cube("Ground", (-1, 1.5, -0.15), (15, 9, 0.5), cream, 0.05)
    for i, (x, y, w, h) in enumerate(((-5.2, 3.6, 3.4, 5.6), (-2.0, 4.6, 3.0, 4.5), (0.9, 5.2, 2.6, 3.5))):
        arch(x, y, w, h, 0.9, (rose, sand, rose)[i])
    for i in range(7):
        cube("Step", (4.1, 1.0 + i * 0.5, 0.1 + 0.16 * (i + 1)), (2.6, 0.5, 0.32 * (i + 1)), sand, 0.02)
    ball("Ball", (-1.6, 0.6, 1.1), 1.0, material("Ball", rgb("#ff5a4e"), rough=0.25, coat=0.5), 96)
    ball("Small", (0.7, -0.4, 0.42), 0.32, material("Gold", rgb("#ffcf6b"), rough=0.15, metal=1.0), 64)
    ball("On top", (4.1, 4.0, 2.86), 0.45, material("Blue", rgb("#3f6fd8"), rough=0.3), 64)
    bpy.ops.mesh.primitive_cone_add(radius1=0.55, depth=1.5, location=(2.1, 0.7, 0.85), vertices=96)
    bpy.context.object.data.materials.append(material("Cone", rgb("#4fb3a5"), rough=0.5))
    bpy.ops.object.shade_smooth()
    bpy.context.object.data.use_auto_smooth = True
    sun((math.radians(62), 0, math.radians(-52)), 4.6, rgb("#ffb37a"), 1.5)
    area((-6, -10, 8), (0, 2, 1), 700, 8, rgb("#c7d2ff"))
    camera((0.4, -13.5, 3.0), (-0.3, 2, 2.2), lens=38)
