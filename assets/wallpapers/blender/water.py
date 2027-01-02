"""Water as it is: many waves of all directions, and the light that they gather on the ground.

Cycles can't follow sunlight through water to the ground in any sensible time, so that is done here before: rays of the sun go
through each part of the very same surface, are bent there, and are counted where they arrive.
"""

import math

import bpy
import numpy as np
from common import clear_shadow, material


def waves(count, size, shortest, longest, steep, seed):
    """Heights of a square that repeats itself. `steep` is how much it is sloped on average."""
    chance = np.random.default_rng(seed)
    k = np.fft.fftfreq(count, size / count) * 2 * math.pi
    kx, ky = np.meshgrid(k, k)
    long = np.hypot(kx, ky)
    long[0, 0] = 1
    low, high = 2 * math.pi / longest, 2 * math.pi / shortest
    # Most is in the long ones, and they end softly in both directions.
    power = long**-2.1 * np.exp(-((low / long) ** 2)) * np.exp(-((long / high) ** 2))
    # A few directions are stronger, as waves come back from the walls.
    angle = np.arctan2(ky, kx)
    power = power * (0.55 + 0.45 * np.cos(2 * (angle - 0.7)) ** 2)
    power[0, 0] = 0
    phase = np.exp(2j * math.pi * chance.random((count, count)))
    made = np.fft.ifft2(power * phase).real
    dy, dx = np.gradient(made, size / count)
    return made * (steep / np.sqrt((dx**2 + dy**2).mean()))


def rings(count, size, points, high, long):
    """Small ripples around what swims there. `points` are on its edge."""
    few = 192
    at = (np.arange(few) / few - 0.5) * size
    x, y = np.meshgrid(at, at)
    near = np.full((few, few), np.inf)
    for px, py in points:
        near = np.minimum(near, np.hypot(x - px, y - py))
    far = smaller(near, count)
    # It also climbs up a bit where it touches something.
    return high * np.cos(far * 2 * math.pi / long) * np.exp(-far / (long * 1.7)) + high * 0.9 * np.exp(-far / (long * 0.16))


def smaller(grid, count):
    """The same picture with more points"""
    few = len(grid)
    at = np.arange(count) * few / count
    i, t = at.astype(int) % few, at - at.astype(int)
    j = (i + 1) % few
    rows = grid[i] * (1 - t)[:, None] + grid[j] * t[:, None]
    return rows[:, i] * (1 - t) + rows[:, j] * t


def light(height, size, depth, sun_at, high, rounds=14):
    """How bright each part of the ground is, for three colors, which water bends a bit differently. 1 is as without waves."""
    count = len(height)
    step = size / count
    slope_y = (np.roll(height, -1, 0) - np.roll(height, 1, 0)) / (2 * step)
    slope_x = (np.roll(height, -1, 1) - np.roll(height, 1, 1)) / (2 * step)
    a, e = math.radians(sun_at), math.radians(high)
    down = np.array([-math.cos(a) * math.cos(e), -math.sin(a) * math.cos(e), -math.sin(e)])
    chance, made = np.random.default_rng(1), np.zeros((3, count, count))
    grid_x, grid_y = np.meshgrid(np.arange(count), np.arange(count))

    def bent(nx, ny, nz, index):
        part = 1 / index
        cos = -(nx * down[0] + ny * down[1] + nz * down[2])
        much = part * cos - np.sqrt(1 - part**2 * (1 - cos**2))
        x, y, z = (part * d + much * n for d, n in zip(down, (nx, ny, nz)))
        return -x / z * depth, -y / z * depth

    for _ in range(rounds):
        u, v = chance.random((2, count, count))
        # Between the points, slopes change evenly.
        def between(grid):
            right, below = np.roll(grid, -1, 1), np.roll(grid, -1, 0)
            return (grid * (1 - u) + right * u) * (1 - v) + (below * (1 - u) + np.roll(right, -1, 0) * u) * v

        sx, sy = between(slope_x), between(slope_y)
        long = np.sqrt(sx**2 + sy**2 + 1)
        # The sun is a disk, so nothing is perfectly sharp.
        blur = chance.normal(0, 0.0035 * depth, (2, count, count))
        for c, index in enumerate((1.331, 1.3345, 1.341)):
            x, y = bent(-sx / long, -sy / long, 1 / long, index)
            x0, y0 = bent(0.0, 0.0, 1.0, index)
            i = np.floor(grid_x + u + (x - x0 + blur[0]) / step).astype(np.int64) % count
            j = np.floor(grid_y + v + (y - y0 + blur[1]) / step).astype(np.int64) % count
            made[c] += np.bincount((j * count + i).ravel(), minlength=count * count).reshape(count, count)
    made /= rounds
    # A bit softer, as there are only so many rays
    for axis in (1, 2):
        made = (np.roll(made, 1, axis) + 2 * made + np.roll(made, -1, axis)) / 4
    return made


