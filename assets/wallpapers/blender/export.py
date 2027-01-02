"""Writes the three balloons as a small glTF file for the screen saver in `libs/scenes`, which draws them without Blender:

BYO_PHOTOS=<folder> blender -b --factory-startup --python-exit-code 1 -P export.py -- <balloons.glb>

Numbers are stored in 16 and 8 bits (`KHR_mesh_quantization`). The color of each point says how much light gets there, as
creases are darker.
"""

import json
import pathlib
import struct
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))

import bpy  # noqa: E402
import numpy as np  # noqa: E402
from common import empty, material  # noqa: E402
from filled import FOIL, filled, tabs  # noqa: E402
from mathutils import Vector  # noqa: E402
from mathutils.bvhtree import BVHTree  # noqa: E402

file = pathlib.Path(sys.argv[sys.argv.index("--") + 1])
empty()
# Directions that are spread evenly
TURN = 2.399963
AROUND = [Vector((np.cos(i * TURN) * np.sqrt(1 - z * z), np.sin(i * TURN) * np.sqrt(1 - z * z), z)) for i, z in ((i, 1 - (2 * i + 1) / 160) for i in range(160))]
parts, views, accessors, meshes, nodes, at = [], [], [], [], [], 0


def add(data, count, kind, form, target, stride=None, **more):
    global at
    raw = data.tobytes()
    raw += b"\0" * (-len(raw) % 4)
    views.append({"buffer": 0, "byteOffset": at, "byteLength": len(raw), "target": target} | ({"byteStride": stride} if stride else {}))
    accessors.append({"bufferView": len(views) - 1, "componentType": form, "count": count, "type": kind} | more)
    parts.append(raw)
    at += len(raw)
    return len(accessors) - 1


for i, name in enumerate("BYO"):
    stuff = material(name, (1, 1, 1))
    made = filled(i, stuff, **FOIL[i])
    pieces, knot = tabs(i, made, stuff)
    # Normals are from the fine one, so that few triangles look smooth.
    made.modifiers["Smooth"].levels = 1
    fine = bpy.data.meshes.new_from_object(made.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    every = BVHTree.FromPolygons([v.co for v in fine.vertices], [f.vertices for f in fine.polygons])
    made.modifiers.remove(made.modifiers["Smooth"])
    made.modifiers.new("Fewer", "DECIMATE").ratio = 0.24
    mesh = bpy.data.meshes.new_from_object(made.evaluated_get(bpy.context.evaluated_depsgraph_get()))
    count, points, normals = len(mesh.vertices), [v.co.copy() for v in mesh.vertices], []
    for v in mesh.vertices:
        # The other side of thin parts is close, too.
        near = [(d, k) for _, n, k, d in every.find_nearest_range(v.co, 0.02) if n.dot(v.normal) > 0.2]
        face = fine.polygons[min(near)[1]] if near else None
        normal = sum((fine.vertices[k].normal for k in face.vertices), Vector()) if face else v.normal
        normals.append(normal.normalized())
    mesh.calc_loop_triangles()
    faces = np.array([list(t.vertices) for t in mesh.loop_triangles], dtype=np.uint16)
    for piece in pieces:
        part = bpy.data.meshes.new_from_object(piece.evaluated_get(bpy.context.evaluated_depsgraph_get()))
        part.calc_loop_triangles()
        faces = np.concatenate([faces, np.array([list(t.vertices) for t in part.loop_triangles], dtype=np.uint16) + len(points)]).astype(np.uint16)
        points += [v.co.copy() for v in part.vertices]
        normals += [v.normal.copy() for v in part.vertices]
    count = len(points)
    tree = BVHTree.FromPolygons(points, [[int(k) for k in f] for f in faces])
    light = []
    for p, n in zip(points, normals):
        free = whole = 0.0
        for way in AROUND:
            much = way.dot(n)
            if much > 0.05:
                whole += much
                free += much * (tree.ray_cast(p + n * 0.004, way, 0.6)[0] is None)
        light.append(free / whole)
    # Blender has Z up, and glTF has Y.
    at_ = np.array([(p.x, p.z, -p.y) for p in points])
    way_ = np.array([(n.x, n.z, -n.y) for n in normals])
    size = float(np.abs(at_).max())
    short = np.zeros((count, 4), np.int16)
    short[:, :3] = np.round(at_ / size * 32767)
    byte = np.zeros((count, 4), np.int8)
    byte[:, :3] = np.round(way_ * 127)
    shade = np.full((count, 4), 255, np.uint8)
    shade[:, :3] = np.round(np.clip(light, 0, 1) * np.float64(255))[:, None]
    low, high = ([int(v) for v in f(short[:, :3], axis=0)] for f in (np.min, np.max))
    found = {
        "POSITION": add(short, count, "VEC3", 5122, 34962, 8, normalized=True, min=[max(-1, v / 32767) for v in low], max=[v / 32767 for v in high]),
        "NORMAL": add(byte, count, "VEC3", 5120, 34962, 4, normalized=True),
        "COLOR_0": add(shade, count, "VEC4", 5121, 34962, 4, normalized=True),
    }
    meshes.append({"name": name, "primitives": [{"attributes": found, "indices": add(faces, faces.size, "SCALAR", 5123, 34963), "material": i}]})
    nodes.append({"name": name, "mesh": i, "scale": [size] * 3, "translation": [(-1.12, 0.0, 1.15)[i], 0, 0], "extras": {"knot": [round(knot.x, 4), round(knot.z, 4), round(-knot.y, 4)]}})
    print(name, count, "points", len(faces), "triangles", "light", round(min(light), 2), round(sum(light) / count, 2), flush=True)

COLORS = [(0.0, 1.0, 0.0), (1.0, 0.033, 0.133), (1.0, 0.604, 0.0)]
told = {
    "asset": {"version": "2.0", "generator": "byo-os assets/wallpapers/blender/export.py"},
    "extensionsUsed": ["KHR_mesh_quantization"],
    "extensionsRequired": ["KHR_mesh_quantization"],
    "scene": 0,
    "scenes": [{"nodes": [0, 1, 2]}],
    "nodes": nodes,
    "meshes": meshes,
    "materials": [{"name": n, "pbrMetallicRoughness": {"baseColorFactor": [*c, 1], "metallicFactor": 1, "roughnessFactor": 0.13}} for n, c in zip("BYO", COLORS)],
    "accessors": accessors,
    "bufferViews": views,
    "buffers": [{"byteLength": at}],
}
text = json.dumps(told, separators=(",", ":")).encode()
text += b" " * (-len(text) % 4)
file.write_bytes(struct.pack("<4sII", b"glTF", 2, 28 + len(text) + at) + struct.pack("<I4s", len(text), b"JSON") + text + struct.pack("<I4s", at, b"BIN\0") + b"".join(parts))
print("written", file, file.stat().st_size, flush=True)
