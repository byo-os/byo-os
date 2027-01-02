#!/usr/bin/env python3
"""Draw the borders of flowers of the theme Illuminated: a vine with leaves, buds and flowers between two lines of gold, as
around the pages of old books. All of it is our own drawing. Needs Pillow.

    python3 draw.py
"""
import math
import pathlib
import random

from PIL import Image, ImageDraw, ImageFilter

here = pathlib.Path(__file__).parent
MORE = 4  # Drawn so many times as large, and then made smaller
PAGE, SHADE = (240, 226, 188), (226, 206, 160)
INK, GOLD, LIGHT = (70, 44, 22), (196, 148, 52), (250, 226, 142)
GREEN, LEAF = (62, 92, 48), [(84, 122, 58), (112, 146, 74), (58, 104, 84)]
PETALS = [(176, 42, 38), (40, 78, 138), (206, 112, 128), (122, 62, 130)]


class Drawing:
    def __init__(self, wide, high, scale):
        self.scale, self.by = scale, scale * MORE
        self.size = (wide, high)
        self.image = Image.new("RGBA", (wide * self.by, high * self.by), (0, 0, 0, 0))
        self.draw = ImageDraw.Draw(self.image)

    def shape(self, points, fill, line=INK, wide=0.45):
        points = [(x * self.by, y * self.by) for x, y in points]
        self.draw.polygon(points, fill=fill)
        if line:
            self.draw.line(points + points[:1], fill=line, width=max(round(wide * self.by), 1), joint="curve")

    def line(self, points, color, wide):
        points = [(x * self.by, y * self.by) for x, y in points]
        self.draw.line(points, fill=color, width=max(round(wide * self.by), 1), joint="curve")

    def dot(self, x, y, r, fill, line=INK):
        box = [(x - r) * self.by, (y - r) * self.by, (x + r) * self.by, (y + r) * self.by]
        self.draw.ellipse(box, fill=fill, outline=line, width=round(0.35 * self.by))

    def leaf(self, x, y, turn, long, color):
        """Pointed at both ends, with one half in the light"""
        def side(way, out):
            return [(x + math.cos(turn) * long * t - math.sin(turn) * way * out * math.sin(math.pi * t ** 0.8),
                     y + math.sin(turn) * long * t + math.cos(turn) * way * out * math.sin(math.pi * t ** 0.8))
                    for t in (i / 12 for i in range(13))]
        wide = long * 0.3
        self.shape(side(1, wide) + side(-1, wide)[::-1], color)
        bright = tuple(min(c + 42, 255) for c in color)
        self.shape(side(1, wide * 0.72) + side(0, 0)[::-1], bright, None)
        self.line(side(0, 0)[1:-2], GREEN, 0.3)

    def flower(self, x, y, r, color, turn=0.3, count=5):
        for i in range(count):
            a = turn + i * math.tau / count
            petal = [(x + math.cos(a) * r * 0.62 + math.cos(b) * r * 0.46, y + math.sin(a) * r * 0.62 + math.sin(b) * r * 0.46)
                     for b in (k * math.tau / 16 for k in range(16))]
            self.shape(petal, color)
        for i in range(count):
            a = turn + i * math.tau / count
            bright = tuple(min(c + 70, 255) for c in color)
            self.line([(x + math.cos(a) * r * 0.35, y + math.sin(a) * r * 0.35),
                       (x + math.cos(a) * r * 0.9, y + math.sin(a) * r * 0.9)], bright, 0.4)
        self.dot(x, y, r * 0.3, GOLD)
        self.dot(x - r * 0.07, y - r * 0.08, r * 0.12, LIGHT, None)

    def vine(self, at, long, swing, seed):
        """`at` gives the place for how far along it is, and how far from the middle. It ends as it has begun."""
        rng = random.Random(seed)
        wave = lambda t: swing * math.sin(math.tau * t / long)
        stem = [at(i / 4, wave(i / 4)) for i in range(round(long * 4) + 1)]
        self.line(stem, INK, 1.5)
        self.line(stem, GREEN, 0.9)
        step = long / 4
        for i in range(4):
            t = step * (i + 0.5)
            way = -1 if i % 2 else 1
            (x, y), (x2, y2) = at(t, wave(t)), at(t + 1, wave(t) - way * 1.4)
            self.leaf(x, y, math.atan2(y2 - y, x2 - x), swing * 1.35, rng.choice(LEAF))
        for i, t in enumerate((long * 0.25, long * 0.75)):
            self.flower(*at(t, wave(t) * 0.75), swing * 0.95, PETALS[(seed + i) % 4], rng.random())
        for t in (0.02, 0.5):
            self.dot(*at(long * t, swing * (0.9 if t else -0.9)), 0.75, GOLD)

    def save(self, name):
        size = (self.size[0] * self.scale, self.size[1] * self.scale)
        image = self.image.resize(size, Image.LANCZOS)
        image.save(here / (name + ("" if self.scale == 1 else f"@{self.scale}x") + ".png"), optimize=True)