def pool(size, depth, sun_at, high, shortest, longest, steep, seed=3, count=1024, tiles=1, color=(0.66, 0.9, 0.95), around=None, at=(0, 0)):
    """The surface as an object, and its heights as a function. `around` are the edge of what swims, and the height and length of ripples."""
    height = waves(count, size, shortest, longest, steep, seed)
    if around:
        height = height + rings(count, size, *around)
    net = light(height, size, depth, sun_at, high)

    stuff = material("Water", color, rough=0.012, glass=1.0)
    nodes, links = stuff.node_tree.nodes, stuff.node_tree.links
    nodes["Principled BSDF"].inputs["IOR"].default_value = 1.333
    clear_shadow(stuff, color)
    # What gets to the ground goes straight through the surface, and is as bright there as the rays say.
    picture = bpy.data.images.new("Light", count, count, float_buffer=True, is_data=True)
    pixels = np.ones((count, count, 4), dtype=np.float32)
    pixels[:, :, :3] = np.moveaxis(net, 0, 2) * np.array(color)
    picture.pixels.foreach_set(pixels.ravel())
    picture.pack()
    place, move, seen = (nodes.new(f"ShaderNode{n}") for n in ("TexCoord", "Mapping", "TexImage"))
    move.inputs["Scale"].default_value = (1 / size,) * 3
    move.inputs["Location"].default_value = (0.5, 0.5, 0)
    seen.image = picture
    links.new(place.outputs["Object"], move.inputs[0])
    links.new(move.outputs[0], seen.inputs[0])
    clear = next(n for n in nodes if n.type == "BSDF_TRANSPARENT")
    links.new(seen.outputs[0], clear.inputs[0])

    whole = count * tiles
    edge = np.arange(whole + 1)
    x, y = np.meshgrid(edge * size / count - size * tiles / 2, edge * size / count - size * tiles / 2)
    # An odd number of tiles has its middle in the middle of one.
    shift = (count // 2 if tiles % 2 == 0 else 0)
    z = height[np.ix_((edge + shift) % count, (edge + shift) % count)]
    points = np.stack([x, y, z], 2).reshape(-1, 3).astype(np.float32)
    a = (np.arange(whole)[:, None] * (whole + 1) + np.arange(whole)[None, :]).ravel()
    faces = np.stack([a, a + 1, a + whole + 2, a + whole + 1], 1).astype(np.int32)
    mesh = bpy.data.meshes.new("Water")
    mesh.vertices.add(len(points))
    mesh.vertices.foreach_set("co", points.ravel())
    mesh.loops.add(faces.size)
    mesh.loops.foreach_set("vertex_index", faces.ravel())
    mesh.polygons.add(len(faces))
    mesh.polygons.foreach_set("loop_start", np.arange(0, faces.size, 4, dtype=np.int32))
    mesh.polygons.foreach_set("use_smooth", np.ones(len(faces), dtype=bool))
    mesh.update(calc_edges=True)
    made = bpy.data.objects.new("Water", mesh)
    made.location = (*at, 0)
    mesh.materials.append(stuff)
    bpy.context.collection.objects.link(made)

    def high_at(x, y):
        i, j = (int(math.floor(((v - o) / size + 0.5) * count)) % count for v, o in ((x, at[0]), (y, at[1])))
        return float(height[j, i])

    return made, high_at
