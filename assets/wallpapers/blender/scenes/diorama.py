"""An old computer on a small piece of a room, in the light of an afternoon"""

import math

from common import GREEN, PINK, YELLOW, area, ball, camera, cube, letter, material, rgb, sky, sun

import bpy


def make(scene):
    sky(rgb("#f5b894"), rgb("#f7d9c0"), 0.6)
    back = material("Back", rgb("#f2a58a"), rough=0.9)
    cube("Ground", (0, 0, -1.05), (80, 80, 0.1), back)
    wood = material("Wood", rgb("#b9764a"), rough=0.5)
    wall = material("Wall", rgb("#5fb0a8"), rough=0.8)
    white = material("White", rgb("#f3ead8"), rough=0.55)
    beige = material("Beige", rgb("#d9ccb0"), rough=0.42)
    dark = material("Dark", rgb("#2c2a33"), rough=0.4)
    # The piece of the room
    cube("Floor", (0, 0, -0.5), (5.2, 4.2, 1), material("Base", rgb("#f7efe0"), rough=0.7), 0.12)
    cube("Boards", (0, 0, 0.02), (5.0, 4.0, 0.06), wood, 0.02)
    cube("Wall", (0, 1.95, 1.75), (5.2, 0.2, 3.5), wall, 0.06)
    cube("Left", (-2.5, 0, 1.75), (0.2, 4.1, 3.5), wall, 0.06)
    # The table
    cube("Table", (0.2, 0.75, 1.15), (3.5, 1.7, 0.12), white, 0.05)
    for x in (-1.4, 1.8):
        for y in (0.1, 1.45):
            cube("Leg", (x, y, 0.58), (0.12, 0.12, 1.1), wood, 0.02)
    # The computer: a box, the screen on it, a keyboard and a mouse
    cube("Box", (0.2, 0.9, 1.36), (1.35, 1.0, 0.28), beige, 0.04)
    cube("Slot", (0.5, 0.395, 1.38), (0.45, 0.02, 0.035), dark)
    cube("Lamp", (-0.3, 0.395, 1.38), (0.05, 0.02, 0.05), material("Lamp", GREEN, glow=5))
    cube("Screen", (0.2, 0.95, 2.03), (1.2, 0.95, 1.0), beige, 0.09)
    cube("Around", (0.2, 0.46, 2.06), (0.98, 0.06, 0.76), dark, 0.05)
    cube("Glass", (0.2, 0.43, 2.06), (0.88, 0.03, 0.66), material("Glass", rgb("#173a78"), rough=0.1, glow=1.1, coat=1), 0.03)
    for i, (color, x) in enumerate(zip((GREEN, PINK, YELLOW), (-0.05, 0.19, 0.43))):
        made = letter(i, material(f"Shine {i}", color, glow=2.2), deep=0.06, round_=0.008)
        made.scale = (0.27, 0.27, 0.27)
        made.location = (x, 0.405, 2.07)
    cube("Keyboard", (0.15, -0.02, 1.25), (1.15, 0.4, 0.07), beige, 0.025, (0.07, 0, 0))
    for row in range(4):
        for i in range(13):
            at = (-0.33 + i * 0.08, -0.14 + row * 0.082, 1.292 + row * 0.006)
            cube("Key", at, (0.066, 0.066, 0.03), white if 1 < i < 11 else dark, 0.008, (0.07, 0, 0))
    mouse = ball("Mouse", (1.02, -0.02, 1.25), 0.1, beige)
    mouse.scale = (0.75, 1.15, 0.5)
    # A mug, books, a plant, a lamp, and a picture of hills
    bpy.ops.mesh.primitive_cylinder_add(radius=0.11, depth=0.24, location=(-0.85, 0.1, 1.33), vertices=64)
    bpy.context.object.data.materials.append(material("Mug", PINK, rough=0.2))
    bpy.ops.object.shade_smooth()
    bpy.ops.mesh.primitive_torus_add(location=(-0.97, 0.1, 1.33), rotation=(math.pi / 2, 0, 0), major_radius=0.065, minor_radius=0.018)
    bpy.context.object.data.materials.append(bpy.data.materials["Mug"])
    for i, color in enumerate(("#e4572e", "#f3a712", "#29335c", "#669bbc")):
        size = (0.55 - i * 0.03, 0.4, 0.09)
        cube("Book", (1.45, 0.95, 1.255 + i * 0.092), size, material(f"Book {i}", rgb(color), rough=0.5), 0.012, (0, 0, 0.12 * (i % 3 - 1)))
    pot = material("Pot", rgb("#e07a5f"), rough=0.7)
    bpy.ops.mesh.primitive_cone_add(radius1=0.24, radius2=0.33, depth=0.5, location=(-1.95, 1.2, 0.3), vertices=64)
    bpy.context.object.data.materials.append(pot)
    leaf = material("Leaf", rgb("#3c8d4f"), rough=0.5)
    for i in range(11):
        turn, lean = i * 2.4, 0.25 + 0.06 * i
        reach = 0.16 + 0.03 * i
        at = (-1.95 + reach * math.cos(turn), 1.2 + reach * math.sin(turn), 1.25 - 0.05 * i)
        made = ball("Leaf", at, 0.5, leaf, 24)
        made.scale = (0.16, 0.05, 0.95 - 0.03 * i)
        made.rotation_euler = (0, lean, turn)
    cube("Frame", (0.9, 1.83, 2.75), (1.5, 0.06, 0.95), wood, 0.02)
    cube("Sky", (0.9, 1.79, 2.75), (1.36, 0.02, 0.81), material("Sky", rgb("#6fb6ef"), rough=0.8))
    hill = material("Hill", rgb("#62b846"), rough=0.8)
    for x, w in ((0.68, 0.45), (1.15, 0.42)):
        made = ball("Hill", (x, 1.775, 2.35), 1, hill)
        made.scale = (w, 0.012, 0.26)
    ball("Sun", (1.3, 1.775, 2.98), 0.075, material("Sun", rgb("#ffe07a"), glow=1)).scale = (1, 0.12, 1)
    # A rug and a chair without a back
    bpy.ops.mesh.primitive_cylinder_add(radius=1.15, depth=0.03, location=(0.2, -0.85, 0.07), vertices=96)
    bpy.context.object.data.materials.append(material("Rug", rgb("#f4c95d"), rough=1, sheen=1))
    bpy.ops.mesh.primitive_cylinder_add(radius=0.34, depth=0.14, location=(0.15, -0.75, 0.75), vertices=64)
    seat = bpy.context.object
    seat.data.materials.append(material("Seat", rgb("#29335c"), rough=0.7))
    seat.modifiers.new("Round", "BEVEL").width = 0.05
    for i in range(3):
        a = i * 2.094 + 0.5
        cube("Foot", (0.15 + 0.22 * math.cos(a), -0.75 + 0.22 * math.sin(a), 0.38), (0.06, 0.06, 0.65), wood)
    sun((math.radians(48), math.radians(14), math.radians(38)), 4.2, rgb("#ffd9a8"), 3)
    area((6, -6, 5), (0, 0, 1), 220, 5, rgb("#ffd3c4"))
    camera((7.6, -9.4, 6.3), (0.5, 0.1, 1.05), lens=52)
