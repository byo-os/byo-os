"""Many rubber ducks that look the same way, and one that doesn't"""

import math

import bpy
from common import area, ball, camera, chance, cube, material, rgb, sky


def duck(body, beak, eye):
    """The parts of one"""
    parts = []
    made = ball("Body", (0, 0, 0.42), 0.5, body, 48)
    made.scale = (1.25, 0.98, 0.84)
    parts.append(made)
    parts.append(ball("Head", (0.36, 0, 1.05), 0.36, body, 48))
    tail = ball("Tail", (-0.58, 0, 0.62), 0.2, body, 32)
    tail.scale, tail.rotation_euler = (1.3, 0.9, 0.7), (0, 0.7, 0)
    parts.append(tail)
    for side in (-1, 1):
        wing = ball("Wing", (-0.1, 0.43 * side, 0.5), 0.3, body, 32)
        wing.scale, wing.rotation_euler = (1.1, 0.4, 0.62), (0, 0.25, 0)
        parts.append(wing)
        parts.append(ball("Eye", (0.63, 0.15 * side, 1.15), 0.055, eye, 24))
    bill = ball("Beak", (0.74, 0, 1.0), 0.15, beak, 32)
    bill.scale = (1.15, 1.1, 0.42)
    parts.append(bill)
    return parts


def place(parts, x, y, turn):
    """Another one with the same meshes, which is a lot faster"""
    root = bpy.data.objects.new("Duck", None)
    bpy.context.collection.objects.link(root)
    for part in parts:
        made = part.copy()
        made.parent = root
        bpy.context.collection.objects.link(made)
    root.location, root.rotation_euler = (x, y, 0), (0, 0, turn)


def make(scene):
    sky(rgb("#8fdcd6"), rgb("#c9f2ee"), 0.6)
    water = material("Floor", rgb("#4cc6c0"), rough=0.35)
    cube("Floor", (0, 0, -0.05), (120, 120, 0.1), water)
    yellow = material("Yellow", rgb("#ffcb14"), rough=0.22, coat=0.6)
    pink = material("Pink", rgb("#ff4f8b"), rough=0.22, coat=0.6)
    orange = material("Orange", rgb("#ff7a1a"), rough=0.3)
    black = material("Black", rgb("#141318"), rough=0.08)
    usual, other = duck(yellow, orange, black), duck(pink, orange, black)
    pick = chance(4)
    for j in range(-4, 9):
        for i in range(-9, 10):
            x, y = i * 2.0 + (j % 2) * 1.0, j * 1.75
            is_other = (i, j) == (1, 0)
            turn = math.radians(-150) if is_other else math.radians(-35) + pick.uniform(-0.05, 0.05)
            place(other if is_other else usual, x, y, turn)
    for part in usual + other:
        bpy.data.objects.remove(part)
    area((-7, -6, 10), (0, 2, 0), 1900, 5, rgb("#fff2dc"))
    area((10, 4, 8), (0, 2, 0), 700, 6, rgb("#d4f4ff"))
    camera((1.5, -12.5, 8.6), (1.5, 1.6, 0.3), lens=46, blur=2.8, focus=(2, 0, 0.8))
