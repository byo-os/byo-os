#!/usr/bin/env python3
"""Draws the frames of this theme: double outlines with thick bars at their sides, bars that go through all colors, marks to
line things up with, warning stripes, and the net behind what is in a window. It needs Pillow."""

from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

FOLDER = Path(__file__).parent
MORE = 4  # as many pixels as needed for smooth lines
BLACK, CLEAR = (6, 4, 3, 255), (0, 0, 0, 0)
ORANGE, DIM = (255, 140, 26, 255), (138, 68, 16, 255)
GREEN, FAINT, MINT = (46, 122, 92, 255), (24, 66, 52, 255), (92, 232, 160, 255)
GREY = (120, 124, 120, 255)
RED = (232, 36, 42, 255)
WHITE = (236, 240, 236, 255)
RAMP = [(232, 72, 44), (232, 176, 60), (134, 200, 60), (60, 188, 148), (60, 124, 224)]
WIDE, HIGH = 156, 90  # of the net that is repeated, which is very close to a regular hexagon


class Picture:
    """Something that is drawn in logical pixels"""

    def __init__(self, wide, high, scale, back=CLEAR):
        self.size, self.scale, self.k = (wide, high), scale, scale * MORE
        self.image = Image.new("RGBA", (wide * self.k, high * self.k), back)
        self.draw = ImageDraw.Draw(self.image)

    def rect(self, x, y, w, h, color, round_=0):
        k = self.k
        box = [x * k, y * k, (x + w) * k - 1, (y + h) * k - 1]
        self.draw.rounded_rectangle(box, round_ * k, fill=color)

    def outline(self, x, y, w, h, color, wide=1.0, round_=0, fill=None):
        k = self.k
        box = [x * k, y * k, (x + w) * k - 1, (y + h) * k - 1]
        self.draw.rounded_rectangle(box, round_ * k, outline=color, width=round(wide * k), fill=fill)

    def cross(self, x, y, color, size=7):
        """A mark to line things up with, whose middle is the pixel at a place"""
        half = size // 2
        self.rect(x - half, y, size, 1, color)
        self.rect(x, y - half, 1, size, color)

    def ramp(self, x, y, w, h, fade=1.0):
        k = self.k
        for i in range(round(w * k)):
            at = i / (w * k) * (len(RAMP) - 1)
            a, b = RAMP[int(at)], RAMP[min(int(at) + 1, len(RAMP) - 1)]
            color = tuple(round((p + (q - p) * (at % 1)) * fade) for p, q in zip(a, b))
            self.draw.rectangle([x * k + i, y * k, x * k + i, (y + h) * k - 1], fill=(*color, 255))

    def save(self, name):
        size = tuple(s * self.scale for s in self.size)
        image = self.image.resize(size, Image.Resampling.LANCZOS)
        image.save(FOLDER / f"{name}{'@2x' if self.scale == 2 else ''}.png", optimize=True)


def window_frame(scale, name, line, bar, mark):
    """Around a window: 20 pixels at the sides, 16 above and 28 below, where there is something written"""
    w, h = 160, 150
    p = Picture(w, h, scale)
    p.rect(6, 4, w - 12, h - 8, BLACK, 8)
    p.outline(9, 4, w - 18, h - 8, line, 2, 9)
    p.outline(13, 8, w - 26, h - 16, line, 1, 5)
    # Thick bars at the sides of the corners
    for x in (0, w - 6):
        for y in (12, h - 50):
            p.rect(x, y, 6, 38, bar, 3)
    # What is written below the window is in a box of its own.
    p.rect(13, h - 29, w - 26, 1, line)
    # Marks where the lines are interrupted
    for y in (3, h - 9):
        for x in (52, w - 56):
            p.rect(x - 2, y, 9, 6, BLACK)
            p.rect(x, y, 1, 6, mark)
            p.rect(x + 4, y, 1, 6, mark)
    p.save(name)


