"""Foil balloons of the letters in our logo, for the website.

Each letter is two flat sheets of foil that are welded at the edge, as real ones are. A cloth simulation fills them with air, which
is where the creases along the seam come from. `render.sh` runs this, and says how.

It needs the modules `bpy` and `shapely`.

  python balloon.py fill <B|Y|O> <file.blend>
  python balloon.py render <file.blend> <folder> <environment.hdr> <first> <last> [size] [samples]
"""

import json
import math
import os
import sys

import bpy
from bpy_extras.object_utils import world_to_camera_view
from mathutils import Vector, geometry, noise
from shapely import LineString, Point, Polygon

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "../../assets/wallpapers/blender"))
from common import LETTERS, empty, material, outline, rgb  # noqa: E402

COLORS = {"B": "#00e000", "Y": "#ff3366", "O": "#ffcc00"}
# How far apart points of the foil are, with the height of a letter as 1
STEP = 0.0095
# The flat rim outside of the seam
RIM = 0.016
# Foil doesn't stretch, so a letter gets narrower as it gets thicker. They are cut this much wider to make up for it.
WIDER = {"B": 0.02, "Y": 0.05, "O": 0.012}
AIR = {"B": 9, "Y": 9, "O": 12}
# How round corners to the inside are cut. All the strain is in there, and if they are sharp, the letter folds.
ROUND = {"B": 0, "Y": 0.03, "O": 0}
# How much the seam is held where it was cut, so that a letter with arms doesn't bend
HOLD = {"B": 0, "Y": 0.001, "O": 0}
# Where the tab is that it is filled through, from the middle, and the directions of the corners with ears
EARS = {"B": [(-0.75, 1), (0.9, 0.95)], "Y": [(-0.9, 1), (0.9, 1)], "O": [(0, 1)]}
TAB = {"B": -0.06, "Y": -0.17, "O": 0.0}
# Views from the left to the right, for turning on the page
VIEWS, TURN = 25, 30


def even(ring, step):
    """The same outline with points at even distances, and corners that are a bit round, as scissors cut them"""
    points = [Vector(p) for p in ring]
    lengths = [(points[i] - points[i - 1]).length for i in range(len(points))]
    count = max(12, round(sum(lengths) / step))
    made, at, i = [], 0.0, 0
    whole = sum(lengths)
    for n in range(count):
        want = whole * n / count
        while at + lengths[(i + 1) % len(points)] < want:
            i += 1
            at += lengths[i % len(points)]
        a, b = points[i % len(points)], points[(i + 1) % len(points)]
        t = (want - at) / max(lengths[(i + 1) % len(points)], 1e-9)
        made.append(a.lerp(b, t))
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


def area(ring):
    return sum(ring[i - 1].x * p.y - p.x * ring[i - 1].y for i, p in enumerate(ring)) / 2


def inside(p, ring):
    found = False
    for i, b in enumerate(ring):
        a = ring[i - 1]
        if (a.y > p.y) != (b.y > p.y) and p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x:
            found = not found
    return found


