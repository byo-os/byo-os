"""Letters of our logo as balloons of foil.

Each is two flat sheets that are welded at the edge, as real ones are. A simulation of cloth fills them, which is where the
creases along the seam come from. This is how the balloons on our website are made, too.
"""

import hashlib
import math
import os
import pathlib

import bpy
import numpy as np
from common import LETTERS, outline
from mathutils import Vector, geometry, noise

# Foil doesn't stretch, so a letter gets narrower as it gets thicker. They are cut this much wider to make up for it.
# All the strain of the Y is in the corners between its arms. If they are sharp, it folds, so they are cut `rounder`. And its seam is
# held a bit where it was cut, so that the arms don't bend.
FOIL = [{"air": 9, "wider": 0.02}, {"air": 9, "wider": 0.05, "rounder": 0.03, "hold": 0.001}, {"air": 12, "wider": 0.012}]
# Where the tab is that it is filled through, from the middle, and the directions of the corners with ears to hang it up
TAB = [-0.06, -0.17, 0.0]
EARS = [[(-0.75, 1), (0.9, 0.95)], [(-0.9, 1), (0.9, 1)], [(0, 1)]]


def even(ring, step):
    """The same outline with points at even distances, and corners that are a bit round, as scissors cut them"""
    points = [Vector(p) for p in ring]
    lengths = [(points[i] - points[i - 1]).length for i in range(len(points))]
    whole = sum(lengths)
    count = max(12, round(whole / step))
    made, at, i = [], 0.0, 0
    for n in range(count):
        want = whole * n / count
        while at + lengths[(i + 1) % len(points)] < want:
            i += 1
            at += lengths[i % len(points)]
        a, b = points[i % len(points)], points[(i + 1) % len(points)]
        made.append(a.lerp(b, (want - at) / max(lengths[(i + 1) % len(points)], 1e-9)))
    for _ in range(5):
        made = [(made[i - 1] + made[i] * 2 + made[(i + 1) % count]) / 4 for i in range(count)]
    return made


def sideways(ring, by):
    """Moved to the outside by so much. Holes run the other way around, so for them, it is into the hole."""
    made = []
    for i, p in enumerate(ring):
        along = (ring[(i + 1) % len(ring)] - ring[i - 1]).normalized()
        made.append(p + Vector((along.y, -along.x)) * by)
    return made


def space(ring):
    return sum(ring[i - 1].x * p.y - p.x * ring[i - 1].y for i, p in enumerate(ring)) / 2


def inside(p, ring):
    found = False
    for i, b in enumerate(ring):
        a = ring[i - 1]
        if (a.y > p.y) != (b.y > p.y) and p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x:
            found = not found
    return found


def rounded(ring, least):
    """Corners to the inside get at least this radius."""
    p = np.array([(q.x, q.y) for q in ring])
    for _ in range(6000):
        a, b = np.roll(p, 1, 0), np.roll(p, -1, 0)
        u, v = p - a, b - p
        turn = np.arctan2(u[:, 0] * v[:, 1] - u[:, 1] * v[:, 0], (u * v).sum(1))
        sharp = turn < -np.hypot(*u.T) / least
        if not sharp.any():
            break
        p[sharp] += ((a + b) / 2 - p)[sharp] * 0.5
    return [Vector(q) for q in p]


def rings_of(i, step, wider=0.0, rounder=0.0):
    """The outlines of a letter with its middle at 0: the outer one against the clock, and holes the other way around"""
    rings = []
    for n, ring in enumerate(LETTERS[i]):
        points = even(outline(ring), step)
        if (space(points) > 0) != (n == 0):
            points.reverse()
        # Holes get smaller by less, as they do so by themselves.
        by = wider if n == 0 else wider * 0.3
        moved = sideways(points, by)
        # In corners, it would cross itself.
        kept = [p for p in moved if min((p - q).length for q in points) > abs(by) * 0.985]
        ring = even(kept if len(kept) > 9 else moved, step)
        rings.append(even(rounded(ring, rounder), step) if rounder and n == 0 else ring)
    across = [p.x for p in rings[0]]
    middle = Vector(((min(across) + max(across)) / 2, 0.5))
    return [[p - middle for p in ring] for ring in rings]


