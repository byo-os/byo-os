"""What all scenes need: an empty one, materials, lights, a camera, and our logo."""

import math
import os
import pathlib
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
        smooth_sides(made)
    return made


def smooth_sides(made):
    """Round where it is round, with sharp edges where it isn't"""
    for face in made.data.polygons:
        face.use_smooth = True
    # Newer ones than 4.0 do this by themselves for a material with sharp edges.
    if hasattr(made.data, "use_auto_smooth"):
        made.data.use_auto_smooth = True
    else:
        made.data.set_sharp_from_angle(angle=math.radians(30))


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


# What others have photographed, which `make.sh` gets: see `photos.txt`


def photo(name):
    return str(pathlib.Path(os.environ["BYO_PHOTOS"]) / name)


def picture(nodes, name, is_color=False):
    made = nodes.new("ShaderNodeTexImage")
    made.image = bpy.data.images.load(photo(name), check_existing=True)
    if not is_color:
        made.image.colorspace_settings.name = "Non-Color"
    return made


# Where the sun is in photos of a whole sky, in degrees
SUNS = {"kloofendal_48d_partly_cloudy_puresky.hdr": -34.2, "kloofendal_43d_clear_puresky.hdr": -36.1, "belfast_sunset_puresky.hdr": -37.7}


def around(name, turn=0.0, power=1.0, sun_at=None):
    """Light from all sides as it was at a real place. `sun_at` is the direction that its sun should be in: 0 is to the right, and 90 is to the back."""
    if sun_at is not None:
        turn = SUNS[name] - sun_at
    tree = bpy.context.scene.world.node_tree
    nodes, links = tree.nodes, tree.links
    place, move, light = (nodes.new(f"ShaderNode{n}") for n in ("TexCoord", "Mapping", "TexEnvironment"))
    light.image = bpy.data.images.load(photo(name), check_existing=True)
    move.inputs["Rotation"].default_value = (0, 0, math.radians(turn))
    links.new(place.outputs["Generated"], move.inputs[0])
    links.new(move.outputs[0], light.inputs[0])
    back = nodes["Background"]
    links.new(light.outputs[0], back.inputs[0])
    back.inputs[1].default_value = power


def surface(name, size, tint=None, rough=None, depth=1.0, turn=0.0, much=1.0, box=False):
    """A scanned surface, whose picture is so many meters wide. `tint` changes its color, and `rough` how dull it is. Things with
    several sides need `box`, or else it is stretched on some of them."""
    made = bpy.data.materials.new(name)
    made.use_nodes = True
    nodes, links = made.node_tree.nodes, made.node_tree.links
    main = nodes["Principled BSDF"]
    place, move = nodes.new("ShaderNodeTexCoord"), nodes.new("ShaderNodeMapping")
    move.inputs["Scale"].default_value = (1 / size,) * 3
    move.inputs["Rotation"].default_value = (0, 0, math.radians(turn))
    links.new(place.outputs["Object"], move.inputs[0])
    color, dull, bumps = picture(nodes, f"{name}_diff.jpg", True), picture(nodes, f"{name}_rough.jpg"), picture(nodes, f"{name}_nor_gl.jpg")
    for one in (color, dull, bumps):
        links.new(move.outputs[0], one.inputs[0])
        if box:
            one.projection, one.projection_blend = "BOX", 0.15
    out = color.outputs[0]
    if tint:
        mix = nodes.new("ShaderNodeMix")
        mix.data_type, mix.blend_type = "RGBA", "MULTIPLY"
        mix.inputs[0].default_value = much
        mix.inputs[7].default_value = (*tint, 1)
        links.new(out, mix.inputs[6])
        out = mix.outputs[2]
    links.new(out, main.inputs["Base Color"])
    amount = nodes.new("ShaderNodeMath")
    amount.operation, amount.use_clamp = "MULTIPLY", True
    amount.inputs[1].default_value = 1.0 if rough is None else rough
    links.new(dull.outputs[0], amount.inputs[0])
    links.new(amount.outputs[0], main.inputs["Roughness"])
    normal = nodes.new("ShaderNodeNormalMap")
    normal.inputs["Strength"].default_value = depth
    links.new(bumps.outputs[0], normal.inputs["Color"])
    links.new(normal.outputs[0], main.inputs["Normal"])
    return made


