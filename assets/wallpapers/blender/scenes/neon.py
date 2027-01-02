"""Our three letters as a neon sign on a wall of bricks at night"""

import math

import bpy
from common import GREEN, PINK, YELLOW, area, camera, graded, material, sky, surface
from filled import line, rings_of

# How far the tubes are from the wall, and how thick
AWAY, THICK = 0.11, 0.0165


def gas(name, color):
    """Glass with light in it. Its middle is so bright that it looks almost white, but what it shines on gets its color."""
    made = material(name, (0.02, 0.02, 0.02), rough=0.04, coat=1.0)
    nodes, links = made.node_tree.nodes, made.node_tree.links
    main = nodes["Principled BSDF"]
    edge, ramp = nodes.new("ShaderNodeLayerWeight"), nodes.new("ShaderNodeValToRGB")
    edge.inputs[0].default_value = 0.5
    pale = tuple(0.62 * c + 0.38 for c in color)
    for at, one in zip(ramp.color_ramp.elements, (pale, color)):
        at.color = (*one, 1)
    ramp.color_ramp.elements[0].position, ramp.color_ramp.elements[1].position = 0.1, 0.62
    path, which, much = nodes.new("ShaderNodeLightPath"), nodes.new("ShaderNodeMix"), nodes.new("ShaderNodeMapRange")
    which.data_type = "RGBA"
    which.inputs[6].default_value = (*color, 1)
    links.new(edge.outputs["Facing"], ramp.inputs[0])
    links.new(path.outputs["Is Camera Ray"], which.inputs[0])
    links.new(ramp.outputs[0], which.inputs[7])
    links.new(which.outputs[2], main.inputs["Emission Color"])
    much.inputs[3].default_value, much.inputs[4].default_value = 16, 3.4
    links.new(path.outputs["Is Camera Ray"], much.inputs[0])
    links.new(much.outputs[0], main.inputs["Emission Strength"])
    return made


def tube(ring, x, start, light, black, metal):
    """Once around, with both ends bent back to the wall, where they are painted black"""
    count = len(ring)
    way = [ring[(start + k) % count] for k in range(2, count - 1)]
    path = [(p.x + x, -AWAY, p.y) for p in way]
    first, last = path[0], path[-1]
    line([(first[0], -0.045, first[2]), (first[0], -AWAY * 0.8, first[2]), *path, (last[0], -AWAY * 0.8, last[2]), (last[0], -0.045, last[2])], THICK, light)
    for end in (first, last):
        line([(end[0], 0.0, end[2]), (end[0], -0.07, end[2])], THICK * 1.25, black)
        line([(end[0], 0.0, end[2]), (end[0], -0.012, end[2])], THICK * 2.2, metal)
    # Clips that hold it
    for k in range(1, 4 if count > 90 else 3):
        p = way[len(way) * k // (4 if count > 90 else 3)]
        line([(p.x + x, 0, p.y), (p.x + x, -AWAY + THICK, p.y)], 0.004, metal)
        bpy.ops.mesh.primitive_torus_add(location=(p.x + x, -AWAY, p.y), major_radius=THICK * 1.12, minor_radius=0.0025)
        made = bpy.context.object
        near = way[min(len(way) * k // 4 + 2, len(way) - 1)]
        made.rotation_euler = (0, math.atan2(near.x - p.x, near.y - p.y), 0)
        made.data.materials.append(metal)
    return first, last


def make(scene):
    sky((0.010, 0.013, 0.026), (0.016, 0.02, 0.045), 0.5)
    bpy.ops.mesh.primitive_plane_add(size=1, rotation=(math.pi / 2, 0, 0))
    wall = bpy.context.object
    wall.scale = (16, 10, 1)
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    wall.data.materials.append(surface("dark_brick_wall", 2.1, depth=1.6, rough=0.8))
    black = material("Paint", (0.006, 0.006, 0.007), rough=0.35)
    metal = material("Metal", (0.5, 0.5, 0.52), rough=0.35, metal=1.0)
    rubber = material("Cable", (0.012, 0.012, 0.014), rough=0.45)
    ends = []
    for i, (color, x) in enumerate(zip((GREEN, PINK, YELLOW), (-1.12, 0.0, 1.17))):
        light = gas(f"Gas {i}", color)
        for ring in rings_of(i, 0.02, -0.035):
            # It begins at the bottom, where one notices it least.
            low = min(range(len(ring)), key=lambda k: (round(ring[k].y, 2), abs(ring[k].x)))
            ends.append(tube(ring, x, low, light, black, metal))
    # Cables from one letter to the next, and down to where the current comes from
    outer = [ends[0], ends[3], ends[4]]
    for (_, a), (b, _) in zip(outer, outer[1:]):
        middle = ((a[0] + b[0]) / 2, -0.02, min(a[2], b[2]) - 0.16)
        line([(a[0], -0.02, a[2]), (a[0] + 0.03, -0.02, a[2] - 0.08), middle, (b[0] - 0.03, -0.02, b[2] - 0.08), (b[0], -0.02, b[2])], 0.008, rubber)
    at = outer[2][1]
    line([(at[0], -0.02, at[2]), (at[0] + 0.02, -0.02, at[2] - 0.2), (at[0] + 0.3, -0.016, at[2] - 0.5), (at[0] + 0.34, -0.016, -5)], 0.008, rubber)
    # A bit of a street lamp from far away
    area((-7, -5, 6), (0, 0, 0), 26, 1.5, (1.0, 0.62, 0.32))
    camera((-1.25, -5.1, -0.55), (0.06, 0, -0.02), lens=42, blur=3.5, focus=(0, -AWAY, 0))
    graded(scene, glow=0.28, size=0.7)
