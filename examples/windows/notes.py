#!/usr/bin/env python3
"""Two windows, and a dialog. Needs the window daemon, and the text daemon for typing.

An `app-window` says what is in a window. The daemon makes the frame around it, and says
with `!configure` how large the content should be. The window only changes when this program
sets its size, so both always change together.
"""

import os
import re
import shlex
import sys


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


def window(name, title, color, width, height):
    send(
        f"""+app-window {name} title="{title}" width={width} height={height}
              min-width=240 min-height=120 {{
          +view {name}-body focusable events="focus"
            class="w-full h-full flex-col gap-3 p-4 {color} rounded-b-xl" {{
            +text {name}-label content="{width} x {height}" class="text-sm text-zinc-300"
            +text-field {name}-field placeholder="{title}"
            +view {name}-ask events="click" cursor=pointer
              class="px-3 py-2 rounded-lg bg-zinc-700 self-start" {{
              +text {name}-ask-label content="Ask me" class="text-sm text-white"
            }}
          }}
        }}"""
    )


window("notes", "Notes", "bg-zinc-900", 420, 260)
window("ideas", "Ideas", "bg-slate-900", 360, 220)
for message in messages():
    for line in message.splitlines():
        if not (event := re.match(r"!([\w-]+) (\d+) (\S+) ?(.*)", line)):
            continue
        kind, seq, target, rest = event.groups()
        if kind == "ack":
            continue
        props = dict(p.split("=", 1) for p in shlex.split(rest) if "=" in p)
        if kind == "configure" and "width" in props:
            width, height = props["width"], props["height"]
            corners = "rounded-b-xl" if props["radius"] != "0" else ""
            color = "bg-slate-900" if target == "ideas" else "bg-zinc-900"
            send(
                f"""@app-window {target} width={width} height={height}
                @view {target}-body class="w-full h-full flex-col gap-3 p-4 {color} {corners}"
                @text {target}-label content="{width} x {height}" """
            )
        elif kind == "activate" and target != "dialog":
            seat = f"seat={props['seat']}" if "seat" in props else ""
            send(f".focus {target}-field {seat}")
        elif kind == "click" and target.endswith("-ask"):
            parent = target.removesuffix("-ask")
            send(
                f"""+app-window dialog title="A question" parent={parent} fixed
                  width=260 height=90 {{
                  +view dialog-body class="w-full h-full p-4 bg-zinc-800 rounded-b-xl" {{
                    +text dialog-text content="What is it?" class="text-white"
                  }}
                }}"""
            )
        elif kind == "close":
            send(f"-app-window {target}")
        send(f"!ack {kind} {seq} handled=true")