def bumpy(stuff, size, height, detail=3.0, dull=0.0):
    """Nothing real is perfectly even. `dull` makes it less shiny in some places, as dust and fingers do."""
    nodes, links = stuff.node_tree.nodes, stuff.node_tree.links
    main = nodes["Principled BSDF"]
    place, noise, bump = nodes.new("ShaderNodeTexCoord"), nodes.new("ShaderNodeTexNoise"), nodes.new("ShaderNodeBump")
    noise.inputs["Scale"].default_value, noise.inputs["Detail"].default_value = size, detail
    bump.inputs["Strength"].default_value, bump.inputs["Distance"].default_value = 1.0, height
    links.new(place.outputs["Object"], noise.inputs["Vector"])
    links.new(noise.outputs[0], bump.inputs["Height"])
    links.new(bump.outputs[0], main.inputs["Normal"])
    if dull:
        spread, other = nodes.new("ShaderNodeMapRange"), nodes.new("ShaderNodeTexNoise")
        other.inputs["Scale"].default_value, other.inputs["Detail"].default_value = size * 0.35, 8
        base = main.inputs["Roughness"].default_value
        spread.inputs[1].default_value, spread.inputs[2].default_value = 0.35, 0.75
        spread.inputs[3].default_value, spread.inputs[4].default_value = base, base + dull
        links.new(place.outputs["Object"], other.inputs["Vector"])
        links.new(other.outputs[0], spread.inputs[0])
        links.new(spread.outputs[0], main.inputs["Roughness"])
    return stuff


def soft(stuff, much, far):
    """Light gets into it, as into vinyl and wax."""
    main = stuff.node_tree.nodes["Principled BSDF"]
    main.inputs["Subsurface Weight"].default_value = much
    main.inputs["Subsurface Radius"].default_value = (1.0, 0.8, 0.55)
    main.inputs["Subsurface Scale"].default_value = far
    return stuff


def grid(name, size, count, height, stuff, at=(0, 0, 0)):
    """A smooth surface whose height is a function of the place"""
    (wide, deep), (nx, ny) = size, count
    points = []
    for j in range(ny + 1):
        for i in range(nx + 1):
            x, y = (i / nx - 0.5) * wide, (j / ny - 0.5) * deep
            points.append((x, y, height(x, y)))
    faces = [(k, k + 1, k + nx + 2, k + nx + 1) for j in range(ny) for k in range(j * (nx + 1), j * (nx + 1) + nx)]
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(points, [], faces)
    for face in mesh.polygons:
        face.use_smooth = True
    made = bpy.data.objects.new(name, mesh)
    made.location = at
    made.data.materials.append(stuff)
    bpy.context.collection.objects.link(made)
    return made


def clear_shadow(stuff, color):
    """Light goes straight through it to what is behind, or it would be dark there."""
    nodes, links = stuff.node_tree.nodes, stuff.node_tree.links
    clear, path, mix = (nodes.new(f"ShaderNode{n}") for n in ("BsdfTransparent", "LightPath", "MixShader"))
    clear.inputs[0].default_value = (*color, 1)
    links.new(path.outputs["Is Shadow Ray"], mix.inputs[0])
    links.new(nodes["Principled BSDF"].outputs[0], mix.inputs[1])
    links.new(clear.outputs[0], mix.inputs[2])
    links.new(mix.outputs[0], nodes["Material Output"].inputs[0])
    return stuff


def graded(scene, colorful=1.12, glow=0.0, size=0.6, least=1.0):
    """As a photo is developed: full colors, and with `glow`, very bright things shine a bit over what is next to them."""
    # Others turn yellow into orange, and pink into red. Before Blender 4.2, there is none that doesn't.
    try:
        scene.view_settings.view_transform = "Khronos PBR Neutral"
    except TypeError:
        scene.view_settings.view_transform = "Standard"
    scene.view_settings.look = "None"
    if hasattr(scene, "compositing_node_group"):
        tree = bpy.data.node_groups.new("Lens", "CompositorNodeTree")
        tree.interface.new_socket("Image", in_out="OUTPUT", socket_type="NodeSocketColor")
        scene.compositing_node_group = tree
        end = tree.nodes.new("NodeGroupOutput")
    else:
        scene.use_nodes = True
        tree = scene.node_tree
        tree.nodes.clear()
        end = tree.nodes.new("CompositorNodeComposite")
    last = tree.nodes.new("CompositorNodeRLayers").outputs["Image"]
    if glow:
        glare = tree.nodes.new("CompositorNodeGlare")
        if "Strength" in glare.inputs:
            glare.inputs["Type"].default_value = "Bloom"
            glare.inputs["Quality"].default_value = "High"
            for key, value in (("Strength", glow), ("Size", size), ("Threshold", least)):
                glare.inputs[key].default_value = value
        else:
            glare.glare_type, glare.quality, glare.size = "FOG_GLOW", "HIGH", 9
            glare.mix, glare.threshold = glow - 1, least
        tree.links.new(last, glare.inputs["Image"])
        last = glare.outputs["Image"]
    color = tree.nodes.new("CompositorNodeHueSat")
    color.inputs["Saturation"].default_value = colorful
    tree.links.new(last, color.inputs["Image"])
    tree.links.new(color.outputs["Image"], end.inputs[0])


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
