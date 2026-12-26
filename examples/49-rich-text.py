#!/usr/bin/env python3
"""A text field with styles, and a toolbar that shows and changes them.
See system/compositor/INPUT.md."""

import os
import re
import sys

TEXT = """Rich text\\nA field with `rich` has bold, italic, underlined, struck and code parts, and links.\\n\
Kinds of paragraphs\\nLists of things\\nthat go on with Enter\\nNumbers\\ncount by themselves\\n\
A quote stands out.\\nlet code = true;\\nType a dash or a # and a space at the start of a line."""
WORDS = {"bold": "bold", "italic": "italic", "underlined": "underline", "struck": "strike", "code": "code",
         "links": "link=https://github.com/byo-os/byo-os"}
PARAGRAPHS = "0 heading-1, 2 heading-2, 3-5 bullet, 5-7 number, 7 quote, 8 code"
GROUPS = {
    "styles": [("bold", "B"), ("italic", "I"), ("underline", "U"), ("strike", "S"), ("code", "<>")],
    "kinds": [("heading-1", "H1"), ("heading-2", "H2"), ("bullet", "•"), ("number", "1."), ("quote", "”")],
}

START = {word: TEXT.replace("\\n", "\n").index(word) for word in WORDS}
SPANS = ", ".join(f"{START[w]}-{START[w] + len(w)} {style}" for w, style in WORDS.items())


def send(payload):
    sys.stdout.buffer.write(b"\x1b_B" + payload.encode() + b"\x1b\\")
    sys.stdout.buffer.flush()


def toolbar(on):
    groups = ""
    for group, items in GROUPS.items():
        buttons = " ".join(
            f'+button {name} label="{label}" {"selected" if name in on else ""}' for name, label in items
        )
        groups += f"+button-group {group} size=sm {{ {buttons} }}\n"
    return groups


send(f"""
+app-window window title="Rich text" width=640 height=480 {{
  +view root class="w-full h-full flex-col bg-field rounded-b-xl" {{
    +view paper class="flex-1 min-h-0 w-full" {{
      +text-field text rich multiline variant=plain autofocus events="input, format"
        value="{TEXT}" spans="{SPANS}" paragraphs="{PARAGRAPHS}"
    }}
    +view bar class="w-full shrink-0 flex-row gap-2 p-2 border-t border-line" {{ {toolbar([])} }}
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
            elif kind == "format":
                send(f"@view bar {{ {toolbar(re.split('[ =]', rest))} }}")
            elif kind == "press":
                what = "style" if target in dict(GROUPS["styles"]) else "paragraph"
                send(f".format text {what}={target}")
            elif kind in ("close", "quit"):
                sys.exit()
