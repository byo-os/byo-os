"""What all scenes need: an empty one, materials, lights, a camera, and our logo."""

import math
import random

import bpy
from mathutils import Vector

GREEN, PINK, YELLOW = (0.0, 1.0, 0.0), (1.0, 0.033, 0.133), (1.0, 0.604, 0.0)


def rgb(text):
    """A color as `#rrggbb`, as light"""
    parts = [int(text[i : i + 2], 16) / 255 for i in (1, 3, 5)]
    return tuple(c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in parts)


def empty():
    """Nothing of what Blender begins with"""
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.world = bpy.data.worlds.new("World")
    scene.world.use_nodes = True
    return scene


def material(name, color, rough=0.4, metal=0.0, glass=0.0, glow=0.0, coat=0.0, sheen=0.0):
    made = bpy.data.materials.new(name)
    made.use_nodes = True
    node = made.node_tree.nodes["Principled BSDF"]
    values = {
        "Base Color": (*color, 1),
        "Roughness": rough,
        "Metallic": metal,
        "Transmission Weight": glass,
        "Coat Weight": coat,
        "Sheen Weight": sheen,
        "Emission Color": (*color, 1),
        "Emission Strength": glow,
    }
    for key, value in values.items():
        node.inputs[key].default_value = value
    return made


def put(thing, stuff=None, smooth=True):
    """Give the active object a name and a material."""
    made = bpy.context.object
    made.name = thing
    if stuff:
        made.data.materials.append(stuff)
    if smooth and made.type == "MESH":
        bpy.ops.object.shade_smooth()
    return made


def cube(name, at, size, stuff, round_=0.0, turn=(0, 0, 0)):
    bpy.ops.mesh.primitive_cube_add(size=1, location=at, rotation=turn)
    made = put(name, stuff, smooth=False)
    made.scale = size
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    if round_:
        edge = made.modifiers.new("Round", "BEVEL")
        edge.width, edge.segments, edge.limit_method = round_, 5, "ANGLE"
        bpy.ops.object.shade_smooth()
        made.data.use_auto_smooth = True
    return made


def ball(name, at, radius, stuff, segments=64):
    bpy.ops.mesh.primitive_uv_sphere_add(radius=radius, location=at, segments=segments, ring_count=segments // 2)
    return put(name, stuff)


def area(at, to, power, size, color=(1, 1, 1)):
    """A large lamp that shines from one place to another"""
    bpy.ops.object.light_add(type="AREA", location=at)
    lamp = bpy.context.object
    lamp.data.energy, lamp.data.size, lamp.data.color = power, size, color
    lamp.rotation_euler = (Vector(to) - Vector(at)).to_track_quat("-Z", "Y").to_euler()
    return lamp


def sun(turn, power, color=(1, 1, 1), soft=2.0):
    bpy.ops.object.light_add(type="SUN", rotation=turn)
    lamp = bpy.context.object
    lamp.data.energy, lamp.data.color, lamp.data.angle = power, color, math.radians(soft)
    return lamp


def camera(at, to, lens=50, blur=None, focus=None):
    """`blur` is the f-stop, and `focus` what is sharp then."""
    bpy.ops.object.camera_add(location=at)
    made = bpy.context.object
    made.rotation_euler = (Vector(to) - Vector(at)).to_track_quat("-Z", "Y").to_euler()
    made.data.lens = lens
    if blur:
        made.data.dof.use_dof = True
        made.data.dof.aperture_fstop = blur
        made.data.dof.focus_distance = (Vector(focus or to) - Vector(at)).length
    bpy.context.scene.camera = made
    return made


def sky(low, high, power=1.0):
    """A world that goes from one color at the horizon to another above"""
    tree = bpy.context.scene.world.node_tree
    nodes, links = tree.nodes, tree.links
    place = nodes.new("ShaderNodeTexCoord")
    parts = nodes.new("ShaderNodeSeparateXYZ")
    ramp = nodes.new("ShaderNodeValToRGB")
    ramp.color_ramp.elements[0].color = (*low, 1)
    ramp.color_ramp.elements[1].color = (*high, 1)
    ramp.color_ramp.elements[1].position = 0.6
    links.new(place.outputs["Generated"], parts.inputs[0])
    links.new(parts.outputs["Z"], ramp.inputs[0])
    back = nodes["Background"]
    links.new(ramp.outputs[0], back.inputs[0])
    back.inputs[1].default_value = power
    return ramp


# The letters of our logo, with the numbers of `libs/scenes/src/logo.rs`: points, or the three of a curve. The first
# outline of each letter is the outer one, and the others are holes.
LETTERS = [
    [
        [(53, 53), (195, 53), (262, 53, 296, 92, 296, 148), (296, 183, 281, 207, 256, 222),
         (302, 230, 330, 261, 330, 309), (330, 374, 282, 415, 208, 415), (53, 415)],
        [(150, 128), (150, 191), (168, 191), (196, 191, 209, 180, 209, 159), (209, 139, 197, 128, 168, 128)],
        [(150, 267), (150, 341), (174, 341), (217, 341, 235, 330, 235, 304), (235, 279, 215, 267, 174, 267)],
    ],
    [[(310, 53), (408, 53), (473, 177), (535, 53), (634, 53), (440, 415), (344, 415), (426, 262)]],
    [[("ring", 789.5, 234, 181.5, 181)], [("ring", 789.5, 234, 92.5, 95)]],
]


def outline(parts, steps=24):
    points = []
    for part in parts:
        if part[0] == "ring":
            _, x, y, w, h = part
            all_ = (2 * math.pi * i / (steps * 4) for i in range(steps * 4))
            points += [(x + w * math.cos(a), y + h * math.sin(a)) for a in all_]
        elif len(part) == 2:
            points.append(part)
        else:
            (ax, ay), (bx, by, cx, cy, dx, dy) = points[-1], part
            for i in range(1, steps + 1):
                t = i / steps
                k = ((1 - t) ** 3, 3 * t * (1 - t) ** 2, 3 * t * t * (1 - t), t**3)
                points.append((k[0] * ax + k[1] * bx + k[2] * cx + k[3] * dx,
                               k[0] * ay + k[1] * by + k[2] * cy + k[3] * dy))
    return [((x - 53) / 362, (415 - y) / 362) for x, y in points]


def letter(i, stuff, deep=0.3, round_=0.03):
    """One of the three letters, 1 high, standing upright with its middle at 0"""
    data = bpy.data.curves.new(f"Letter {i}", "CURVE")
    data.dimensions, data.fill_mode = "2D", "BOTH"
    data.extrude, data.bevel_depth, data.bevel_resolution = deep / 2 - round_, round_, 8
    data.offset = -round_
    rings = [outline(ring) for ring in LETTERS[i]]
    across = [x for x, _ in rings[0]]
    middle = (min(across) + max(across)) / 2
    for ring in rings:
        line = data.splines.new("POLY")
        line.points.add(len(ring) - 1)
        line.use_cyclic_u = True
        for point, (x, y) in zip(line.points, ring):
            point.co = (x - middle, y - 0.5, 0, 1)
    made = bpy.data.objects.new(f"Letter {i}", data)
    made.data.materials.append(stuff)
    made.rotation_euler = (math.pi / 2, 0, 0)
    bpy.context.collection.objects.link(made)
    return made


def chance(seed):
    return random.Random(seed)
