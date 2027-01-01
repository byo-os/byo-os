"""Our three letters as thick shiny plastic, on a soft floor"""

from common import GREEN, PINK, YELLOW, area, camera, cube, letter, material, rgb, sky


def make(scene):
    sky(rgb("#d8dcf0"), rgb("#f4f5ff"), 0.55)
    floor = material("Floor", rgb("#dfe3ff"), rough=0.45)
    cube("Floor", (0, 0, -0.05), (60, 60, 0.1), floor)
    wall = cube("Wall", (0, 9, 10), (60, 0.2, 24), floor)
    wall.rotation_euler = (-0.25, 0, 0)
    places = [(-1.14, 0.1, 0.10), (0.0, -0.12, -0.05), (1.17, 0.12, -0.12)]
    for i, (color, (x, y, turn)) in enumerate(zip((GREEN, PINK, YELLOW), places)):
        # Full colors look like lamps in light.
        color = tuple(0.02 + 0.86 * c for c in color)
        made = letter(i, material(f"Plastic {i}", color, rough=0.16, coat=1.0), deep=0.52, round_=0.085)
        made.location = (x, y, 0.5)
        made.rotation_euler[2] = turn
    area((-4, -4, 6), (0, 0, 0.5), 380, 4, rgb("#fff3e4"))
    area((5, -2, 3), (0, 0, 0.5), 120, 3, rgb("#dbe6ff"))
    area((0, 5, 5), (0, 0, 0.5), 160, 3)
    camera((1.1, -6.2, 1.8), (0, 0, 0.55), lens=56, blur=4, focus=(0, -0.3, 0.5))