def sheets(name):
    rings = []
    for n, ring in enumerate(LETTERS["BYO".index(name)]):
        points = even(outline(ring), STEP)
        if (area(points) > 0) != (n == 0):
            points.reverse()
        # Holes get smaller by less, as they do so by themselves.
        cut = Polygon(points).buffer(WIDER[name] if n == 0 else -WIDER[name] * 0.3)
        if n == 0 and ROUND[name]:
            cut = cut.buffer(ROUND[name], 32).buffer(-ROUND[name], 32)
        points = even(list(cut.exterior.coords)[:-1], STEP)
        if (area(points) > 0) != (n == 0):
            points.reverse()
        rings.append(points)
    xs = [p.x for p in rings[0]]
    middle = Vector(((min(xs) + max(xs)) / 2, 0.5))
    rings = [[p - middle for p in ring] for ring in rings]

    # Points in triangles of equal size, but not too close to the seam
    edge = [p for ring in rings for p in ring]
    near = STEP * 0.62
    grid = {}
    for p in edge:
        grid.setdefault((int(p.x // STEP), int(p.y // STEP)), []).append(p)
    fill = []
    rows = int(1.3 / (STEP * 0.866))
    for row in range(-rows // 2, rows // 2 + 1):
        for col in range(-130, 131):
            p = Vector(((col + (row % 2) / 2) * STEP, row * STEP * 0.866))
            if not inside(p, rings[0]) or any(inside(p, r) for r in rings[1:]):
                continue
            x, y = int(p.x // STEP), int(p.y // STEP)
            close = (q for i in (-1, 0, 1) for j in (-1, 0, 1) for q in grid.get((x + i, y + j), ()))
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

    faces = [list(f) if area([points[i] for i in f]) > 0 else list(f)[::-1] for f in faces if kept(f)]

    # x is to the right, z is up, and -y is to the front.
    verts = [(p.x, 0 if i < count else -0.002, p.y) for i, p in enumerate(points)]
    back = {i: i if i < count else i + len(points) - count for i in range(len(points))}
    verts += [(p.x, 0.002, p.y) for p in points[count:]]
    faces = faces + [[back[i] for i in f][::-1] for f in faces]
    rim, at = [], 0
    for ring in rings:
        first = len(verts)
        verts += [(p.x, 0, p.y) for p in sideways(ring, RIM)]
        size = len(ring)
        rim += [(at + i, first + i, first + (i + 1) % size, at + (i + 1) % size) for i in range(size)]
        at += size
    return verts, faces, rim


def with_air(name, file):
    scene = empty()
    verts, faces, rim = sheets(name)
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(verts, [], faces + rim)
    mesh.update()
    made = bpy.data.objects.new(name, mesh)
    scene.collection.objects.link(made)
    bpy.context.view_layer.objects.active = made
    made.select_set(True)

    # Foil hardly stretches, but folds easily.
    cloth = made.modifiers.new("Foil", "CLOTH")
    s = cloth.settings
    s.quality, s.mass, s.air_damping = 12, 0.15, 3
    s.tension_stiffness = s.compression_stiffness = 60
    s.shear_stiffness = 30
    s.bending_stiffness = 0.02
    s.tension_damping = s.compression_damping = s.shear_damping = 8
    # The rim is only one sheet, which air would push to the back.
    air = made.vertex_groups.new(name="Air")
    air.add(sorted({i for f in faces for i in f}), 1, "REPLACE")
    s.vertex_group_pressure = "Air"
    s.use_pressure, s.uniform_pressure_force = True, AIR[name]
    if HOLD[name]:
        seam = made.vertex_groups.new(name="Seam")
        seam.add(sorted({i for f in rim for i in f}), 0.9, "REPLACE")  # 1 would be nailed down
        s.vertex_group_mass, s.pin_stiffness = "Seam", HOLD[name]
    s.effector_weights.gravity = 0
    cloth.collision_settings.use_collision = False
    frames = 70
    cloth.point_cache.frame_end = frames
    scene.frame_end = frames
    for frame in range(1, frames + 1):
        scene.frame_set(frame)
    graph = bpy.context.evaluated_depsgraph_get()
    blown = bpy.data.meshes.new_from_object(made.evaluated_get(graph))
    made.modifiers.clear()
    made.data = blown
    # In the middle again, in case it has drifted
    middle = sum((v.co for v in blown.vertices), Vector()) / len(blown.vertices)
    for v in blown.vertices:
        v.co -= Vector((0, middle.y, 0))
    # Less than one point of foil can't be a crease.
    even_out = made.modifiers.new("Even", "SMOOTH")
    even_out.factor, even_out.iterations = 0.5, 3
    smooth = made.modifiers.new("Smooth", "SUBSURF")
    smooth.levels = smooth.render_levels = 2
    for face in blown.polygons:
        face.use_smooth = True
    made["knot"] = list(tabs(name, blown))
    size = [max(v.co[i] for v in blown.vertices) - min(v.co[i] for v in blown.vertices) for i in range(3)]
    print(name, "is", [round(v, 3) for v in size], flush=True)
    bpy.ops.wm.save_as_mainfile(filepath=os.path.abspath(file))


def flat(name, shape, place, crinkle, step=0.004):
    """A piece of both sheets welded together, so there is no air in it: flat, but never quite"""
    rings = [even(list(r.coords)[:-1], step) for r in (shape.exterior, *shape.interiors)]
    edge, edges = [], []
    for ring in rings:
        edges += [(len(edge) + i, len(edge) + (i + 1) % len(ring)) for i in range(len(ring))]
        edge += ring
    inner = shape.buffer(-step * 0.7)
    x0, y0, x1, y1 = shape.bounds
    fill = []
    for i in range(int((x1 - x0) / step) + 1):
        for j in range(int((y1 - y0) / step) + 1):
            p = Vector((x0 + (i + (j % 2) / 2) * step, y0 + j * step))
            if inner.contains(Point(p)):
                fill.append(p)
    points, _, faces, *_ = geometry.delaunay_2d_cdt(edge + fill, edges, [], 0, 1e-7)
    faces = [f for f in faces if shape.contains(Point(sum((points[i] for i in f), Vector((0, 0))) / len(f)))]
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata([(p.x, crinkle(p), p.y) for p in points], [], faces)
    for face in mesh.polygons:
        face.use_smooth = True
    made = bpy.data.objects.new(name, mesh)
    made.location = place
    bpy.context.scene.collection.objects.link(made)
    thick = made.modifiers.new("Thick", "SOLIDIFY")
    thick.thickness, thick.offset = 0.0018, 0
    return made


def dents(seed, deep):
    def crinkle(p):
        return deep * noise.noise(Vector((p.x * 22, p.y * 22, seed))) + deep * 0.35 * noise.noise(Vector((p.x * 60, p.y * 60, seed)))
    return crinkle


def tabs(name, blown):
    """The tab at the bottom that it is filled through, with a hole for the string, and ears with holes to hang it up.
    Returns where the string leaves."""
    x = TAB[name]
    low = min((v.co for v in blown.vertices if abs(v.co.x - x) < 0.02), key=lambda p: p.z)
    # Wide where it comes out of the balloon, and round at the end
    wide, long = 0.047, 0.1
    shape = LineString([(0, 0.05), (0, -long + wide)]).buffer(wide)
    root = Polygon([(-0.1, 0.05), (0.1, 0.05), (0.085, 0.012), (-0.085, 0.012)])
    shape = shape.union(root).buffer(0.03).buffer(-0.06).buffer(0.03)
    hole = (0, -long + wide * 1.05)
    shape = shape.difference(Point(hole).buffer(0.0125)).intersection(Polygon([(-0.2, 0.03), (0.2, 0.03), (0.2, -0.3), (-0.2, -0.3)]))
    bumps = dents(3.1, 0.0035)

    def crinkle(p):
        # Folds run down from the seam, where the air pulls at it, and it bends a bit to the front.
        pull = max(0, min(1, (p.y + 0.06) / 0.08))
        return bumps(p) + 0.004 * pull * math.sin(p.x * 190) - 0.9 * min(0, p.y) ** 2
    flat("Tab", shape, (x, low.y, low.z), crinkle)
    for i, (dx, dz) in enumerate(EARS[name]):
        along = Vector((dx, 0, dz)).normalized()
        at = max((v.co for v in blown.vertices), key=lambda p: p.dot(along))
        ear = LineString([(0, 0), (-along.x * 0.05, -along.z * 0.05)]).buffer(0.024).difference(Point(0, 0).buffer(0.0085))
        flat(f"Ear {i}", ear, at + along * 0.014, dents(7.7 + i, 0.005))

    # A thin thread: through the hole, around the end of the tab, and into a knot below
    middle = Vector((x, low.y, low.z))
    z = hole[1]
    front = -0.9 * z * z
    loop = [(0, front + 0.004, z + 0.002), (0.002, front - 0.007, z - 0.006), (0.004, front - 0.012, z - 0.035),
            (0.001, front - 0.004, z - 0.062), (-0.004, front + 0.01, z - 0.035), (-0.002, front + 0.009, z - 0.006)]
    line = bpy.data.curves.new("String", "CURVE")
    line.dimensions, line.bevel_depth, line.bevel_resolution, line.resolution_u = "3D", 0.0014, 4, 24
    path = line.splines.new("NURBS")
    path.points.add(len(loop) - 1)
    path.use_cyclic_u, path.order_u = True, 3
    for point, co in zip(path.points, loop):
        point.co = (*(middle + Vector(co)), 1)
    bpy.context.scene.collection.objects.link(bpy.data.objects.new("String", line))
    knot = middle + Vector((0.001, front - 0.003, z - 0.058))
    bpy.ops.mesh.primitive_uv_sphere_add(radius=0.0032, location=knot, segments=24, ring_count=12)
    bpy.context.object.name = "String knot"
    bpy.ops.object.shade_smooth()
    return knot


def foil(color):
    made = bpy.data.materials.new("Foil")
    made.use_nodes = True
    tree = made.node_tree
    node = tree.nodes["Principled BSDF"]
    node.inputs["Base Color"].default_value = (*color, 1)
    node.inputs["Metallic"].default_value = 1
    node.inputs["Roughness"].default_value = 0.13
    node.inputs["Coat Weight"].default_value = 0.35
    node.inputs["Coat Roughness"].default_value = 0.03
    # The tiny dents that all foil has
    noise, bump = tree.nodes.new("ShaderNodeTexNoise"), tree.nodes.new("ShaderNodeBump")
    noise.inputs["Scale"].default_value = 9
    noise.inputs["Detail"].default_value = 3
    bump.inputs["Strength"].default_value = 0.05
    bump.inputs["Distance"].default_value = 0.02
    tree.links.new(noise.outputs[0], bump.inputs["Height"])
    tree.links.new(bump.outputs[0], node.inputs["Normal"])
    return made


def render(file, folder, environment, first, last, size=640, samples=96):
    bpy.ops.wm.open_mainfile(filepath=os.path.abspath(file))
    scene = bpy.context.scene
    made = next(o for o in scene.objects if o.name in COLORS)
    name = made.name
    skin = foil(rgb(COLORS[name]))
    string = material("String", (0.9, 0.9, 0.93), rough=0.25, glass=0.7)
    for other in [o for o in scene.objects if o.type in ("MESH", "CURVE")]:
        other.data.materials.clear()
        other.data.materials.append(string if other.name.startswith("String") else skin)
        if other != made:
            other.parent = made

    world = scene.world
    world.use_nodes = True
    tree = world.node_tree
    tree.nodes.clear()
    place, turn = tree.nodes.new("ShaderNodeTexCoord"), tree.nodes.new("ShaderNodeMapping")
    light, back = tree.nodes.new("ShaderNodeTexEnvironment"), tree.nodes.new("ShaderNodeBackground")
    out = tree.nodes.new("ShaderNodeOutputWorld")
    light.image = bpy.data.images.load(os.path.abspath(environment))
    turn.inputs["Rotation"].default_value = (0, 0, math.radians(float(os.environ.get("ENV_TURN", 100))))
    back.inputs["Strength"].default_value = float(os.environ.get("ENV_POWER", 1.1))
    for a, b in ((place.outputs["Generated"], turn.inputs[0]), (turn.outputs[0], light.inputs[0]),
                 (light.outputs[0], back.inputs[0]), (back.outputs[0], out.inputs[0])):
        tree.links.new(a, b)

    # Large softboxes, which are what one sees in the foil
    for at, power, wide in (((-2.6, -2.6, 2.2), 260, 2.2), ((3.0, -2.2, 0.4), 150, 1.8), ((0, -4.5, -2.4), 90, 3.0)):
        lamp = bpy.data.lights.new("Softbox", "AREA")
        lamp.energy, lamp.size = power * float(os.environ.get("LAMPS", 1)), wide
        put = bpy.data.objects.new("Softbox", lamp)
        put.location, put.rotation_euler = at, (-Vector(at)).to_track_quat("-Z", "Y").to_euler()
        scene.collection.objects.link(put)

    eye = bpy.data.cameras.new("Eye")
    eye.lens = 78
    seen = bpy.data.objects.new("Eye", eye)
    seen.location, seen.rotation_euler = (0, -3.3, 0.0), (math.pi / 2, 0, 0)
    scene.collection.objects.link(seen)
    scene.camera = seen

    scene.render.engine = "CYCLES"
    cycles = scene.cycles
    cycles.samples, cycles.use_denoising, cycles.denoiser = samples, True, "OPENIMAGEDENOISE"
    cycles.max_bounces, cycles.glossy_bounces = 8, 8
    scene.render.film_transparent = True
    scene.render.resolution_x = scene.render.resolution_y = size
    scene.render.use_persistent_data = True
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGBA"
    scene.view_settings.view_transform = os.environ.get("VIEW", "Standard")
    knots = {}
    for view in range(first, last + 1):
        angle = TURN * (2 * view / (VIEWS - 1) - 1)
        made.rotation_euler = (0, 0, math.radians(angle))
        bpy.context.view_layer.update()
        at = world_to_camera_view(scene, seen, made.matrix_world @ Vector(made["knot"]))
        knots[view] = [round(at.x, 4), round(1 - at.y, 4)]
        scene.render.filepath = os.path.join(os.path.abspath(folder), f"{name}-{view:02}.png")
        bpy.ops.render.render(write_still=True)
    with open(os.path.join(folder, f"{name}-{first:02}.json"), "w") as file:
        json.dump(knots, file)


if __name__ == "__main__":
    args = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else sys.argv[1:]
    if args[0] == "fill":
        with_air(args[1], args[2])
    else:
        render(*args[1:4], *(int(a) for a in args[4:]))
