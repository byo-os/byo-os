#!/usr/bin/env python3
"""An animation that is drawn by this program, into memory that it shares.

`+buffer` says where the pixels are. Each `@buffer` with the next `frame` shows new ones.
`.release` says that the memory has been read, and `.frame` that it is time for more.

Try it with an orchestrator, or directly: byo-compositor needs its output.
"""

import math
import os
import re
import sys

W, H = 320, 200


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


# Memory without a name, which is gone when this process is.
memory = os.memfd_create("plasma")
os.ftruncate(memory, W * H * 4)
path = f"/proc/{os.getpid()}/fd/{memory}"

palette = [
    bytes(
        int(127 + 127 * math.sin(math.tau * (i / 256 + shift)))
        for shift in (0.6, 0.35, 0.0)
    )
    + b"\xff"
    for i in range(256)
]
wave = [int(64 + 63 * math.sin(math.tau * i / 256)) for i in range(256)]


def draw(t):
    rows = []
    columns = [wave[(x + t * 2) & 255] + wave[(x * 2 - t) & 255] for x in range(W)]
    for y in range(H):
        row = wave[(y * 2 + t * 3) & 255]
        rows.append(b"".join(palette[(c + row + t) & 255] for c in columns))
    os.pwrite(memory, b"".join(rows), 0)


draw(0)
send(
    f"""+buffer pixels path={path} width={W} height={H} format=xrgb8888 frame=0
    +view root class="w-full h-full items-center justify-center bg-zinc-950" {{
      +view picture class="rounded-2xl shadow-2xl" width={W * 2} height={H * 2}
        background-image="$buf(pixels)"
    }}
    ?frame 0 picture"""
)
frame = 0
for message in messages():
    for kind, seq in re.findall(r"!(\w+) (\d+)", message):
        send(f"!ack {kind} {seq}")
    if error := re.search(r"\.release pixels.*error=(\S+.*)", message):
        sys.exit(f"the compositor can't show it: {error[1]}")
    if ".frame " in message:
        frame += 1
        draw(frame)
        send(f"@buffer pixels frame={frame} ?frame {frame} picture")
