"""A field of dark metal columns with lamps between them, where three colors meet"""

import math

import bpy
from common import GREEN, PINK, YELLOW, area, around, bumpy, camera, chance, graded, material, rgb, smooth_sides


def brushed():
    """Dark aluminum with the marks of a tool, a bit different on each"""
    made = material("Metal", rgb("#3a3d47"), rough=0.3, metal=1.0)
    nodes, links = made.node_tree.nodes, made.node_tree.links
    main = nodes["Principled BSDF"]
    place, which, move, noise, rough, bump = (nodes.new(f"ShaderNode{n}") for n in ("TexCoord", "ObjectInfo", "Mapping", "TexNoise", "MapRange", "Bump"))
    main.inputs["Anisotropic"].default_value = 0.5
    move.inputs["Scale"].default_value = (2.5, 130, 1)
    noise.inputs["Scale"].default_value, noise.inputs["Detail"].default_value = 1.0, 4
    rough.inputs[3].default_value, rough.inputs[4].default_value = 0.2, 0.46
    bump.inputs["Strength"].default_value, bump.inputs["Distance"].default_value = 0.25, 0.002
    links.new(place.outputs["Object"], move.inputs[0])
    links.new(which.outputs["Location"], move.inputs["Location"])
    links.new(move.outputs[0], noise.inputs["Vector"])
    links.new(noise.outputs[0], rough.inputs[0])
    links.new(rough.outputs[0], main.inputs["Roughness"])
    links.new(noise.outputs[0], bump.inputs["Height"])
    links.new(bump.outputs[0], main.inputs["Normal"])
    return made


def lamp(name, color):
    """Frosted acrylic with a light below: brightest in the middle, and its own color at the edges"""
    made = material(name, tuple(0.02 + 0.5 * c for c in color), rough=0.28, coat=0.4)
    nodes, links = made.node_tree.nodes, made.node_tree.links
    main = nodes["Principled BSDF"]
    place, far, ramp = (nodes.new(f"ShaderNode{n}") for n in ("TexCoord", "VectorMath", "MapRange"))
    flat = nodes.new("ShaderNodeVectorMath")
    flat.operation, far.operation = "MULTIPLY", "LENGTH"
    flat.inputs[1].default_value = (1, 1, 0)
    links.new(place.outputs["Object"], flat.inputs[0])
    links.new(flat.outputs[0], far.inputs[0])
    links.new(far.outputs["Value"], ramp.inputs[0])
    ramp.inputs[1].default_value, ramp.inputs[2].default_value = 0.0, 0.56
    ramp.inputs[3].default_value, ramp.inputs[4].default_value = 1.15, 0.3
    main.inputs["Emission Color"].default_value = (*color, 1)
    links.new(ramp.outputs[0], main.inputs["Emission Strength"])
    return made


def make(scene):
    around("studio_small_09.hdr", 200, 0.12)
    pick = chance(12)
    dark = brushed()
    centers = ((-4.5, 1.0, GREEN), (0.6, 4.6, PINK), (4.8, 0.0, YELLOW))
    bpy.ops.mesh.primitive_cylinder_add(vertices=6, radius=0.56, depth=3)
    first = bpy.context.object
    edge = first.modifiers.new("Round", "BEVEL")
    edge.width, edge.segments, edge.limit_method = 0.022, 4, "ANGLE"
    smooth_sides(first)
    first.data.materials.append(dark)
    lit = []
    for i, (*_, color) in enumerate(centers):
        mesh = first.data.copy()
        mesh.materials[0] = lamp(f"Lamp {i}", color)
        lit.append(mesh)
    for j in range(-9, 24):
        for i in range(-18, 19):
            x, y = i * 1.0 + (j % 2) * 0.5, j * 0.87
            near = [math.exp(-((x - a) ** 2 + (y - b) ** 2) / 5.5) for a, b, _ in centers]
            z = 0.45 * math.sin(x * 0.55) * math.cos(y * 0.5) + pick.uniform(-0.2, 0.2) + 0.5 * max(near)
            made = first.copy()
            # Machines put them there, but not perfectly.
            made.location = (x, y, z - 1.5)
            made.rotation_euler = (pick.uniform(-0.012, 0.012), pick.uniform(-0.012, 0.012), pick.randrange(6) * math.pi / 3)
            best = max(range(3), key=near.__getitem__)
            if pick.random() < near[best] * 0.42:
                made.data = lit[best]
            bpy.context.collection.objects.link(made)
    bpy.data.objects.remove(first)
    area((1, 13, 7), (0, 2, 0), 1300, 4, rgb("#9fb0ff"))
    area((-9, -4, 7), (0, 2, 0), 110, 3, rgb("#ffe6d0"))
    camera((0, -9.5, 7.2), (0, 2.1, 0), lens=38, blur=0.9, focus=(0, 0.6, 0.3))
    graded(scene, glow=0.35, size=0.6)
