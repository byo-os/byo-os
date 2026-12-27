#!/usr/bin/env python3
"""A window that shows files, and dialogs for them. Needs the window, files, controls and text
daemons, and the preview daemon for pictures of what is in files. See services/files/FILES.md."""

import os
import re
import shlex
import sys


def send(payload):
    sys.stdout.buffer.write(b"\x1b_B" + payload.encode() + b"\x1b\\")
    sys.stdout.buffer.flush()


def browser(props=""):
    start = sys.argv[1] if len(sys.argv) > 1 else "~"
    view = sys.argv[2] if len(sys.argv) > 2 else "grid"
    return f"""+file-browser files path="{start}" view={view} multiple autofocus
        class="flex-1 min-h-0 w-full" {props}"""


def button(name, label):
    return f'+button {name} label="{label}" size=sm variant=ghost'


send(f"""
+app-window main title="Files" width=900 height=560 min-width=560 min-height=300 {{
  +view body class="w-full h-full flex-col bg-surface rounded-b-xl overflow-clip" {{
    {browser()}
    +view foot class="flex-row items-center gap-1 px-3 py-1 shrink-0 border-t border-line-faint" {{
      +view status-box class="flex-1 min-w-0 overflow-clip" {{ +text status content="" class="text-xs text-fg-muted whitespace-nowrap" }}
      {button("open", "Open…")} {button("save", "Save…")} {button("folder", "Folder…")}
    }}
  }}
}}""")

DIALOGS = {
    "open": 'mode=open multiple filters="Images:*.png *.jpg *.svg;All files:*"',
    "save": 'mode=save name="Notes.txt"',
    "folder": "mode=folder",
}

data = b""
while chunk := os.read(0, 65536):
    data += chunk
    while (end := data.find(b"\x1b\\")) >= 0:
        message, data = data[:end].decode(), data[end + 2 :]
        for kind, seq, target, rest in re.findall(r"!([\w-]+) (\d+) (\S+) ?(.*)", message):
            if kind == "ack":
                continue
            send(f"!ack {kind} {seq} handled=true")
            props = dict(p.split("=", 1) for p in shlex.split(rest) if "=" in p)
            if kind == "configure" and target == "main" and "width" in props:
                send(f"@app-window main width={props['width']} height={props['height']}")
            elif kind == "activate" and target == "main":
                send(".focus files" + (f" seat={props['seat']}" if "seat" in props else ""))
            elif kind == "close" and target == "main":
                sys.exit()
            elif kind == "press" and target in DIALOGS:
                send(f"+file-dialog dialog parent=main {DIALOGS[target]}")
            elif kind in ("select", "open", "navigate", "close"):
                if target == "dialog":
                    send("-file-dialog dialog")
                what = props.get("paths", props.get("path", "")).replace("\\n", ", ")
                what = what.replace("\\", "").replace('"', "")
                send(f'@text status content="{kind} {what}"')
