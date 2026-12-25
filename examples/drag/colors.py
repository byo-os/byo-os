#!/usr/bin/env python3
"""Drag colors and text to other apps, and drop anything here.

Needs the window daemon. Whoever lets someone drag something makes a `drag` object while the
button is down, with the same props as a `clipboard`. The object below the pointer is asked with
`dragover` whether it would take it. If it is released there, it gets a `drop`, asks for the data
with `?paste`, and says `.dropped` once it has everything.
"""

import base64
import os
import struct
import sys

sys.path.append(os.path.join(os.path.dirname(__file__), "../ime"))
from byo import ack, commands, quote, send  # noqa: E402

COLORS = {"red": "#ef4444", "amber": "#f59e0b", "teal": "#14b8a6", "indigo": "#6366f1"}
KINDS = "text/uri-list,image/*,text/plain,*/*"

send(
    "+app-window win title=Colors width=420 height=220 {",
    '+view body class="w-full h-full flex-col gap-4 p-4 bg-zinc-900 rounded-b-xl" {',
    '+view colors class="flex gap-3" {',
    *(
        f'+view {name} class="w-16 h-16 rounded-xl bg-[{color}]" '
        'cursor=grab events="pointerdown,pointermove"'
        for name, color in COLORS.items()
    ),
    "}",
    '+view place class="flex-1 rounded-xl bg-zinc-800 p-4" events=dragover {',
    '+text got class="text-sm text-zinc-300" content="Drop something here"',
    "} } }",
)

pressed = None  # Which color, and where
dragged = {}  # The color of each `drag`
count = 0


def highlight(is_over):
    color = "bg-zinc-700" if is_over else "bg-zinc-800"
    send(f'@view place class="flex-1 rounded-xl {color} p-4"')


def show(props):
    if "text" in props:
        text = props["text"]
    elif "data" in props:
        text = f"{props['type']}: {len(base64.b64decode(props['data']))} bytes"
    elif "path" in props:
        with open(props["path"], "rb") as file:
            text = f"{props['type']}: {len(file.read())} bytes"
    else:
        text = f"That didn't work: {props.get('error')}"
    print(f"got {props}", file=sys.stderr, flush=True)
    send(f"@text got content={quote(text.strip()[:200])}")


for event in commands():
    props = event.props
    if event.op == "?" and event.kind == "paste":
        color = COLORS.get(dragged.get(event.target), "")
        kinds = props.get("type", "").split(",")
        if color and "application/x-color" in kinds:
            # Red, green, blue and opacity, with 16 bits each
            values = [int(color[i : i + 2], 16) * 257 for i in (1, 3, 5)]
            data = base64.b64encode(struct.pack("=4H", *values, 65535)).decode()
            send(f'.paste {event.seq} type=application/x-color data="{data}"')
        elif color and "text/plain" in kinds:
            send(f'.paste {event.seq} type=text/plain text="{color}"')
        else:
            send(f".paste {event.seq} error=no-such-type")
    elif event.op == ".":
        if event.kind == "paste" and event.seq is not None:
            show(props)
            send(f".dropped {waiting} action={action}")
        elif event.kind == "dropped":
            print(f"{event.target} was taken: {props}", file=sys.stderr, flush=True)
            dragged.pop(event.target, None)
            send(f"-drag {event.target}")
    elif event.op != "!" or event.kind == "ack":
        continue
    elif event.kind == "pointerdown":
        pressed = (event.target, float(props["client-x"]), float(props["client-y"]))
        # Otherwise there are no movements outside of it.
        send(f"!ack pointerdown {event.seq} handled=true capture=true")
    elif event.kind == "pointermove":
        ack(event)
        x, y = float(props["client-x"]), float(props["client-y"])
        if "buttons" not in props or not pressed or abs(x - pressed[1]) + abs(y - pressed[2]) < 6:
            continue
        count += 1
        name, pressed = pressed[0], None
        dragged[f"drag{count}"] = name
        send(
            f"+drag drag{count} seat={props['seat']} x=-20 y=-20 "
            'types="application/x-color,text/plain" actions="copy,move" {',
            f"+view drag{count}-picture "
            f'class="w-10 h-10 rounded-lg shadow-lg opacity-80 bg-[{COLORS[name]}]"',
            "}",
        )
    elif event.kind == "dragover":
        # Any of them will do, and there are always some.
        send(f"!ack dragover {event.seq} handled=true action={props['action']}")
        highlight(True)
    elif event.kind == "dragleave":
        ack(event)
        highlight(False)
    elif event.kind == "drop":
        ack(event)
        highlight(False)
        waiting, action = props["drag"], props["action"]
        send(f'?paste 0 {waiting} type="{KINDS}"')
    elif event.kind == "dragend":
        ack(event)
        if "action" not in props:
            print(f"{event.target} wasn't taken", file=sys.stderr, flush=True)
            dragged.pop(event.target, None)
            send(f"-drag {event.target}")
    elif event.kind == "configure" and "width" in props:
        ack(event)
        send(f"@app-window win width={props['width']} height={props['height']}")
    elif event.kind == "close":
        break
    else:
        ack(event, False)
