"""Just enough of the protocol for the examples in this directory."""

import os
import re
import sys

TOKEN = re.compile(r'"((?:[^"\\]|\\.)*)"|\'((?:[^\'\\]|\\.)*)\'|([^\s="\']+)|(=)', re.ASCII)


def quote(value):
    value = str(value).replace("\\", "\\\\").replace('"', '\\"')
    return f'"{value}"'


def send(*commands):
    """Send commands in an escape sequence of their own."""
    sys.stdout.write("\033_B" + "\n".join(commands) + "\033\\")
    sys.stdout.flush()


class Command:
    """`!click 0 save x=1` has the op `!`, kind `click`, seq 0 and target `save`."""

    def __init__(self, line):
        words = []
        for double, single, bare, equals in TOKEN.findall(line[1:]):
            text = double or single
            words.append(bare or equals or re.sub(r"\\(.)", r"\1", text))
        self.op, self.kind = line[0], words.pop(0)
        self.seq = int(words.pop(0)) if words and words[0].isdigit() else None
        has_target = words and words[1:2] != ["="]
        self.target = words.pop(0) if has_target else None
        self.props = {}
        while words:
            name = words.pop(0)
            self.props[name] = True
            if words[:1] == ["="]:
                self.props[name] = words[1] if len(words) > 1 else ""
                del words[:2]

    def __getitem__(self, name):
        return self.props.get(name)


def commands():
    """Everything that is sent to this process, one at a time."""
    data = b""
    while chunk := os.read(0, 65536):
        data += chunk
        while b"\033\\" in data:
            message, data = data.split(b"\033\\", 1)
            start = message.find(b"\033_B")
            if start < 0:
                continue
            for line in message[start + 3 :].decode().splitlines():
                if line.strip() and line.strip()[0] in "!?.":
                    yield Command(line.strip())


def ack(event, handled=True):
    handled = "true" if handled else "false"
    send(f"!ack {event.kind} {event.seq} handled={handled}")