def panel(scale):
    """Around a group of settings: a green line with brackets at the corners and marks in them"""
    w, h = 96, 72
    p = Picture(w, h, scale)
    p.outline(0, 0, w, h, FAINT, 1, 2, fill=(6, 10, 8, 235))
    p.outline(3, 3, w - 6, h - 6, GREEN, 1, 2)
    for x, dx in ((0, 1), (w - 1, -1)):
        for y, dy in ((0, 1), (h - 1, -1)):
            left, top = min(x, x + 13 * dx), min(y, y + 13 * dy)
            p.rect(left, y if dy > 0 else y - 1, 14, 2, GREEN)
            p.rect(x if dx > 0 else x - 1, top, 2, 14, GREEN)
            p.cross(x + 9 * dx, y + 9 * dy, WHITE, 5)
    p.save("form-group")


def side_item(scale, name, fade, fill, is_bright):
    """A level: a thick and a thin bar through all colors, with what it is called below"""
    w, h = 200, 34
    p = Picture(w, h, scale)
    if fill:
        p.rect(0, 9, w, h - 9, fill)
    p.ramp(0, 0, w, 5, fade)
    p.ramp(0, 6, w, 1.5, fade)
    if is_bright:
        p.rect(0, 9, 4, h - 9, MINT)
    p.save(name)


def stripes(scale, name, color, back):
    """Warning stripes above and below a question"""
    w, h, band = 72, 96, 9
    p = Picture(w, h, scale)
    p.rect(0, 0, w, h, BLACK)
    k = p.k
    for y in (3, h - 3 - band):
        p.rect(4, y, w - 8, band, back)
        part = Image.new("RGBA", (w * k, band * k), CLEAR)
        draw = ImageDraw.Draw(part)
        for i in range(-2, 6):
            x = (4 + i * 16) * k
            draw.polygon([(x, band * k), (x + 8 * k, band * k), (x + 14 * k, 0), (x + 6 * k, 0)], fill=color)
        cut = part.crop((4 * k, 0, (w - 4) * k, band * k))
        p.image.paste(cut, (4 * k, y * k), cut)
    p.outline(0, 0, w, h, color, 2, 3)
    p.save(name)


def danger(scale, name, color, back):
    """A button that does harm, between warning stripes"""
    w, h, side = 72, 28, 10
    p = Picture(w, h, scale)
    k = p.k
    p.rect(0, 0, w, h, back)
    for x in (0, w - side):
        part = Image.new("RGBA", (side * k, h * k), BLACK)
        draw = ImageDraw.Draw(part)
        for i in range(-3, 6):
            y = (i * 9 + 2) * k
            draw.polygon([(0, y + 4.5 * k), (side * k, y + (4.5 - side) * k), (side * k, y - side * k), (0, y)], fill=color)
        p.image.paste(part, (x * k, 0))
    for x in (side, w - side - 1):
        p.rect(x, 0, 1, h, BLACK)
    p.outline(0, 0, w, h, color, 1)
    p.save(name)


def cell(scale, name, line, fill, inner=None):
    """A button as a cell of the net, with points at its sides"""
    w, h, tip = 64, 32, 9
    p = Picture(w, h, scale)
    k = p.k

    def shape(by, color):
        # As far from the edge at the slanted sides as at the others
        x, t = by * 1.15, tip
        points = [(x, h / 2), (t + by * 0.57, by), (w - t - by * 0.57, by), (w - x, h / 2), (w - t - by * 0.57, h - by),
                  (t + by * 0.57, h - by)]
        p.draw.polygon([(a * k, b * k) for a, b in points], fill=color)

    shape(0, line)
    shape(1.5, fill if inner is None else BLACK)
    if inner is not None:
        shape(3, inner)
        shape(4, fill)
    p.save(name)


