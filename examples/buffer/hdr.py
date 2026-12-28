#!/usr/bin/env python3
"""A test picture for HDR and wide gamut. See system/compositor/COLOR.md for what one should see.

Its numbers are those of PQ, which say how bright something is in cd/m². 203 is the white of everything else.
"""

import os
import re
import struct
import sys
import tempfile

W, H = 960, 420
WHITES = [203, 300, 400, 600, 1000, 1600, 2500, 4000]


def pq(light):
    part = (max(light, 0) / 10000) ** 0.1593017578125
    return ((0.8359375 + 18.8515625 * part) / (1 + 18.6875 * part)) ** 78.84375


# From light in these primaries to that in BT.2020
SRGB = [(0.6274, 0.3293, 0.0433), (0.0691, 0.9195, 0.0114), (0.0164, 0.0880, 0.8956)]
P3 = [(0.7538, 0.1986, 0.0476), (0.0457, 0.9418, 0.0125), (-0.0012, 0.0176, 0.9836)]


def pixel(color, primaries=SRGB):
    """A color in cd/m² as `xrgb2101010`"""
    light = [sum(a * b for a, b in zip(row, color)) for row in primaries]
    r, g, b = (round(pq(v) * 1023) for v in light)
    return struct.pack("<I", 3 << 30 | r << 20 | g << 10 | b)


def picture():
    white = b"".join(pixel([WHITES[x * len(WHITES) // W]] * 3) for x in range(W))
    ramp = b"".join(pixel([1000 * (x / (W - 1)) ** 2.4] * 3) for x in range(W))
    colors = [
        b"".join(pixel([203 * (x * 3 // W == i) for i in range(3)], of) for x in range(W))
        for of in (P3, SRGB)
    ]
    rows = [white] * 140 + [ramp] * 140
    return b"".join(rows + [colors[0]] * 70 + [colors[1]] * 70)


def send(payload):
    sys.stdout.buffer.write(b"\x1b_B" + payload.encode() + b"\x1b\\")
    sys.stdout.buffer.flush()


def messages():
    data = b""
    while chunk := os.read(0, 65536):
        data += chunk
        while (end := data.find(b"\x1b\\")) >= 0:
            start = data.find(b"\x1b_B")
            message, data = data[start + 3 : end], data[end + 2 :]
            if start >= 0:
                yield message.decode()


with tempfile.NamedTemporaryFile(prefix="byo-hdr-") as file:
    file.write(picture())
    file.flush()
    send(
        f"""+buffer pixels path="{file.name}" width={W} height={H} format=xrgb2101010
          color=bt2020-pq max-luminance=4000 frame=0
        +app-window window title="HDR Test" width={W + 48} height={H + 120} {{
          +view root class="w-full h-full flex flex-col items-center justify-center gap-0 bg-zinc-800" {{
            +view white class="bg-white" width={W} height=24
            +view picture width={W} height={H} background-image="$buf(pixels)"
          }}
        }}"""
    )
    for message in messages():
        for kind, seq in re.findall(r"!(\w+) (\d+)", message):
            send(f"!ack {kind} {seq}")
        for size in re.findall(r"!configure .*?(width=\S+ height=\S+)", message):
            send(f"@app-window window {size}")
        if error := re.search(r"\.release pixels.*error=(\S+.*)", message):
            sys.exit(f"the compositor can't show it: {error[1]}")
        if "!close " in message:
            break