def sheets(rings, step, rim):
    """Points and faces of both sheets, and those of the flat rim outside of the seam"""
    edge = [p for ring in rings for p in ring]
    near, places = step * 0.62, {}
    for p in edge:
        places.setdefault((int(p.x // step), int(p.y // step)), []).append(p)
    fill, rows, cols = [], int(1.3 / (step * 0.866)), int(1.3 / step)
    for row in range(-rows // 2, rows // 2 + 1):
        for col in range(-cols // 2, cols // 2 + 1):
            p = Vector(((col + (row % 2) / 2) * step, row * step * 0.866))
            if not inside(p, rings[0]) or any(inside(p, r) for r in rings[1:]):
                continue
            x, y = int(p.x // step), int(p.y // step)
            close = (q for i in (-1, 0, 1) for j in (-1, 0, 1) for q in places.get((x + i, y + j), ()))
            if all((p - q).length > near for q in close):
                fill.append(p)
    count, edges, at = len(edge), [], 0
    for ring in rings:
        edges += [(at + i, at + (i + 1) % len(ring)) for i in range(len(ring))]
        at += len(ring)
    points, _, faces, *_ = geometry.delaunay_2d_cdt(edge + fill, edges, [], 0, 1e-7)
    assert len(points) == len(edge) + len(fill)

    def kept(face):
        p = sum((points[i] for i in face), Vector((0, 0))) / len(face)
        return inside(p, rings[0]) and not any(inside(p, r) for r in rings[1:])

    faces = [list(f) if space([points[i] for i in f]) > 0 else list(f)[::-1] for f in faces if kept(f)]
    # x is to the right, z is up, and -y is to the front.
    verts = [(p.x, 0 if i < count else -0.002, p.y) for i, p in enumerate(points)]
    back = {i: i if i < count else i + len(points) - count for i in range(len(points))}
    verts += [(p.x, 0.002, p.y) for p in points[count:]]
    faces = faces + [[back[i] for i in f][::-1] for f in faces]
    flat, at = [], 0
    for ring in rings:
        first, size = len(verts), len(ring)
        verts += [(p.x, 0, p.y) for p in sideways(ring, rim)]
        flat += [(at + i, first + i, first + (i + 1) % size, at + (i + 1) % size) for i in range(size)]
        at += size
    return verts, faces, flat


def filled(i, stuff, air=9.0, wider=0.02, stiff=60.0, step=0.0095, rim=0.016, frames=70, calm=3, rounder=0.0, hold=0.0):
    """A letter, 1 high, standing with its middle at 0. With less `stiff`, it stretches like vinyl, and has fewer creases."""
    done = kept_from_before(f"{i} {air} {wider} {stiff} {step} {rim} {frames} {rounder} {hold}", lambda: fill(rings_of(i, step, wider, rounder), air, stiff, step, rim, frames, hold))
    made = bpy.data.objects.new(f"Letter {i}", done)
    bpy.context.scene.collection.objects.link(made)
    for face in done.polygons:
        face.use_smooth = True
    # Less than one point can't be a crease.
    level = made.modifiers.new("Even", "SMOOTH")
    level.factor, level.iterations = 0.5, calm
    fine = made.modifiers.new("Smooth", "SUBSURF")
    fine.levels = fine.render_levels = 2
    done.materials.clear()
    done.materials.append(stuff)
    return made


def kept_from_before(what, make):
    """This takes minutes, so the result is kept next to the photos."""
    # Older versions of Blender can't read files of newer ones.
    what = f"{what} {bpy.app.version[0]}"
    file = pathlib.Path(os.environ["BYO_PHOTOS"]) / f"filled-{hashlib.sha256(what.encode()).hexdigest()[:16]}.blend"
    if file.exists():
        with bpy.data.libraries.load(str(file)) as (source, target):
            target.meshes = source.meshes
        return target.meshes[0]
    made = make()
    part = file.with_suffix(f".{os.getpid()}.part")
    bpy.data.libraries.write(str(part), {made})
    part.replace(file)
    return made


def fill(rings, air, stiff, step, rim, frames, hold):
    verts, faces, flat = sheets(rings, step, rim)
    mesh = bpy.data.meshes.new("Filled")
    mesh.from_pydata(verts, [], faces + flat)
    mesh.update()
    made = bpy.data.objects.new("Filled", mesh)
    scene = bpy.context.scene
    scene.collection.objects.link(made)
    cloth = made.modifiers.new("Skin", "CLOTH")
    s = cloth.settings
    s.quality, s.mass, s.air_damping = 12, 0.15, 3
    s.tension_stiffness = s.compression_stiffness = stiff
    s.shear_stiffness, s.bending_stiffness = stiff / 2, 0.02
    s.tension_damping = s.compression_damping = s.shear_damping = 8
    # The rim is only one sheet, which air would push to the back.
    group = made.vertex_groups.new(name="Air")
    group.add(sorted({i for f in faces for i in f}), 1, "REPLACE")
    s.vertex_group_pressure = "Air"
    s.use_pressure, s.uniform_pressure_force = True, air
    s.effector_weights.gravity = 0
    if hold:
        seam = made.vertex_groups.new(name="Seam")
        seam.add(sorted({i for f in flat for i in f}), 0.9, "REPLACE")  # 1 would be nailed down
        s.vertex_group_mass, s.pin_stiffness = "Seam", hold
    cloth.collision_settings.use_collision = False
    cloth.point_cache.frame_end = scene.frame_end = frames
    for frame in range(1, frames + 1):
        scene.frame_set(frame)
    done = bpy.data.meshes.new_from_object(made.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    bpy.data.objects.remove(made)
    scene.frame_set(1)
    # In the middle again, in case it has drifted
    middle = sum((v.co for v in done.vertices), Vector()) / len(done.vertices)
    for v in done.vertices:
        v.co.y -= middle.y
    return done


def welded(name, rings, place, crinkle, step=0.004):
    """A piece of both sheets welded together, so there is no air in it: flat, but never quite. The first ring is the outer one."""
    rings = [even([Vector(p) for p in ring], step) for ring in rings]
    for n, ring in enumerate(rings):
        if (space(ring) > 0) != (n == 0):
            ring.reverse()
    edge, edges = [p for ring in rings for p in ring], []
    for ring in rings:
        edges += [(len(edges) + i, len(edges) + (i + 1) % len(ring)) for i in range(len(ring))]

    def is_in(p):
        return inside(p, rings[0]) and not any(inside(p, r) for r in rings[1:])

    fill = []
    for i in range(-60, 61):
        for j in range(-60, 61):
            p = Vector(((i + (j % 2) / 2) * step, j * step))
            if is_in(p) and all((p - q).length > step * 0.7 for q in edge):
                fill.append(p)
    points, _, faces, *_ = geometry.delaunay_2d_cdt(edge + fill, edges, [], 0, 1e-7)
    faces = [f for f in faces if is_in(sum((points[i] for i in f), Vector((0, 0))) / len(f))]
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata([Vector((p.x, crinkle(p), p.y)) + place for p in points], [], faces)
    for face in mesh.polygons:
        face.use_smooth = True
    made = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(made)
    thick = made.modifiers.new("Thick", "SOLIDIFY")
    thick.thickness, thick.offset = 0.0018, 0
    return made


def round_hole(at, size):
    return [(at[0] + size * math.cos(k * math.tau / 40), at[1] + size * math.sin(k * math.tau / 40)) for k in range(40)]


def tabs(i, made, stuff):
    """The tab at the bottom that a balloon is filled through, with a hole for the string, and ears with holes to hang it up. All are
    in `made`. Returns them, and where the string begins."""
    points = [v.co for v in made.data.vertices]
    low = min((p for p in points if abs(p.x - TAB[i]) < 0.02), key=lambda p: p.z).copy()
    # Wide where it comes out of the balloon, and round at the end
    wide, long = 0.045, 0.1
    side = [(wide + 0.045 * max(0, (z + 0.03) / 0.055) ** 2, z) for z in (0.025 - k * 0.004 for k in range(20))]
    end = [(wide * math.cos(a), -long + wide + wide * math.sin(a)) for a in (-k * math.pi / 24 for k in range(25))]
    shape = [p for p in side if p[1] > -long + wide] + end + [(-x, z) for x, z in reversed(side) if z > -long + wide]
    hole = (0, -long + wide * 1.05)

    def crinkle(p):
        # Folds run down from the seam, where the air pulls at it, and it bends a bit to the front.
        pull = max(0, min(1, (p.y + 0.06) / 0.08))
        return dents(p, 3.1, 0.0035) + 0.004 * pull * math.sin(p.x * 190) - 0.9 * min(0, p.y) ** 2

    parts = [welded("Tab", [shape, round_hole(hole, 0.0125)], low, crinkle)]
    for k, (x, z) in enumerate(EARS[i]):
        way = Vector((x, 0, z)).normalized()
        at = max(points, key=lambda p: p.dot(way)) + way * 0.014
        # A circle that gets to the seam
        turn = math.atan2(-way.z, -way.x)
        ring = [(0.024 * math.cos(turn + a), 0.024 * math.sin(turn + a)) for a in (math.pi / 2 + k * math.pi / 24 for k in range(25))]
        ring += [(ring[-1][0] - way.x * 0.045, ring[-1][1] - way.z * 0.045), (ring[0][0] - way.x * 0.045, ring[0][1] - way.z * 0.045)]
        parts.append(welded(f"Ear {k}", [ring, round_hole((0, 0), 0.0085)], at, lambda p, k=k: dents(p, 7.7 + k, 0.005)))
    for part in parts:
        part.parent = made
        part.data.materials.append(stuff)
    return parts, low + Vector((0, -0.9 * hole[1] ** 2 - 0.003, hole[1] - 0.008))


def dents(p, seed, deep):
    return deep * noise.noise(Vector((p.x * 22, p.y * 22, seed))) + deep * 0.35 * noise.noise(Vector((p.x * 60, p.y * 60, seed)))


def line(points, thick, stuff, closed=False):
    """A string or cable through some points"""
    data = bpy.data.curves.new("Line", "CURVE")
    data.dimensions, data.bevel_depth, data.bevel_resolution, data.resolution_u = "3D", thick, 6, 12
    path = data.splines.new("NURBS")
    path.points.add(len(points) - 1)
    path.use_endpoint_u, path.use_cyclic_u, path.order_u = not closed, closed, 3
    for point, co in zip(path.points, points):
        point.co = (*co, 1)
    made = bpy.data.objects.new("Line", data)
    data.materials.append(stuff)
    bpy.context.scene.collection.objects.link(made)
    return made
