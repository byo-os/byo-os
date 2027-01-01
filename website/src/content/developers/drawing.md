---
title: Drawing Pixels Yourself
description: Images, shared memory and the GPU.
---
Choose by how often the picture changes:

| | Use |
|---|---|
| Hardly ever | an image with the [Kitty graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/) |
| Often, such as a game, a video or an editor for images | a `buffer` |

## Images

Send the image once, and show it wherever you want. This also works over a network.

```python
import base64, sys

data = base64.b64encode(open("cat.png", "rb").read()).decode()
pieces = [data[i : i + 4096] for i in range(0, len(data), 4096)]
for i, piece in enumerate(pieces):
    head = "a=t,f=100,i=1," if i == 0 else ""
    more = 1 if i < len(pieces) - 1 else 0
    sys.stdout.write(f"\x1b_G{head}m={more};{piece}\x1b\\")
sys.stdout.write('\x1b_B +view cat width=320 height=240 background-image="$img(1)" \x1b\\')
sys.stdout.flush()
```

## Buffers

A `buffer` is memory that the program and the compositor share. Only where it is goes over stdout:

```byo
+buffer pixels path=/proc/123/fd/4 width=640 height=480 format=xrgb8888 frame=0
+view picture width=640 height=480 background-image="$buf(pixels)"
```

Draw the next picture, and say what has changed:

```byo
@buffer pixels frame=1 damage="0 0 64 64"
```

`.release pixels frame=1` tells you when you may draw into the memory again. The same object takes memory of the GPU (`dmabuf`), video formats such as NV12, and HDR.

[`examples/buffer/plasma.py`](https://github.com/byo-os/byo-os/blob/main/examples/buffer/plasma.py) is a complete program. [Buffers](/developers/reference/buffers/) has all props.

## Sharp on every screen

`!resize` says how many pixels to draw for a logical one in `scale`. It is always a whole number, also if someone has chosen 150%.
