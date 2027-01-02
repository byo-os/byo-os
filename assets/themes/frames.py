#!/usr/bin/env python3
"""Draw the frames around windows of our themes that look like a thing: a book, a desk, a device in a rack, a monitor, a cookie and
so on. All of it is computed here, and nothing is traced or taken from elsewhere. Needs Pillow and NumPy.

    python3 assets/themes/frames.py            all of them
    python3 assets/themes/frames.py gingerbread
"""
import pathlib
import sys

import numpy as np
from PIL import Image

here = pathlib.Path(__file__).parent
MORE = 3  # Drawn so many times as large, and then made smaller


def rgb(text):
    return np.array([int(text[i : i + 2], 16) for i in (1, 3, 5)], np.float32) / 255


class Art:
    """A picture in pixels of the theme, whatever its scale is. Light comes from the top left."""

    def __init__(self, scale, wide, high, slices):
        self.k, self.scale = scale * MORE, scale
        self.w, self.h, self.slices = wide, high, slices
        y, x = np.mgrid[0 : high * self.k, 0 : wide * self.k].astype(np.float32)
        self.x, self.y = (x + 0.5) / self.k, (y + 0.5) / self.k
        self.color = np.zeros((*x.shape, 3), np.float32)
        self.alpha = np.zeros(x.shape, np.float32)

    # How far everything is from a shape, less than 0 inside it
    def box(self, x0, y0, x1, y1, r=0.0):
        dx = np.abs(self.x - (x0 + x1) / 2) - (x1 - x0) / 2 + r
        dy = np.abs(self.y - (y0 + y1) / 2) - (y1 - y0) / 2 + r
        return np.hypot(np.maximum(dx, 0), np.maximum(dy, 0)) + np.minimum(np.maximum(dx, dy), 0) - r

    def cut(self, by, c):
        """All of it, as far from its edge as `by`, with corners that are cut off"""
        dx, dy = np.abs(self.x - self.w / 2) - self.w / 2 + by, np.abs(self.y - self.h / 2) - self.h / 2 + by
        return np.maximum(np.maximum(dx, dy), (dx + dy + c) * 0.7071)

    def dot(self, x, y, r):
        return np.hypot(self.x - x, self.y - y) - r

    def bar(self, x0, y0, x1, y1, r):
        dx, dy = x1 - x0, y1 - y0
        t = np.clip(((self.x - x0) * dx + (self.y - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0, 1)
        return np.hypot(self.x - x0 - dx * t, self.y - y0 - dy * t) - r

    def paint(self, far, color, most=1.0, soft=0.0):
        """Whatever is inside. With `soft`, it ends slowly, such as a shadow."""
        edge = 0.5 - far * self.k if not soft else 1 / (1 + np.exp(np.clip(far / soft * 4, -50, 50)))
        m = np.clip(edge, 0, 1) * most
        color = np.broadcast_to(np.clip(color, 0, 1), self.color.shape)
        rest = self.alpha * (1 - m)
        alpha = m + rest
        safe = np.maximum(alpha, 1e-6)[..., None]
        self.color = (color * m[..., None] + self.color * rest[..., None]) / safe
        self.alpha = alpha

    def line(self, far, color, wide, most=1.0, soft=0.0):
        self.paint(np.abs(far) - wide / 2, color, most, soft)

    def light(self, height, strong=1.0):
        """How bright a surface of this height is, with 0 for a level one"""
        dy, dx = np.gradient(height, 1 / self.k)
        return np.clip((-dx * 0.55 - dy * 0.83) * strong, -1, 1)

    def dome(self, far, edge):
        """A height that gets round within `edge` of the outline"""
        t = np.clip(-far / edge, 0, 1)
        return np.sqrt(1 - (1 - t) ** 2) * edge

    def noise(self, seed, fine, along=1.0, upright=False):
        """Something uneven that repeats where the image does, longer in one direction"""
        top, right, bottom, left = self.slices
        across, down = (self.w - left - right) * self.k, (self.h - top - bottom) * self.k
        n = np.random.default_rng(seed).normal(size=(down, across))
        fy, fx = np.fft.fftfreq(down, 1 / self.k)[:, None], np.fft.fftfreq(across, 1 / self.k)[None]
        if upright:
            fx, fy = fx, fy * along
        else:
            fx, fy = fx * along, fy
        f = np.hypot(fx, fy)
        n = np.real(np.fft.ifft2(np.fft.fft2(n) * np.exp(-((f * fine) ** 2)) * (f > 0)))
        n = (n / (n.std() + 1e-9)).astype(np.float32)
        iy = (np.arange(self.h * self.k) - top * self.k) % down
        ix = (np.arange(self.w * self.k) - left * self.k) % across
        return n[iy][:, ix]

    def image(self, colors=256):
        a = self.alpha[..., None]
        all_ = np.concatenate([self.color * a, a], -1)
        h, w = self.h * self.scale, self.w * self.scale
        all_ = all_.reshape(h, MORE, w, MORE, 4).mean((1, 3))
        alpha = np.maximum(all_[..., 3:], 1e-6)
        out = np.concatenate([all_[..., :3] / alpha, all_[..., 3:]], -1)
        out = Image.fromarray((np.clip(out, 0, 1) * 255 + 0.5).astype(np.uint8), "RGBA")
        return out.quantize(colors, Image.Quantize.FASTOCTREE, dither=Image.Dither.NONE)


def shade(color, by):
    """Lighter above 0, and darker below"""
    by = by[..., None] if isinstance(by, np.ndarray) else by
    return color + np.maximum(by, 0) * (1 - color) + np.minimum(by, 0) * color


def corners(art):
    """(x, y, direction to the right, direction down) of each corner"""
    return [(0, 0, 1, 1), (art.w, 0, -1, 1), (0, art.h, 1, -1), (art.w, art.h, -1, -1)]


def screw(art, x, y, r, metal, turn):
    far = art.dot(x, y, r)
    art.paint(art.dot(x + 0.5, y + 0.8, r + 0.6), rgb("#000000"), 0.5, 1.2)
    art.paint(far, shade(metal, art.light(art.dome(far, r * 0.8), 0.8) * 0.6))
    a, b = np.cos(turn) * r * 0.7, np.sin(turn) * r * 0.7
    art.paint(art.bar(x - a, y - b + 0.5, x + a, y + b + 0.5, r * 0.15), rgb("#ffffff"), 0.35)
    art.paint(art.bar(x - a, y - b, x + a, y + b, r * 0.16), metal * 0.18)


def wood(art, color, sides, seed=3):
    """Four boards that meet at the corners at an angle, with the grain along each of them"""
    top, right, bottom, left = sides
    lying = art.noise(seed, 0.55, 14) * 0.6 + art.noise(seed + 1, 2.2, 7) * 0.7
    upright = art.noise(seed + 2, 0.55, 14, True) * 0.6 + art.noise(seed + 3, 2.2, 7, True) * 0.7
    near = np.stack([art.y / top, (art.w - art.x) / right, (art.h - art.y) / bottom, art.x / left])
    side = near.argmin(0)
    grain = np.where((side == 0) | (side == 2), lying, upright)
    near.sort(0)
    light = np.choose(side, [0.10, -0.14, -0.2, 0.04])
    seam = np.exp(-(((near[1] - near[0]) * 9) ** 2)) * -0.5
    return shade(color, grain * 0.16 + light + seam)


def illuminated(scale, active):
    """The cover of a book: leather with lines of gold, metal at the corners, and the edges of its pages"""
    art = Art(scale, 232, 232, (64, 64, 64, 64))
    far = art.box(0.5, 0.5, art.w - 0.5, art.h - 0.5, 9)
    leather = rgb("#6c1c18" if active else "#5e4634")
    grains = art.noise(5, 1.5) * 0.35 + art.noise(6, 0.6) * 0.12
    bump = art.light(art.dome(far, 5) * 0.8 + grains * 0.5, 0.55)
    art.paint(far, shade(leather, bump * 0.5 + art.noise(8, 9) * 0.05))
    gold, dark = rgb("#d8a848" if active else "#b09460"), rgb("#3c1408")
    for by, wide in ((5.5, 1.3), (8, 0.6)):
        art.line(far + by - 0.6, dark, wide + 0.3, 0.7)
        art.line(far + by, gold, wide)
    # The pages are a bit smaller than the cover.
    pages = art.box(11, 11, art.w - 11, art.h - 11, 3)
    art.paint(pages - 1, rgb("#1c0804"), 0.8, 1.5)
    lines = 0.5 + 0.5 * np.sin(-pages * 6.0)
    art.paint(pages, shade(rgb("#e8d6a8"), -0.32 * lines - 0.1))
    metal = rgb("#dcae50" if active else "#b89c68")
    for x, y, a, b in corners(art):
        u, v = (art.x - x) * a, (art.y - y) * b
        # Three arcs make a point at each arm, and one in the middle.
        edge = np.maximum(far + 0.8, u + v - 66)
        for cx, cy, r in ((46, 20, 15), (20, 46, 15), (37, 37, 14.5)):
            edge = np.maximum(edge, r - np.hypot(u - cx, v - cy))
        edge = np.maximum(edge, np.maximum(u, v) - 58)
        edge = np.maximum(edge, np.minimum(u, v) - 24)
        art.paint(edge - 1, rgb("#180604"), 0.65, 2.2)
        height = art.dome(edge, 2.6) + art.noise(9, 3) * 0.05
        # Curls that were carved into it
        curl = np.hypot(u - 8.5, v - 8.5)
        ring = np.abs(curl - 7.2)
        for cx, cy in ((26, 8), (8, 26), (42, 7), (7, 42)):
            r = np.hypot(u - cx, v - cy)
            ring = np.minimum(ring, np.abs(r - 3.6 + np.arctan2(v - cy, u - cx) * 0.55))
        height = height - np.exp(-((ring / 0.7) ** 2)) * 0.9
        art.paint(edge, shade(metal, art.light(height, 0.75) * 0.75 - 0.08))
        art.line(edge, rgb("#4c2c08"), 0.8, 0.9)
        stud = np.hypot(u - 8.5, v - 8.5) - 5.0
        art.paint(stud - 0.6, rgb("#2c1404"), 0.9)
        gem = rgb("#1c5c8c" if active else "#5c6c78")
        art.paint(stud, shade(gem, art.light(art.dome(stud, 5.4), 0.7) * 0.8))
        art.paint(art.dot(x + 8.5 * a - 1.7, y + 8.5 * b - 1.9, 1.2), rgb("#ffffff"), 0.85, 0.8)
    return art


def captains_desk(scale, active):
    """Mahogany with brass at the corners"""
    art = Art(scale, 232, 232, (60, 60, 60, 60))
    far = art.box(0.5, 0.5, art.w - 0.5, art.h - 0.5, 5)
    art.paint(far, wood(art, rgb("#7c3a20" if active else "#6a4430"), (14, 14, 14, 14)))
    art.paint(far, rgb("#ffe0b0"), 0.0)
    shine = art.light(np.minimum(art.dome(far, 4), 9), 0.8)
    art.paint(far, np.where(shine[..., None] > 0, rgb("#ffd8a0"), rgb("#1c0600")), np.abs(shine) * 0.55)
    inner = art.box(13, 13, art.w - 13, art.h - 13, 2)
    art.line(inner, rgb("#200a04"), 2.4)
    art.line(inner + 0.4, rgb("#e8b858" if active else "#a89070"), 1.0)
    brass = rgb("#e0ac48" if active else "#b09a68")
    for i, (x, y, a, b) in enumerate(corners(art)):
        u, v = (art.x - x) * a, (art.y - y) * b
        arm = lambda p, q: np.maximum(np.abs(q - 6.6) - 6.0, np.hypot(np.maximum(p - 42, 0), q - 6.6) - 6.0)
        edge = np.maximum(np.minimum(arm(u, v), arm(v, u)), far + 0.4)
        art.paint(edge - 0.8, rgb("#140400"), 0.7, 2.0)
        height = art.dome(edge, 2.0)
        streaks = art.noise(20 + i, 0.5, 10) * 0.05
        art.paint(edge, shade(brass, art.light(height, 0.8) * 0.8 + streaks))
        art.line(edge + 2.6, rgb("#5c3408"), 0.6, 0.5)
        for p, q, t in ((38, 6.6, 0.5), (6.6, 38, 2.0), (8.5, 8.5, 1.2)):
            screw(art, x + p * a, y + q * b, 2.7, brass, t + i)
    return art


def rack_unit(scale, active):
    """A device with ears at both sides, which screws hold in a rack"""
    art = Art(scale, 232, 200, (72, 56, 72, 56))
    far = art.box(0.5, 0.5, art.w - 0.5, art.h - 0.5, 3)
    steel = rgb("#8a8d96" if active else "#63666e")
    brushed = art.noise(31, 0.35, 40) * 0.09 + art.noise(32, 1.4, 30) * 0.05
    slope = 0.14 * np.cos(art.y / art.h * np.pi)
    height = art.dome(far, 1.8)
    art.paint(far, shade(steel, brushed + slope * 0 + art.light(height, 0.9) * 0.7))
    art.line(far, rgb("#08080a"), 1.0)
    # The front sticks out between both ears.
    front = art.box(20, 2.5, art.w - 20, art.h - 2.5, 2)
    art.paint(front - 1.5, rgb("#000000"), 0.7, 2.5)
    art.paint(front, shade(rgb("#3a3c44" if active else "#33353b"), brushed + art.light(art.dome(front, 1.6), 0.9) * 0.6))
    art.line(front, rgb("#060608"), 0.8)
    for x, a in ((0, 1), (art.w, -1)):
        for y in (22, art.h - 22):
            # A slot that is longer than the screw in it
            slot = art.bar(x + 9 * a, y - 3, x + 9 * a, y + 3, 5.4)
            art.paint(slot - 1.0, rgb("#ffffff"), 0.35)
            art.paint(slot, rgb("#050506"))
            screw(art, x + 9 * a, y, 5.0, rgb("#c8ccd4" if active else "#8a8d94"), 0.6 + y + a)
        for y in range(44, 62, 6):
            for yy in (y, art.h - y):
                hole = art.bar(x + 5.5 * a, yy, x + 12.5 * a, yy, 1.1)
                art.paint(hole + 0.0, rgb("#08080a"))
    return art


def phosphor(scale, active):
    """The case of a monitor, with its glass deep inside"""
    art = Art(scale, 232, 232, (76, 76, 76, 76))
    far = art.box(0.5, 0.5, art.w - 0.5, art.h - 0.5, 15)
    case = rgb("#4a4e48")
    rough = art.noise(41, 0.45) * 0.045
    art.paint(far, shade(case, art.light(art.dome(far, 6), 0.55) * 0.55 + rough))
    art.line(far, rgb("#0c0e0c"), 1.0)
    groove = art.box(7, 7, art.w - 7, art.h - 7, 11)
    art.line(groove, rgb("#141614"), 1.0, 0.8)
    art.line(groove - 0.9, rgb("#c8d0c4"), 0.6, 0.25)
    # Sides that go down to the glass, each in another light
    hole = art.box(13, 12, art.w - 13, art.h - 30, 13)
    near = np.stack([art.y - 12, art.w - 13 - art.x, art.h - 30 - art.y, art.x - 13])
    weight = np.exp(-near / 1.6)
    weight /= weight.sum(0)
    sides = (weight * np.array([0.10, 0.30, 0.46, 0.20])[:, None, None]).sum(0)
    art.paint(hole, rgb("#6c7268") * sides[..., None] * 1.25 + rough[..., None] * 0.3)
    art.line(hole, rgb("#080a08"), 1.2, 0.9)
    glass = art.box(21, 19, art.w - 21, art.h - 37, 10)
    art.paint(glass - 2, rgb("#4ce48c" if active else "#123c22"), 0.55 if active else 0.3, 7)
    art.paint(glass, rgb("#031009"))
    # A lamp
    x, y = art.w - 11.5, art.h - 22
    art.paint(art.dot(x, y, 3.6), rgb("#0a0c0a"))
    lamp = rgb("#58ff9c" if active else "#1c5030")
    if active:
        art.paint(art.dot(x, y, 2.5), lamp, 0.8, 5)
    art.paint(art.dot(x, y, 2.4), lamp)
    art.paint(art.dot(x - 0.7, y - 0.8, 0.7), rgb("#ffffff"), 0.8)
    return art


def hologram(scale, active):
    """Panes of light with cut corners, brackets, and a scale along the edges"""
    art = Art(scale, 216, 192, (60, 60, 60, 60))
    line, warm = rgb("#9cd8ff" if active else "#3c6484"), rgb("#ffb454" if active else "#5c5444")
    far = art.cut(3, 22)
    art.paint(far, rgb("#0c2034"), 0.9)
    art.line(far, line, 5, 0.22 if active else 0.08, 4)
    art.line(far, line, 1.0, 0.85)
    art.line(art.cut(7, 20), line, 0.7, 0.35)
    # Every 8 pixels, and longer ones every 32
    for long, every in ((2, 8), (4, 24)):
        u, v = (art.x - 60) % every, (art.y - 60) % every
        mid = (art.x > 50) & (art.x < art.w - 50)
        rows = np.minimum(np.abs(u - 0.5), 9) - 0.4
        for y0, y1 in ((4, 4 + long), (art.h - 4 - long, art.h - 4)):
            art.paint(np.where(mid & (art.y > y0) & (art.y < y1), rows, 9), line, 0.55)
        mid = (art.y > 50) & (art.y < art.h - 50)
        rows = np.minimum(np.abs(v - 0.5), 9) - 0.4
        for x0, x1 in ((4, 4 + long), (art.w - 4 - long, art.w - 4)):
            art.paint(np.where(mid & (art.x > x0) & (art.x < x1), rows, 9), line, 0.55)
    for x, y, a, b in corners(art):
        u, v = (art.x - x) * a, (art.y - y) * b
        edge = np.abs(art.cut(3, 22)) - 1.7
        reach = np.maximum(u, v) - 46
        art.paint(np.maximum(edge, reach), line, 0.25 if active else 0.0, 3)
        art.paint(np.maximum(edge, reach), line)
        # A wedge in the corner that was cut off
        wedge = np.maximum(np.maximum(-u + 1.5, -v + 1.5), (u + v - 15) * 0.7071)
        art.paint(wedge, warm)
    return art


def light_grid(scale, active):
    """Tubes of light in black glass, and lines of a circuit that leave them"""
    art = Art(scale, 216, 216, (64, 64, 64, 64))
    light, core = rgb("#28d8e8" if active else "#14505e"), rgb("#e4fdff" if active else "#2c7c8c")
    far = art.box(0.5, 0.5, art.w - 0.5, art.h - 0.5, 17)
    art.paint(far, rgb("#02060c"))
    art.line(far, rgb("#0c3440"), 1.0)

    def tube(line, wide, strong=1.0):
        if active:
            art.paint(np.maximum(np.abs(line) - wide, far), light, 0.55 * strong, 4.5)
        art.line(line, light, wide, strong)
        art.line(line, core, wide * 0.42, strong)

    tube(art.box(5, 5, art.w - 5, art.h - 5, 13), 2.2)
    inner = art.box(10.5, 10.5, art.w - 10.5, art.h - 10.5, 9)
    art.line(inner, light, 0.8, 0.5)
    for x, y, a, b in corners(art):
        u, v = (art.x - x) * a, (art.y - y) * b
        # Brighter pieces at the corners, which end in a ring
        for p, q in ((u, v), (v, u)):
            stub = np.maximum(np.abs(q - 10.5) - 1.1, np.maximum(p - 52, 22 - p))
            art.paint(stub, core if active else light, 0.9)
            ring = np.hypot(p - 55, q - 10.5) - 2.6
            art.paint(ring, rgb("#02060c"))
            art.line(ring, light, 1.1)
    return art


def blueprint(scale, active):
    """The edge of a technical drawing, with the marks that say where something is on it"""
    art = Art(scale, 224, 224, (52, 52, 52, 52))
    white = rgb("#e8f2ff" if active else "#84a4cc")
    far = art.box(0, 0, art.w, art.h, 0)
    art.paint(far, shade(rgb("#164a82"), art.noise(61, 6) * 0.02 + art.noise(62, 0.5) * 0.02))
    art.line(art.box(1.5, 1.5, art.w - 1.5, art.h - 1.5), white, 0.8, 0.7)
    sheet = art.box(14, 14, art.w - 14, art.h - 22)
    art.line(sheet, white, 2.0)
    # Fields of 40 pixels, with an arrow at each
    for at, size, top in ((art.x, art.w, True), (art.y, art.h, False)):
        other = art.y if top else art.x
        end = (art.h - 22) if top else (art.w - 14)
        last = art.h if top else art.w
        tick = np.abs((at - 52) % 40 - 20)
        mid = (at > 52) & (at < size - 52)
        for lo, hi in ((1.5, 14), (end, last - 1.5)):
            art.paint(np.where(mid & (other > lo) & (other < hi), tick - 0.45, 9), white, 0.8)
        small = np.abs((at - 52) % 8 - 4) - 0.35
        for lo, hi in ((11, 14), (end, end + 3)):
            art.paint(np.where(mid & (other > lo) & (other < hi), small, 9), white, 0.55)
    for x, y, a, b in corners(art):
        cx, cy = x + 7.5 * a, y + (7.5 if b > 0 else -11) * b * (1 if b > 0 else -1) * (1 if b > 0 else 1)
        cy = 7.5 if b > 0 else art.h - 11
        art.line(art.dot(cx, cy, 3.6), white, 0.8)
        art.paint(art.bar(cx - 5.5, cy, cx + 5.5, cy, 0.35), white)
        art.paint(art.bar(cx, cy - 5.5, cx, cy + 5.5, 0.35), white)
    return art


def sketchbook(scale, active):
    """A pad of paper with a wire through holes at the top"""
    art = Art(scale, 224, 224, (40, 28, 36, 28))
    wob = lambda seed: art.noise(seed, 9) * 0.35
    ink = rgb("#2c2c34" if active else "#8c8a88")
    # Three more sheets below it
    for i, by in ((3, 0.5), (2, 2.8), (1, 5.1)):
        sheet = art.box(4 - i * 0.4, 14, art.w - by, art.h - by, 4) + wob(70 + i)
        art.paint(sheet, shade(rgb("#f2ecdc"), -0.05 * i))
        art.line(sheet, ink, 0.8, 0.75)
    page = art.box(3.5, 11, art.w - 8, art.h - 8, 5) + wob(75)
    art.paint(page, rgb("#fffdf6"))
    art.line(page, ink, 1.5)
    # 7 rings in each piece that repeats
    u = (art.x - 28) % 24 - 12
    for x in (-4.0, 4.0):
        hole = np.hypot(u - x, art.y - 19) - 2.6
        art.paint(hole, rgb("#4c463c"), 0.85)
    for x in (-4.0, 4.0):
        t = np.clip((art.y - 4) / 14, 0, 1)
        wire = np.maximum(np.abs(u - x) - 1.3, np.maximum(4.0 - art.y, art.y - 19))
        cap = np.hypot(u - x, np.maximum(art.y - 19, 0)) - 1.3
        art.paint(np.where(art.y > 18, cap, wire) - 0.7, ink)
        art.paint(np.where(art.y > 18, cap, wire), shade(rgb("#c4c8d0"), 0.8 - 1.5 * np.abs(t - 0.35)))
    over = np.maximum(np.abs(u) - 4.0, np.abs(art.y - 3.8) - 1.3)
    art.paint(over - 0.7, ink)
    art.paint(over, rgb("#eef0f4"))
    return art


def candy_shell(scale, active):
    """A tube of colored gel, with a drop of another color at each corner"""
    art = Art(scale, 216, 216, (60, 60, 60, 60))
    wide = 13.0
    far = art.box(0.5, 0.5, art.w - 0.5, art.h - 0.5, 20)
    gel, deep = (rgb("#4cd0d4"), rgb("#06606c")) if active else (rgb("#b4ccd0"), rgb("#6c8a90"))
    t = np.clip(-far / wide, 0, 1)
    dx, dy = art.x - art.w / 2, art.y - art.h / 2
    up = np.where(np.abs(dy) / art.h > np.abs(dx) / art.w, -np.sign(dy), -np.sign(dx) * 0.6)
    # Light goes through it, and comes out at the other side.
    through = np.clip(0.5 - up * (0.5 - t) * 1.5, 0, 1)
    art.paint(far, deep + (gel - deep) * through[..., None])
    rim = np.minimum(t, 1 - t)
    art.paint(far, deep * 0.7, np.clip(1 - rim * 9, 0, 1) * 0.75)
    shine = np.exp(-(((t - 0.27) / 0.11) ** 2)) * np.clip(0.55 + 0.45 * up, 0, 1)
    art.paint(far, rgb("#ffffff"), shine * 0.85)
    glow = np.exp(-(((t - 0.72) / 0.13) ** 2)) * np.clip(0.35 - 0.35 * up, 0, 1)
    art.paint(far, rgb("#d8fff8"), glow * 0.7)
    art.line(far, deep * 0.55, 1.0)
    drop = rgb("#ff8c1c") if active else rgb("#c8b8a0")
    for x, y, a, b in corners(art):
        cx, cy, r = x + 9 * a, y + 9 * b, 8.5
        ball = art.dot(cx, cy, r)
        art.paint(art.dot(cx + 0.5, cy + 1.5, r + 1), rgb("#00282c"), 0.55, 3)
        low = np.clip((art.y - cy) / r * 0.5 + 0.5, 0, 1)[..., None]
        art.paint(ball, drop * 0.62 + (np.minimum(drop * 1.25 + 0.12, 1) - drop * 0.62) * low)
        art.line(ball + 0.5, drop * 0.4, 1.2, 0.8)
        gloss = np.hypot((art.x - cx) / 5.5, (art.y - cy + 3.7) / 3.2) - 1
        top = np.clip(1 - (art.y - cy + 7) / 6.7, 0, 1)
        art.paint(gloss * 3.2, rgb("#ffffff"), top * 0.92)
    return art


def gingerbread(scale, active):
    """A cookie with a wave of icing, candy between, and a peppermint at each corner"""
    art = Art(scale, 232, 232, (56, 56, 56, 56))
    wave = art.noise(81, 7) * 0.5
    far = art.box(1.5, 1.5, art.w - 1.5, art.h - 1.5, 15) + wave
    dough = rgb("#b87030" if active else "#a88058")
    crumbs = art.noise(82, 1.3) * 0.35 + art.noise(83, 0.5) * 0.15
    baked = np.clip(1 + far / 7, 0, 1) * -0.38
    art.paint(far, shade(dough, art.light(art.dome(far, 6) + crumbs * 0.4, 0.5) * 0.5 + baked + art.noise(84, 8) * 0.03))

    # Icing that goes up and down, 20 pixels for each time
    def squiggle(by):
        x, y = np.abs(art.x - art.w / 2), np.abs(art.y - art.h / 2)
        out = []
        for p, q, half, slot in ((art.x, art.y, art.h / 2, art.w), (art.y, art.x, art.w / 2, art.h)):
            d = half - np.abs(q - half)
            s = by + 3.2 * np.cos((p - 56) * 2 * np.pi / 20)
            inside = np.maximum(23 - p, p - (slot - 23))
            out.append(np.maximum(np.abs(d - s) * 0.8, inside) - 1.9)
        return np.minimum(*out)

    icing = squiggle(10)
    art.paint(icing - 0.6, rgb("#3c1804"), 0.6, 2)
    art.paint(icing, shade(rgb("#fffaf0"), np.minimum(art.light(art.dome(icing, 1.9), 0.9) * 0.5, 0)))
    colors = ["#e0243c", "#2fa84a", "#f4b81c"]
    for p, q, half, slot, lying in ((art.x, art.y, art.h / 2, art.w, True), (art.y, art.x, art.w / 2, art.h, False)):
        for side in (0, 1):
            for i in range(9):
                at, place = 36 + i * 20, 5.2
                x, y = (at, place) if lying else (place, at)
                if side:
                    x, y = (x, art.h - y) if lying else (art.w - x, y)
                drop = art.dot(x, y, 2.3)
                color = rgb(colors[i % 3])
                art.paint(drop - 0.3, rgb("#3c1804"), 0.5, 1.2)
                art.paint(drop, shade(color, art.light(art.dome(drop, 2.3), 0.8) * 0.7))
    for x, y, a, b in corners(art):
        cx, cy, r = x + 10.5 * a, y + 10.5 * b, 8.5
        candy = art.dot(cx, cy, r)
        art.paint(art.dot(cx + 1, cy + 1.6, r + 0.6), rgb("#2c1004"), 0.65, 2.5)
        turn = np.arctan2(art.y - cy, art.x - cx) + np.hypot(art.x - cx, art.y - cy) * 0.11
        red = np.clip(np.sin(turn * 6) * 5 + 0.5, 0, 1)[..., None]
        color = rgb("#fffaf4") * (1 - red) + rgb("#d8203a") * red
        art.paint(candy, shade(color, art.light(art.dome(candy, 5), 0.6) * 0.5))
        art.paint(art.dot(cx - 2.8, cy - 3.4, 1.7), rgb("#ffffff"), 0.75, 1.6)
    return art


def cupertino_pocket(scale, active):
    """The front of a phone: black glass in a ring of polished steel"""
    art = Art(scale, 200, 200, (56, 56, 56, 56))
    far = art.box(0.5, 0.5, art.w - 0.5, art.h - 0.5, 23)
    near = np.clip(-far / 3.4, 0, 1)
    # Steel shows the sky above it, and the ground below.
    steel = 0.62 + 0.34 * np.cos(near * np.pi * 2.0) + 0.18 * (0.5 - art.y / art.h)
    art.paint(far, np.repeat(steel[..., None], 3, 2) * rgb("#eef2f8"))
    art.line(far, rgb("#3c4046"), 0.8)
    glass = art.box(4, 4, art.w - 4, art.h - 4, 19.5)
    art.paint(glass, rgb("#050608"))
    art.line(glass + 0.5, rgb("#5c6470"), 0.8, 0.7)
    return art


def pixels(rows, colors, scale):
    """A picture of large pixels. Each is 2 pixels wide."""
    size = 2 * scale
    image = Image.new("RGBA", (len(rows[0]), len(rows)))
    image.putdata([colors[c] for row in rows for c in row])
    return image.resize((image.width * size, image.height * size), Image.Resampling.NEAREST)


def solid(text):
    return (*(int(text[i : i + 2], 16) for i in (1, 3, 5)), 255)


def pocket_quest(scale, active):
    """Two lines, and a knob at each corner"""
    colors = {" ": (0, 0, 0, 0), "k": solid("#14282c"), "d": solid("#3c6c68" if active else "#98b888"),
              "l": solid("#98b888" if active else "#c0d4a8"), "w": solid("#dcecc0")}
    shape = [" kkkk ", "kwwdkk", "kwlddk", "kdlddk", "kkddkk", " kkkk "]
    size = 40

    def at(x, y):
        u, v = min(x, size - 1 - x), min(y, size - 1 - y)
        if u < 6 and v < 6:
            # The light on them is always at the top left.
            p = x if x < 6 else x - (size - 6)
            q = y if y < 6 else y - (size - 6)
            return shape[q][p]
        return "kddkww"[min(u, v)] if min(u, v) < 6 else "w"
    return pixels(["".join(at(x, y) for x in range(size)) for y in range(size)], colors, scale)


def text_mode(scale, active):
    """Two lines as in the text mode of a PC, in cells of 8 by 16. The title bar goes on with those at the top."""
    w, h = 48, 64
    image = Image.new("RGBA", (w, h), solid("#0000aa"))
    white = solid("#ffffff" if active else "#aaaaaa")
    lines = ((2, 9), (5, 12)) if active else ((3, 10),)
    for x, y in lines:
        bottom = h - 16 + (19 - y) - 1 if active else h - 8
        image.paste(white, (x, y, w - x, y + 1))
        image.paste(white, (x, bottom, w - x, bottom + 1))
        image.paste(white, (x, y, x + 2, bottom + 1))
        image.paste(white, (w - x - 2, y, w - x, bottom + 1))
    return image.resize((w * scale, h * scale), Image.Resampling.NEAREST)


ALL = {
    "illuminated": illuminated, "captains-desk": captains_desk, "rack-unit": rack_unit, "phosphor": phosphor,
    "hologram": hologram, "light-grid": light_grid, "blueprint": blueprint, "sketchbook": sketchbook,
    "candy-shell": candy_shell, "gingerbread": gingerbread, "cupertino-pocket": cupertino_pocket,
    "pocket-quest": pocket_quest, "text-mode": text_mode,
}

if __name__ == "__main__":
    for name in sys.argv[1:] or ALL:
        (here / name).mkdir(exist_ok=True)
        for scale in (1, 2):
            for active in (False, True):
                art = ALL[name](scale, active)
                image = art.image() if isinstance(art, Art) else art
                end = "@2x" if scale == 2 else ""
                image.save(here / name / f"window-frame{'-active' * active}{end}.png", optimize=True)
