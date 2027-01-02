"""Heavy silk that lies in folds, dark blue to pink"""

import math

from common import area, around, camera, graded, grid, material, rgb
from mathutils import Vector, noise

COLORS = ["#0a1550", "#1d3fd1", "#5a52e8", "#c23fb4", "#ff5f8f", "#ff9a6b"]


def folds(x, y):
    """Long folds that run from one corner to the other, join and part, with small creases where they bend"""
    along, across = 0.86 * x + 0.5 * y, -0.5 * x + 0.86 * y
    bend = noise.noise(Vector((along * 0.22, across * 0.28, 1.7))) * 2.1
    bend += noise.noise(Vector((along * 0.5, across * 0.6, 4.2))) * 0.5
    way = across * 1.25 + bend
    # Folds are narrow above and wide below.
    wave = math.sin(way * 1.5)
    high = 0.62 * (1 - math.sqrt(0.02 + (0.5 - 0.5 * wave) ** 1.5)) + 0.18 * math.sin(way * 3.3 + along * 0.35)
    small = noise.noise(Vector((along * 0.9, way * 2.6, 9.0))) * 0.075
    tiny = noise.noise(Vector((along * 2.4, way * 6.5, 3.0))) * 0.012
    return high * (0.75 + 0.45 * noise.noise(Vector((along * 0.3, way * 0.4, 7.0)))) + small + tiny


def silk():
    """Threads that lie next to each other, so what it reflects is long and thin"""
    made = material("Silk", rgb(COLORS[0]), rough=0.34, sheen=0.25)
    nodes, links = made.node_tree.nodes, made.node_tree.links
    main = nodes["Principled BSDF"]
    main.inputs["Anisotropic"].default_value = 0.7
    main.inputs["Specular IOR Level"].default_value = 0.85
    place, parts, wide, ramp = (nodes.new(f"ShaderNode{n}") for n in ("TexCoord", "SeparateXYZ", "MapRange", "ValToRGB"))
    links.new(place.outputs["Object"], parts.inputs[0])
    links.new(parts.outputs["X"], wide.inputs[0])
    wide.inputs[1].default_value, wide.inputs[2].default_value = -5.2, 5.2
    links.new(wide.outputs[0], ramp.inputs[0])
    all_ = ramp.color_ramp.elements
    while len(all_) < len(COLORS):
        all_.new(0.5)
    for i, color in enumerate(COLORS):
        all_[i].position, all_[i].color = i / (len(COLORS) - 1), (*rgb(color), 1)
    links.new(ramp.outputs[0], main.inputs["Base Color"])
    # The weave, which one only sees close up
    sums = None
    for turn in (0.0, math.pi / 2):
        move, wave = nodes.new("ShaderNodeMapping"), nodes.new("ShaderNodeTexWave")
        move.inputs["Rotation"].default_value = (0, 0, turn)
        wave.inputs["Scale"].default_value = 52 if turn else 38
        wave.inputs["Distortion"].default_value, wave.inputs["Detail Scale"].default_value = 0.5, 2
        links.new(place.outputs["Object"], move.inputs[0])
        links.new(move.outputs[0], wave.inputs[0])
        if sums is None:
            sums = wave.outputs["Fac"]
        else:
            add = nodes.new("ShaderNodeMath")
            links.new(sums, add.inputs[0])
            links.new(wave.outputs["Fac"], add.inputs[1])
            sums = add.outputs[0]
    bump = nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value, bump.inputs["Distance"].default_value = 0.35, 0.0016
    links.new(sums, bump.inputs["Height"])
    links.new(bump.outputs[0], main.inputs["Normal"])
    return made


def make(scene):
    around("studio_small_09.hdr", 100, 0.22)
    grid("Silk", (15, 10), (900, 600), folds, silk())
    area((-5, 5.5, 3.4), (0, 0, 0), 620, 1.8, rgb("#fff1e4"))
    area((6, 3, 2.2), (1, 0, 0), 130, 2.5, rgb("#ffc2d4"))
    camera((0, -4.6, 7.6), (0, -0.1, 0), lens=45, blur=2.0, focus=(0, -0.4, 0.3))
    graded(scene)
