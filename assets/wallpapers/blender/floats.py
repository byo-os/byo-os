"""Floats for a pool in the shape of our letters, as full of air as real ones.

Those are tubes of thick vinyl. They are round and smooth above, and only have short creases at the seam around them, where there
is more vinyl than space. Outside of the seam is a flap that isn't flat. Handles are ropes between two round patches, just above the
seam, where people hold on to them from the water.
"""

import math
import random

import bpy
import numpy as np
from common import put, smooth_sides
from filled import even, inside, line, rings_of, rounded, sideways, space
from mathutils import Vector, geometry, kdtree

STEP = 0.0085


def soft_corners(ring, least):
    """Corners to both sides get at least this radius, as vinyl full of air has no others."""
    ring = rounded(ring, least)
    return rounded(ring[::-1], least)[::-1]


def flat(rings):
    """Points and triangles of a letter, with more of them at the edge, where it gets steep. The first points are those of the edge."""
    edge, edges = [p for ring in rings for p in ring], []
    for ring in rings:
        edges += [(len(edges) + i, len(edges) + (i + 1) % len(ring)) for i in range(len(ring))]
    near = kdtree.KDTree(len(edge))
    for i, p in enumerate(edge):
        near.insert((p.x, p.y, 0), i)
    near.balance()

    def far(p):
        return near.find((p.x, p.y, 0))[2]

    fill, depths = [], (0.0007, 0.0028, 0.0062, 0.011, 0.017, 0.0242)
    for depth in depths:
        for ring in rings:
            fill += [p for p in sideways(ring, -depth) if far(p) > depth * 0.97]
    rows, cols = int(1.4 / (STEP * 0.866)), int(1.4 / STEP)
    for row in range(-rows // 2, rows // 2 + 1):
        for col in range(-cols // 2, cols // 2 + 1):
            p = Vector(((col + (row % 2) / 2) * STEP, row * STEP * 0.866))
            if inside(p, rings[0]) and not any(inside(p, r) for r in rings[1:]) and far(p) > depths[-1] + STEP * 0.6:
                fill.append(p)
    points, _, faces, *_ = geometry.delaunay_2d_cdt(edge + fill, edges, [], 0, 1e-7)
    assert len(points) == len(edge) + len(fill)

    def kept(face):
        p = sum((points[i] for i in face), Vector((0, 0))) / 3
        return inside(p, rings[0]) and not any(inside(p, r) for r in rings[1:])

    return points, [list(f) if space([points[i] for i in f]) > 0 else list(f)[::-1] for f in faces if kept(f)], len(edge), near


def heights(points, faces, edge):
    """How high air pushes it. The shape of a skin that is pulled up evenly has exactly a circle as the root of it, for a straight tube, and
    where tubes meet, it gets a bit higher, as in a real one."""
    p, f = np.array([(q.x, q.y) for q in points]), np.array(faces)
    a, b, c = p[f[:, 0]], p[f[:, 1]], p[f[:, 2]]
    twice = (b[:, 0] - a[:, 0]) * (c[:, 1] - a[:, 1]) - (b[:, 1] - a[:, 1]) * (c[:, 0] - a[:, 0])
    sides = np.stack([c - b, a - c, b - a], 1)
    pull = np.einsum("nik,njk->nij", sides, sides) / (2 * twice)[:, None, None]
    count = len(p)
    load = np.bincount(f.ravel(), np.repeat(twice / 6, 3), count)

    def much(u):
        made = np.bincount(f.ravel(), np.einsum("nij,nj->ni", pull, u[f]).ravel(), count)
        made[:edge] = 0
        return made

    load[:edge] = 0
    weight = np.maximum(np.bincount(f.ravel(), np.einsum("nii->ni", pull).ravel(), count), 1e-12)
    u, rest = np.zeros(count), load.copy()
    way = rest / weight
    now = rest @ way
    for _ in range(3000):
        moved = much(way)
        step = now / (way @ moved)
        u += step * way
        rest -= step * moved
        next_ = rest / weight
        then = rest @ next_
        if then < 1e-16:
            break
        way, now = next_ + way * then / now, then
    return np.sqrt(np.maximum(2 * u, 0))


def creases(rings, pick):
    """Where the vinyl is folded at the seam: for each ring, places along it, with how long and how deep each is"""
    made = []
    for n, ring in enumerate(rings):
        count, found, at = len(ring), [], pick.uniform(0, 3)
        while at < count - 2:
            i = int(at)
            u, v = ring[i] - ring[i - 4], ring[(i + 4) % count] - ring[i]
            bend = math.atan2(u.x * v.y - u.y * v.x, u.dot(v)) / max(u.length, 1e-6)
            # Where the seam goes around the outside, there is too much vinyl. Where it goes around a hole, it is pulled tight.
            much = min(1, max(0.12, 0.42 + bend * 0.11)) if n == 0 else 0.22
            found.append((at, pick.uniform(0.045, 0.125) * (0.45 + 0.55 * much), pick.uniform(0.55, 1) * much))
            at += pick.uniform(3.4, 6.5) / (0.55 + 0.45 * much)
        made.append(found)
    return made


def float_of(i, stuff):
    """A letter, 1 high, lying with its seam at 0. Returns it, and its outlines."""
    pick = random.Random(40 + i)
    rings = [soft_corners(even(ring, STEP), 0.075 if n == 0 else 0.05) for n, ring in enumerate(rings_of(i, STEP, 0.012))]
    rings = [even(ring, STEP) for ring in rings]
    points, faces, edge, near = flat(rings)
    high = heights(points, faces, edge)
    folds = creases(rings, pick)
    starts = np.cumsum([0] + [len(r) for r in rings])
    wave = [pick.uniform(0, 9) for _ in range(6)]

    def moved(x, y, z):
        """A point at the seam goes in a bit where a crease is, and out between two."""
        _, k, far = near.find((x, y, 0))
        n = int(np.searchsorted(starts, k, "right") - 1)
        ring, at = rings[n], k - starts[n]
        count = len(ring)
        along = (ring[(at + 1) % count] - ring[at - 1]).normalized()
        # Between two points of the edge
        place = at + (Vector((x, y)) - ring[at]).dot(along) / STEP
        up = math.atan2(abs(z), max(0.14 - far, 1e-4))
        in_ = 0.0
        for where, long, deep in folds[n]:
            off = abs((place - where + count / 2) % count - count / 2) * STEP
            if off < 0.05:
                fade = max(0, 1 - up * 0.14 / long)
                in_ += deep * (0.0135 * math.exp(-off / 0.0058) + 0.004 * math.exp(-((off / 0.016) ** 2))) * fade * fade * (3 - 2 * fade)
        out = Vector((along.y, -along.x)) * math.cos(up)
        return Vector((x - out.x * in_, y - out.y * in_, z - math.copysign(math.sin(up) * in_, z) if z else 0.0))

    count = len(points)
    verts = [moved(p.x, p.y, z) for p, z in zip(points, high)]
    verts += [moved(p.x, p.y, -z) for p, z in list(zip(points, high))[edge:]]
    back = {k: k if k < edge else k + count - edge for k in range(count)}
    faces = faces + [[back[k] for k in f][::-1] for f in faces]
    # The flap: both sheets welded together, which is a bit too long for where it is
    at = 0
    for n, ring in enumerate(rings):
        size, wide = len(ring), 0.017 if n == 0 else 0.011
        for part in (0.5, 1.0):
            first = len(verts)
            for k, p in enumerate(sideways(ring, wide * part)):
                s = k * STEP
                lift = 0.0042 * math.sin(s * 88 + 2 * math.sin(s * 23 + wave[0])) + 0.003 * math.sin(s * 41 + wave[1])
                base = verts[at + k] - Vector((ring[k].x, ring[k].y, 0))
                verts.append(Vector((p.x, p.y, 0)) + base * (1 - 0.3 * part) + Vector((0, 0, lift * part - 0.003 * part)))
            last = at if part == 0.5 else first - size
            faces += [(last + k, first + k, first + (k + 1) % size, last + (k + 1) % size) for k in range(size)]
        at += size
    mesh = bpy.data.meshes.new(f"Float {i}")
    mesh.from_pydata(verts, [], faces)
    mesh.update()
    for face in mesh.polygons:
        face.use_smooth = True
    made = bpy.data.objects.new(f"Float {i}", mesh)
    bpy.context.scene.collection.objects.link(made)
    fine = made.modifiers.new("Smooth", "SUBSURF")
    fine.levels = fine.render_levels = 1
    mesh.materials.append(stuff)
    return made, rings


def on_top(made, x, y):
    """A place on it, seen from above"""
    solid = made.evaluated_get(bpy.context.evaluated_depsgraph_get())
    found, at, normal, _ = solid.ray_cast(Vector((x, y, 2)), Vector((0, 0, -1)))
    return (at, normal) if found else None


def patch(made, at, normal, size, stuff, thick=0.004):
    bpy.ops.mesh.primitive_cylinder_add(radius=size, depth=thick, vertices=64)
    disk = put("Patch", stuff)
    edge = disk.modifiers.new("Round", "BEVEL")
    edge.width, edge.segments, edge.limit_method = thick * 0.4, 3, "ANGLE"
    smooth_sides(disk)
    disk.parent, disk.location, disk.rotation_euler = made, at + normal * thick * 0.2, normal.to_track_quat("Z", "Y").to_euler()


def handle(made, ring, x, y, patches, rope, long=0.25):
    """A rope between two patches, above the seam that is closest to a place"""
    solid = made.evaluated_get(bpy.context.evaluated_depsgraph_get())
    middle = min(range(len(ring)), key=lambda k: (ring[k] - Vector((x, y))).length)

    def on(off):
        k = round(middle + off / STEP) % len(ring)
        along = (ring[(k + 2) % len(ring)] - ring[k - 2]).normalized()
        out = Vector((along.y, -along.x, 0))
        center = Vector((ring[k].x, ring[k].y, 0)) - out * 0.13
        way = (out * math.cos(0.80) + Vector((0, 0, math.sin(0.80)))).normalized()
        found, at, normal, _ = solid.ray_cast(center + way, -way)
        assert found, "there is nothing below the handle"
        return at, normal

    ends = [on(-long / 2), on(long / 2)]
    for at, normal in ends:
        patch(made, at, normal, 0.034, patches)
        # What the rope goes through
        patch(made, at + normal * 0.003, normal, 0.0135, patches, 0.009)
    path = []
    for k in range(81):
        t = k / 80
        at, normal = on(long * (t - 0.5))
        straight = ends[0][0].lerp(ends[1][0], t)
        above = at if (at - straight).dot(normal) > 0 else straight
        path.append(above + normal * (0.009 + 0.017 * math.sin(math.pi * t) ** 0.6))
    # Three strands around each other
    for strand in range(3):
        points = []
        for k, p in enumerate(path):
            way = (path[min(k + 1, 80)] - path[max(k - 1, 0)]).normalized()
            side = way.cross(Vector((0, 0, 1))).normalized()
            turn = k / 80 * math.tau * 7 + strand * math.tau / 3
            points.append(p + (side * math.cos(turn) + side.cross(way) * math.sin(turn)) * 0.0052)
        line(points, 0.0058, rope).parent = made


def valve(made, x, y, clear, cap):
    at, normal = on_top(made, x, y)
    patch(made, at, normal, 0.022, clear, 0.003)
    patch(made, at + normal * 0.003, normal, 0.011, cap, 0.008)


def drops(made, count, stuff, seed):
    """Water that was splashed on it"""
    pick = random.Random(seed)
    bpy.ops.mesh.primitive_uv_sphere_add(segments=20, ring_count=10, radius=1)
    first = put("Drop", stuff)
    bpy.ops.object.shade_smooth()
    spots = [(pick.uniform(-0.5, 0.5), pick.uniform(-0.5, 0.5)) for _ in range(9)]
    for _ in range(count):
        x, y = pick.choice(spots)
        hit = on_top(made, x + pick.gauss(0, 0.08), y + pick.gauss(0, 0.08))
        if not hit or hit[1].z < 0.35:
            continue
        drop = first.copy()
        bpy.context.scene.collection.objects.link(drop)
        size = 0.0016 + 0.0042 * pick.random() ** 3
        drop.parent, drop.location = made, hit[0]
        drop.rotation_euler, drop.scale = hit[1].to_track_quat("Z", "Y").to_euler(), (size * pick.uniform(0.85, 1.2), size, size * 0.55)
    bpy.data.objects.remove(first)
