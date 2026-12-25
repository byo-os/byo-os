#!/usr/bin/env python3
"""A hundred thousand items in a list, and in a grid. Only those near what can be seen exist.
See services/controls/LISTS.md."""

import os
import re
import sys

COUNT = 100_000
made = {"list": set(), "grid": set()}


def send(payload):
    sys.stdout.buffer.write(b"\x1b_B" + payload.encode() + b"\x1b\\")
    sys.stdout.buffer.flush()


def item(view, i):
    name = f"{view}-{i}"
    if view == "list":
        return f"""+list-item {name} index={i} class="flex-row items-center px-3" {{
            +text {name}-t content="Item number {i}" class="text-sm text-zinc-200" }}"""
    color = ["bg-red-500", "bg-amber-500", "bg-emerald-500", "bg-sky-500"][i % 4]
    return f"""+list-item {name} index={i} class="flex-col items-center justify-center gap-2" {{
        +view {name}-v class="w-10 h-10 rounded-lg {color}"
        +text {name}-t content="{i}" class="text-xs text-zinc-300" }}"""


def fill(view, first, last):
    wanted = set(range(first, last + 1))
    gone = "".join(f"-list-item {view}-{i} " for i in made[view] - wanted)
    new = "\n".join(item(view, i) for i in sorted(wanted - made[view]))
    send(f"{gone} @{view}-view {view} {{ {new} }}")
    made[view] = wanted


send(f"""
+view root class="w-full h-full flex-col gap-2 p-4 bg-zinc-950" {{
  +view both class="flex-1 min-h-0 flex-row gap-4" {{
    +list-view list count={COUNT} selection=multiple autofocus
      class="w-72 h-full p-1 rounded-xl bg-zinc-900"
    +grid-view grid count={COUNT} selection=multiple item-width=96 item-height=88
      class="flex-1 h-full p-1 rounded-xl bg-zinc-900"
  }}
  +text status content="Nothing is selected" class="text-sm text-zinc-400"
}}""")

data = b""
while chunk := os.read(0, 65536):
    data += chunk
    while (end := data.find(b"\x1b\\")) >= 0:
        message, data = data[:end].decode(), data[end + 2 :]
        for kind, seq, target, rest in re.findall(r"!([\w-]+) (\d+) (\S+) ?(.*)", message):
            if kind == "ack":
                continue
            send(f"!ack {kind} {seq} handled=true")
            if kind == "range":
                fill(target, *map(int, re.findall(r"=(\d+)", rest)[:2]))
            elif kind in ("select", "open"):
                text = rest.replace('"', "").split(" seat=")[0]
                send(f'@text status content="{target}: {kind} {text}, {len(made[target])} items exist"')