def page(d, box, radius):
    """Parchment that is darker at the edges"""
    wide, high = d.image.size
    mask = Image.new("L", d.image.size)
    ImageDraw.Draw(mask).rounded_rectangle([c * d.by for c in box], radius * d.by, fill=255)
    middle = mask.resize((wide // 4, high // 4)).filter(ImageFilter.GaussianBlur(3 * d.by / 4)).resize((wide, high))
    color = Image.composite(Image.new("RGB", d.image.size, PAGE), Image.new("RGB", d.image.size, SHADE), middle)
    d.image.paste(color, (0, 0), mask)
    d.draw = ImageDraw.Draw(d.image)


def frame(name, edge, scale, seed):
    """Corners of `edge` pixels, and sides that go on after 48 pixels"""
    long = 48
    size = 2 * edge + long
    d = Drawing(size, size, scale)
    page(d, (0, 0, size, size), 4)
    for inset, color, wide in ((0.5, INK, 1), (1.5, GOLD, 1.2), (edge - 1.6, GOLD, 1), (edge - 0.8, INK, 0.4)):
        box = [c * d.by for c in (inset, inset, size - inset, size - inset)]
        d.draw.rounded_rectangle(box, max(4 - inset, 0) * d.by, outline=color, width=round(wide * d.by))
    middle, swing = edge / 2, (edge - 5) * 0.27
    d.vine(lambda t, by: (edge + t, middle + by), long, swing, seed)
    d.vine(lambda t, by: (size - middle + by, edge + t), long, swing, seed + 1)
    d.vine(lambda t, by: (size - edge - t, size - middle + by), long, swing, seed + 2)
    d.vine(lambda t, by: (middle + by, size - edge - t), long, swing, seed + 3)
    for i, (x, y) in enumerate(((middle, middle), (size - middle, middle), (size - middle, size - middle), (middle, size - middle))):
        # A square of gold leaf with a flower on it
        half = middle - 2.6
        square = [(x - half, y - half), (x + half, y - half), (x + half, y + half), (x - half, y + half)]
        d.shape(square, GOLD, INK, 0.5)
        d.shape([(a * 0.82 + x * 0.18, b * 0.82 + y * 0.18) for a, b in square], (214, 172, 78), None)
        for a in range(4):
            d.leaf(x, y, math.pi / 4 + a * math.pi / 2, half * 1.15, LEAF[a % 3])
        d.flower(x, y, half * 0.72, PETALS[(seed + i) % 4])
    d.save(name)


def side(name, edge, scale):
    """The vine is at the start of a list, and goes on below."""
    long, rest = 64, 8
    d = Drawing(edge + rest, long + 16, scale)
    page(d, (-20, -20, edge + rest + 20, long + 36), 0)
    d.line([(edge - 0.5, 0), (edge - 0.5, long + 16)], GOLD, 0.8)
    swing = edge * 0.24
    middle = (edge - 1) / 2
    d.vine(lambda t, by: (middle + by, 8 + t), long, swing, 1)
    # The same as at the other end, so that one doesn't see where it begins again
    part = d.image.crop((0, long * d.by, d.image.width, (long + 8) * d.by))
    d.image.paste(part, (0, 0))
    part = d.image.crop((0, 8 * d.by, d.image.width, 16 * d.by))
    d.image.paste(part, (0, (long + 8) * d.by))
    d.save(name)


for scale in (1, 2):
    for i, name in enumerate(("sheet", "alert", "popover")):
        frame(name, 22, scale, i)
    frame("menu", 16, scale, 1)
    side("source-list", 13, scale)
