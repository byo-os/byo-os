"""Floats of our three letters in a pool on a hot day, as one sees them from a balcony"""

import math

import bpy
from common import GREEN, PINK, around, bumpy, camera, clear_shadow, cube, graded, material, rgb, soft
from floats import drops, float_of, handle, valve
from water import pool

# One letter is about 2 meters high, so most people can stand here.
DEEP = 0.5
SUN = 128
# Where the handles of each letter are, from its middle
HANDLES = [[(-0.5, 0.0), (0.5, -0.22)], [(-0.27, 0.12), (0.2, -0.05)], [(-0.5, -0.12), (0.5, 0.12)]]
# And where air goes in
VALVES = [(-0.2, 0.36), (-0.2, -0.36), (0.16, 0.34)]


def tiles():
    """Small ones of glass, in a few blues"""
    made = material("Tiles", (0.2, 0.6, 0.75), rough=0.25)
    nodes, links = made.node_tree.nodes, made.node_tree.links
    main = nodes["Principled BSDF"]
    place, brick, bump = nodes.new("ShaderNodeTexCoord"), nodes.new("ShaderNodeTexBrick"), nodes.new("ShaderNodeBump")
    brick.offset = 0
    for key, value in (("Scale", 1.0), ("Brick Width", 0.052), ("Row Height", 0.052), ("Mortar Size", 0.0028), ("Mortar Smooth", 0.2)):
        brick.inputs[key].default_value = value
    brick.inputs["Color1"].default_value = (*rgb("#22a0cc"), 1)
    brick.inputs["Color2"].default_value = (*rgb("#5cc8e4"), 1)
    brick.inputs["Mortar"].default_value = (*rgb("#dff1f2"), 1)
    bump.inputs["Distance"].default_value, bump.invert = 0.002, True
    links.new(place.outputs["Object"], brick.inputs["Vector"])
    links.new(brick.outputs["Color"], main.inputs["Base Color"])
    links.new(brick.outputs["Fac"], bump.inputs["Height"])
    links.new(bump.outputs[0], main.inputs["Normal"])
    return made


def make(scene):
    around("kloofendal_43d_clear_puresky.hdr", power=0.78, sun_at=SUN)
    cube("Ground", (0, 0, -DEEP - 0.05), (24, 24, 0.1), tiles())
    white = soft(material("White", (0.84, 0.85, 0.85), rough=0.34), 0.3, 0.01)
    rope = bumpy(material("Rope", (0.80, 0.80, 0.77), rough=0.75), 420, 0.0006)
    clear = material("Clear", (0.9, 0.95, 0.95), rough=0.15, glass=0.7)
    wet = material("Drop", (1, 1, 1), rough=0.0, glass=1.0)
    wet.node_tree.nodes["Principled BSDF"].inputs["IOR"].default_value = 1.333
    # Otherwise, they would be dark, as light only gets through them by chance.
    clear_shadow(wet, (1, 1, 1))
    places = [(-1.22, 0.14, 0.16), (0.0, -0.1, -0.1), (1.22, 0.16, 0.25)]
    made = []
    for i, color in enumerate((GREEN, PINK, (1.0, 0.68, 0.005))):
        vinyl = material(f"Vinyl {i}", tuple(0.015 + 0.8 * c for c in color), rough=0.25, coat=0.25)
        made.append(float_of(i, bumpy(soft(vinyl, 0.22, 0.05), 7, 0.0012, 2, dull=0.14)))
    edge = []
    for (_, rings), (x, y, turn) in zip(made, places):
        for p in rings[0][::3]:
            edge.append((x + p.x * math.cos(turn) - p.y * math.sin(turn), y + p.x * math.sin(turn) + p.y * math.cos(turn)))
    _, high = pool(9, DEEP, SUN, 43, 0.06, 1.3, 0.085, around=(edge, 0.0035, 0.16))
    for i, ((one, rings), (x, y, turn)) in enumerate(zip(made, places)):
        for spot in HANDLES[i]:
            handle(one, rings[0], *spot, white, rope)
        valve(one, *VALVES[i], clear, white)
        drops(one, 300, wet, i)
        # They are light, so most of them is above the water.
        one.location = (x, y, 0.058 + high(x, y))
        one.rotation_euler = (0.03 * (i - 1), 0.02, turn)
    camera((0.0, -3.1, 3.6), (0.0, -0.03, 0.0), lens=45)
    graded(scene)
