"""Many rubber ducks on a pool that look the same way, and one that doesn't"""

import math

import bpy
from common import around, ball, bumpy, camera, chance, cube, graded, material, rgb, soft
from water import pool


def duck(name, body, beak, white, black):
    """All parts of one. The body is one piece, as it comes out of a mold."""
    parts = []
    shapes = [((0, 0, 0.40), (0.66, 0.50, 0.40), 0.0), ((-0.34, 0, 0.55), (0.36, 0.30, 0.26), 0.5), ((-0.60, 0, 0.74), (0.20, 0.15, 0.10), 0.75),
              ((0.30, 0, 0.66), (0.28, 0.27, 0.26), 0.0), ((0.34, 0, 1.06), (0.36, 0.345, 0.345), 0.0)]
    for at, size, turn in shapes:
        made = ball("Part", at, 1, body, 48)
        made.scale, made.rotation_euler = size, (0, turn, 0)
        parts.append(made)
    for side in (-1, 1):
        wing = ball("Wing", (-0.12, 0.43 * side, 0.50), 1, body, 48)
        wing.scale, wing.rotation_euler = (0.34, 0.10, 0.19), (0.18 * side, 0.28, -0.12 * side)
        parts.append(wing)
    bpy.ops.object.select_all(action="DESELECT")
    for part in parts:
        part.select_set(True)
    bpy.context.view_layer.objects.active = parts[0]
    bpy.ops.object.join()
    whole = bpy.context.object
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    whole.name = name
    melt = whole.modifiers.new("One piece", "REMESH")
    melt.mode, melt.voxel_size, melt.use_smooth_shade = "VOXEL", 0.022, True
    even = whole.modifiers.new("Even", "SMOOTH")
    even.factor, even.iterations = 0.5, 9
    fine = whole.modifiers.new("Fine", "SUBSURF")
    fine.levels = fine.render_levels = 1
    graph = bpy.context.evaluated_depsgraph_get()
    mesh = bpy.data.meshes.new_from_object(whole.evaluated_get(graph))
    whole.modifiers.clear()
    whole.data = mesh
    found = [whole]
    # A beak with two halves, and painted eyes
    for z, size, turn in ((1.045, (0.20, 0.155, 0.050), -0.16), (0.985, (0.155, 0.125, 0.038), 0.10)):
        bill = ball("Beak", (0.70, 0, z), 1, beak, 48)
        bill.scale, bill.rotation_euler = size, (0, turn, 0)
        found.append(bill)
    for side in (-1, 1):
        for stuff, r, out in ((white, 0.082, 0.0), (black, 0.050, 0.052)):
            a = 0.62 * side
            eye = ball("Eye", (0.34 + (0.318 + out) * math.cos(a), (0.305 + out) * math.sin(a), 1.17), r, stuff, 32)
            eye.scale = (0.55, 1, 1.15)
            eye.rotation_euler = (0, 0, a)
            found.append(eye)
    return found


# A duck is about 10 cm long, so this is a shallow pool for children.
DEEP = 4.0


def make(scene):
    around("kloofendal_43d_clear_puresky.hdr", power=0.62, sun_at=150)
    ground = bumpy(material("Ground", rgb("#1fa3c6"), rough=0.6), 3, 0.01)
    cube("Ground", (0, 20, -DEEP), (160, 160, 0.1), ground)
    _, high = pool(26, DEEP, 150, 43, 0.35, 6.0, 0.10, count=512, tiles=3, at=(0, 20))
    def vinyl(name, color):
        made = soft(material(name, color, rough=0.24, coat=0.35), 0.3, 0.12)
        return bumpy(made, 7, 0.0015, dull=0.16)
    yellow, pink, orange = vinyl("Yellow", rgb("#ffd21c")), vinyl("Pink", rgb("#ff6fae")), vinyl("Orange", rgb("#f26a1b"))
    white, black = material("White", (0.85, 0.85, 0.85), rough=0.2, coat=0.5), material("Black", (0.01, 0.01, 0.012), rough=0.08, coat=1)
    usual, other = duck("Duck", yellow, orange, white, black), duck("Other", pink, orange, white, black)
    pick = chance(4)
    for j in range(-4, 17):
        for i in range(-13, 14):
            x, y = i * 2.0 + (j % 2) * 1.0 + pick.uniform(-0.2, 0.2), j * 1.75 + pick.uniform(-0.18, 0.18)
            is_other = (i, j) == (1, 0)
            root = bpy.data.objects.new("Root", None)
            bpy.context.collection.objects.link(root)
            for part in other if is_other else usual:
                made = part.copy()
                made.parent = root
                bpy.context.collection.objects.link(made)
            # A part of each is in the water, and they rock a bit.
            root.location = (x, y, high(x, y) - 0.13)
            turn = math.radians(-148) if is_other else math.radians(-35) + pick.uniform(-0.16, 0.16)
            root.rotation_euler = (pick.uniform(-0.06, 0.06), pick.uniform(-0.05, 0.05), turn)
    for part in usual + other:
        bpy.data.objects.remove(part)
    camera((1.6, -11.6, 6.4), (1.6, 1.9, 0.35), lens=50, blur=1.4, focus=(2, 0, 0.9))
    graded(scene)
