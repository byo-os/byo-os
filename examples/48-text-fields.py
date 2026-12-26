#!/usr/bin/env python3
"""Text fields with one line and with several. What they know is in the status line.
See system/compositor/INPUT.md."""

import os
import re
import sys

TEXT = """Anyone can write a program for this desktop, in any language that can print text.\\n\\n\
A field like this one wraps its lines, and goes up and down in them as one sees them, not as they are in the text. \
A double click selects a word, and another one all up to the line breaks.\\n\\n\
    Lines can be indented.\\n\
Try `byo-settings write keys text-editing vim`, or emacs."""


def send(payload):
    sys.stdout.buffer.write(b"\x1b_B" + payload.encode() + b"\x1b\\")
    sys.stdout.buffer.flush()


send(f"""
+app-window window title="Text fields" width=720 height=520 {{
  +view root class="w-full h-full flex-col gap-3 p-4 bg-surface rounded-b-xl" {{
    +text-field name placeholder="One line"
    +text-field password placeholder="Password" purpose=password
    +text-field note multiline submit grow rows=1 placeholder="Enter sends it, Shift and Enter breaks the line"
    +view paper class="flex-1 min-h-0 rounded-control overflow-clip border border-line bg-field" {{
      +text-field essay multiline variant=plain autofocus default-value="{TEXT}"
    }}
    +text status content=" " class="text-sm text-fg-muted"
  }}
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
            if kind == "configure":
                size = dict(re.findall(r"(?:^| )(width|height)=(\d+)", rest))
                if len(size) == 2:
                    send(f"@app-window window width={size['width']} height={size['height']}")
            elif kind == "change" and target != "password":
                text = rest.replace("\\", "\\\\").replace("'", "\\'")[:80]
                send(f"@text status content='{target}: {text}'")
            elif kind in ("close", "quit"):
                sys.exit()