def net(scale, across, color, wide):
    """A honeycomb with so many cells from left to right, with a pixel around it for the edge"""
    k = scale * MORE
    image = Image.new("RGB", ((WIDE + 2) * k, (HIGH + 2) * k))
    draw = ImageDraw.Draw(image)
    w, h = WIDE * k / across, HIGH * k / across
    for i in range(-1, across + 2):
        for j in range(-1, across + 2):
            x, y = i * w + k, j * h + k
            at = lambda a, b: (x + a * w, y + b * h)
            lines = [((0, 0.5), (1 / 6, 0)), ((1 / 6, 0), (0.5, 0)), ((0.5, 0), (4 / 6, 0.5)), ((4 / 6, 0.5), (1, 0.5))]
            lines += [((4 / 6, 0.5), (0.5, 1)), ((1 / 6, 1), (0, 0.5))]
            for a, b in lines:
                draw.line([at(*a), at(*b)], fill=color, width=round(wide * k))
    return image


def content(scale):
    far, near = net(scale, 3, (8, 28, 28), 0.8), net(scale, 1, (16, 62, 48), 1.2)
    k = scale * MORE
    draw = ImageDraw.Draw(near)
    for a, b in ((1 / 6, 0), (4 / 6, 0.5)):
        x, y = (a * WIDE + 1) * k, (b * HIGH + 1) * k
        for dy in (0, HIGH * k):
            box = [x - 4 * k, y + dy - 2 * k, x + 4 * k, y + dy + 2 * k]
            draw.ellipse(box, outline=(40, 120, 88), width=k)
    # A mark in the middle of each cell
    for a, b in ((1 / 3, 0.5), (5 / 6, 0), (5 / 6, 1)):
        x, y = round(a * WIDE + 1) * k, round(b * HIGH + 1) * k
        draw.rectangle([x - 3 * k, y, x + 4 * k - 1, y + k - 1], fill=GREY[:3])
        draw.rectangle([x, y - 3 * k, x + k - 1, y + 4 * k - 1], fill=GREY[:3])
    image = ImageChops.lighter(ImageChops.lighter(far, near), Image.new("RGB", far.size, BLACK[:3]))
    image = image.resize(((WIDE + 2) * scale, (HIGH + 2) * scale), Image.Resampling.LANCZOS)
    image = image.quantize(64, dither=Image.Dither.NONE)
    image.save(FOLDER / f"window-content{'@2x' if scale == 2 else ''}.png", optimize=True)


def main():
    for scale in (1, 2):
        window_frame(scale, "window-frame", DIM, DIM, GREY)
        window_frame(scale, "window-frame-active", ORANGE, ORANGE, WHITE)
        panel(scale)
        side_item(scale, "side-item", 0.62, None, False)
        side_item(scale, "side-item-hover", 0.85, (12, 40, 30, 255), False)
        side_item(scale, "side-item-selected", 1.0, (18, 70, 52, 255), True)
        stripes(scale, "alert", ORANGE, BLACK)
        danger(scale, "button-danger", RED, RED)
        danger(scale, "button-danger-hover", (255, 84, 72, 255), (255, 84, 72, 255))
        danger(scale, "button-danger-pressed", WHITE, WHITE)
        danger(scale, "button-danger-disabled", (92, 24, 22, 255), (40, 12, 11, 255))
        cell(scale, "bubble", GREEN, BLACK)
        cell(scale, "bubble-solid", GREEN, BLACK)
        cell(scale, "bubble-disabled", FAINT, BLACK)
        cell(scale, "bubble-quiet", FAINT, BLACK)
        cell(scale, "bubble-accent", MINT, MINT)
        cell(scale, "bubble-danger", RED, RED)
        cell(scale, "bubble-hover", MINT, (14, 54, 38, 255))
        cell(scale, "bubble-pressed", MINT, (20, 80, 56, 255))
        cell(scale, "bubble-selected", MINT, (18, 70, 52, 255), GREEN)
        content(scale)


main()
