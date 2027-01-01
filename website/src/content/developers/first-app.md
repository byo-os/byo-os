---
title: Your First App
description: A window with a button that counts, in 40 lines of Python.
---
You need a [BYO/OS that runs](/developers/building/), and Python 3. Nothing has to be installed.

## Say what is on the screen

Save this as `counter.py`:

```python
import re
import sys


def send(commands):
    sys.stdout.write("\x1b_B" + commands + "\x1b\\")
    sys.stdout.flush()


send("""
  +app-window main title="Counter" width=280 height=160 {
    +view page class="w-full h-full flex-col items-center justify-center gap-4 bg-surface rounded-b-concentric" {
      +text count content="0" class="text-4xl font-bold text-fg"
      +button add label="Add One" variant=primary
    }
  }
""")
```

A command begins with what to do: `+` creates something. Then come its type, a name that you choose, and its props. What is in `{ }` is inside it.

The whole message is between `ESC _ B` and `ESC \`, which makes it an *APC escape sequence*. Terminals have skipped those for decades if they don’t know them, which is why this can share stdout with ordinary text.

## Hear what people do

Events arrive on stdin in the same form. Add this to the end:

```python
def messages():
    data = ""
    while chunk := sys.stdin.buffer.raw.read(65536):
        data += chunk.decode()
        while "\x1b\\" in data:
            message, data = data.split("\x1b\\", 1)
            yield message.partition("\x1b_B")[2]


count = 0
for message in messages():
    for kind, number, target in re.findall(r"^\s*!([\w-]+) (\d+) (\S+)", message, re.M):
        if kind == "ack":
            continue
        send(f"!ack {kind} {number} handled=true")
        if kind == "press" and target == "add":
            count += 1
            send(f'@text count content="{count}"')
        elif kind == "close":
            sys.exit()
```

- `!press 0 add` says that the button `add` was pressed. The number counts events of this kind.
- `!ack press 0 handled=true` is the answer. Every event gets one, so the desktop knows that the app is alive.
- `@text count content="1"` changes one prop of an object that is there. Nothing else is sent, and nothing else is drawn again.

## Run it

```sh
byo-attach python3 counter.py
```

`byo-attach` connects any program to the desktop that runs. In Terminal, this works as it is. To start a desktop with only this app and the usual services:

```sh
./run.sh python3 counter.py
```

## What you didn’t have to do

The button looks like all other buttons, in every theme, in the dark and on a phone. It can be pressed with the keyboard if someone has turned that on, and a screen reader knows what it is. You only said that there is a button. The [controls daemon](/developers/how-it-works/#daemons) did the rest.

Also try this: run it on another computer.

```sh
byo-attach ssh server python3 counter.py
```

The window is here, and the program is there. It didn’t have to be changed.

## Next

- [How it works](/developers/how-it-works/)
- [Layout and style](/developers/layout-and-style/)
- The [examples](https://github.com/byo-os/byo-os/tree/main/examples) in the repository, most of which are short shell scripts
