"""Glass marbles in the light of a window, on a wooden table"""

import math

import bpy
from common import area, around, ball, camera, chance, clear_shadow, cube, graded, material, rgb, surface
from mathutils import Euler, Quaternion

COLORS = ["#0a8f3c", "#d3123a", "#f0a000", "#0b57c9", "#6a25c4", "#e6551a", "#f3f0e6", "#0aa5a0"]


def vane(at, radius, turn, twist, wide, stuff):
    """One of the bands in the middle of a cat's eye: glass of another color, thin at its edges"""
    points, faces, long, across = [], [], 48, 8
    for i in range(long + 1):
        t = i / long * 2 - 1
        half = wide * radius * (1 - t * t) ** 0.8
        a = t * twist
        for j in range(across + 1):
            v = j / across * 2 - 1
            out = (0.5 + 0.5 * v) * half
            bow = 0.16 * radius * math.sin(out / radius * 3.2) * (1 - t * t)
            points.append((out * math.cos(a) - bow * math.sin(a), out * math.sin(a) + bow * math.cos(a), t * radius * 0.8))
    for i in range(long):
        for j in range(across):
            k = i * (across + 1) + j
            faces.append((k, k + 1, k + across + 2, k + across + 1))
    mesh = bpy.data.meshes.new("Vane")
    mesh.from_pydata(points, [], faces)
    for face in mesh.polygons:
        face.use_smooth = True
    made = bpy.data.objects.new("Vane", mesh)
    made.location, made.rotation_euler = at, turn
    made.data.materials.append(stuff)
    made.modifiers.new("Thick", "SOLIDIFY").thickness = 0.035 * radius
    bpy.context.collection.objects.link(made)
    return made


def swirled(name, one, other):
    """Glass that one can't look through, with bands of two colors that were stirred"""
    made = material(name, one, rough=0.03, coat=1.0)
    nodes, links = made.node_tree.nodes, made.node_tree.links
    place, wave, ramp = nodes.new("ShaderNodeTexCoord"), nodes.new("ShaderNodeTexWave"), nodes.new("ShaderNodeValToRGB")
    for key, value in (("Scale", 0.9), ("Distortion", 9.0), ("Detail", 3.0), ("Detail Scale", 0.7)):
        wave.inputs[key].default_value = value
    ramp.color_ramp.elements[0].color, ramp.color_ramp.elements[1].color = (*one, 1), (*other, 1)
    ramp.color_ramp.elements[0].position, ramp.color_ramp.elements[1].position = 0.42, 0.56
    links.new(place.outputs["Object"], wave.inputs["Vector"])
    links.new(wave.outputs["Color"], ramp.inputs[0])
    links.new(ramp.outputs[0], nodes["Principled BSDF"].inputs["Base Color"])
    return made


def make(scene):
    around("lebombo.hdr", 60, 0.9)
    cube("Table", (0, 0, -0.05), (60, 60, 0.1), surface("wood_table_001", 13, tint=(2.3, 2.1, 1.9), rough=0.62, turn=68))
    glass = material("Glass", (0.985, 1.0, 0.99), rough=0.0, glass=1.0)
    glass.node_tree.nodes["Principled BSDF"].inputs["IOR"].default_value = 1.52
    clear_shadow(glass, (0.62, 0.64, 0.63))
    vanes = [material(f"Vane {i}", rgb(c), rough=0.25) for i, c in enumerate(COLORS)]
    stirred = [swirled(f"Stirred {i}", rgb(a), rgb(b)) for i, (a, b) in enumerate((("#0b3f9e", "#e9eef5"), ("#b3122f", "#f4e3c8"), ("#0d7a4a", "#f2d24a")))]
    pick, all_ = chance(33), []
    # Most are equally large, as in any bag of them, and lie in a loose heap.
    for _ in range(20000):
        r = 0.86 if len(all_) < 2 else 0.56
        x, y = pick.gauss(0.4, 2.7), pick.gauss(1.0, 2.3)
        if all(math.hypot(x - a, y - b) > 2 * math.sqrt(r * s) + 0.012 for a, b, s in all_):
            all_.append((x, y, r))
        if len(all_) == 34:
            break
    for i, (x, y, r) in enumerate(all_):
        turn = (pick.uniform(0, 3), pick.uniform(0, 3), pick.uniform(0, 6))
        if i % 7 == 4:
            ball("Marble", (x, y, r), r, stirred[i // 7 % 3], 96).rotation_euler = turn
            continue
        ball("Marble", (x, y, r), r, glass, 128)
        one, other, count = pick.randrange(len(COLORS)), pick.randrange(len(COLORS)), pick.choice((3, 4, 4, 6))
        for k in range(count):
            band = vane((x, y, r), r, turn, pick.uniform(0.7, 0.9), pick.uniform(0.5, 0.62), vanes[one if k % 2 else other])
            band.rotation_mode = "QUATERNION"
            band.rotation_quaternion = Euler(turn).to_quaternion() @ Quaternion((0, 0, 1), 2 * math.pi * k / count)
    area((-7, 7.5, 6.5), (0, 0.5, 0), 1300, 1.2, rgb("#fff0da"))
    camera((0.3, -7.4, 4.1), (0.25, 0.25, 0.35), lens=50, blur=0.9, focus=(0.3, -0.7, 0.6))
    # The bright spots that glass makes of light
    scene.cycles.caustics_refractive, scene.cycles.blur_glossy = True, 1.0
    scene.cycles.max_bounces = 16
    scene.cycles.transmission_bounces = 14
    graded(scene)
