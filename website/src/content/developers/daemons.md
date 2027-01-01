---
title: Your Own Controls
description: Claim a type, and draw it for every app.
---
A daemon is an ordinary program that owns a type. This one owns `org.example.badge`. Types with a dot are for everyone, and those without are reserved for BYO/OS.

```python
import re
import sys


def send(commands):
    sys.stdout.write("\x1b_B" + commands + "\x1b\\")
    sys.stdout.flush()


send("#claim org.example.badge")

data = ""
while chunk := sys.stdin.buffer.raw.read(65536):
    data += chunk.decode()
    while "\x1b\\" in data:
        message, data = data.split("\x1b\\", 1)
        for number, props in re.findall(r"\?expand (\d+) \S+(.*)", message):
            count = re.search(r'\bcount="?(\d+)', props)
            send(f"""
              .expand {number} {{
                +view root class="px-2 rounded-full bg-danger" {{
                  +text label content="{count[1] if count else 0}" class="text-xs text-on-danger"
                }}
              }}
            """)
        for kind, number in re.findall(r"^\s*!(?!ack\b)([\w-]+) (\d+)", message, re.M):
            send(f"!ack {kind} {number} handled=false")
```

Now any app can write `+org.example.badge unread count=3`.

## What happens

1. An app makes or changes an object of the type.
2. The orchestrator sends `?expand` with its name and all of its props.
3. The daemon answers with what it consists of. Names in there are its own, and begin anew for each object.
4. The compositor gets the difference to what was there.

If a prop changes, the daemon is asked again, and answers with all of it. It doesn’t have to remember anything or work out a difference.

## Content from the app

With slots, an app can put something into a control. The daemon says where:

```byo
.expand 3 {
  +view root class="flex-col gap-2" {
    ::header { +text title content="Untitled" }
    ::_ {}
  }
}
```

`::header` is filled by what the app has in `::header { … }`, or else has “Untitled”. `::_` is for everything else.

## Events

Input in what the daemon has drawn goes to the daemon. It decides what it means, and tells the app with an event for the object that the app knows: `!press 0 notes:save`.

## Allow it

A daemon needs a [rule](/developers/reference/firewall/) for types without a dot, and for what it observes. Types with a dot can be claimed by any app.

## Watch instead of own

`#observe type` gets every object of a type in its final form, without owning it. That is how the compositor works, and how a panel finds `notification` objects. `#tap` gets copies of events.
