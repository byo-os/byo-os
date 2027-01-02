# Buffers

A `buffer` is a picture in memory that a program shares with the compositor. It is for
programs that draw by themselves and often: videos, games, terminals, and windows of other
systems. For pictures that rarely change, the Kitty graphics protocol is simpler, and it also
works over a network.

```
+buffer pixels path=/proc/123/fd/4 width=640 height=480 stride=2560 format=xrgb8888 frame=0
+view picture width=640 height=480 background-image="$buf(pixels)"
```

Everything still goes over stdin and stdout. They only say where the memory is, so the
compositor has to run on the same machine, as a user that may open it.
[`examples/buffer/plasma.py`](../../examples/buffer/plasma.py) is a complete program.

## Props

| Prop           | Meaning                                                                    |
|----------------|----------------------------------------------------------------------------|
| `shm`          | The name of a POSIX shared memory object, such as `/pixels`                |
| `path`         | Or a file. `/proc/<pid>/fd/<n>` is one without a name, e.g. from `memfd_create` |
| `modifier`     | The memory belongs to the GPU, see below                                   |
| `width`, `height` | In pixels                                                               |
| `format`       | See below. `argb8888` if there is none                                     |
| `stride`       | Bytes from one row to the next, for each plane. Without gaps if left out   |
| `offset`       | Where each plane begins. They follow each other if left out                |
| `frame`        | A number that is one more for each new picture                             |
| `damage`       | What is new in this frame: `x y width height` in pixels, for each part. Everything if left out |
| `color-matrix` | For YUV: `bt601`, `bt709` or `bt2020`                                      |
| `color-range`  | For YUV: `limited` (if left out) or `full`                                 |
| `color`        | What the numbers stand for: `srgb`, `display-p3`, `bt2020-pq`, `bt2020-hlg` or `scrgb-linear`, with `white-luminance` and `max-luminance`. For HDR and other colors, see [`COLOR.md`](COLOR.md#buffers) |

Formats have the names that they have in Wayland and `drm_fourcc.h`. In memory, `argb8888`
is blue, green, red, alpha.

- `argb8888`, `abgr8888`, `argb2101010`, `abgr2101010`, `abgr16161616f`. Colors are
  multiplied by alpha, as is usual for these.
- The same with `x` instead of `a`, which are opaque.
- `nv12` and `yuv420`, for video, and `p010` with ten bits, if the GPU has that.

`$view(id)` shows what another view looks like, see [`LAYERS.md`](LAYERS.md#pictures-of-views).

A view can show a part of a buffer: `background-image-source="x y width height"`.

How many pixels to draw for a logical one is the `scale` in `!resize`. It is always a whole number. If the display has
another scale, the compositor makes the picture smaller, see [`SCALE.md`](SCALE.md).

Small buffers in shared memory, up to 256 pixels wide and high, can also be mouse cursors:
`cursor="$buf(id) 4 5"`, where the numbers are the pixel that points. Otherwise, `cursor` is
one of the names that CSS has, or `none`.

## New pictures

```
@buffer pixels frame=1 damage="0 0 64 64 100 0 20 20"
@buffer pixels frame=2 ~damage path=/proc/123/fd/5
```

These are ordinary props. So a new picture appears together with everything else that is in
the same batch, such as a new size of the view. And a compositor that starts later, or again
after a crash, gets the current one. The whole buffer has to be right, not only what is in
`damage`, as the compositor may have missed a frame.

`.release pixels frame=1` tells the program that all up to that frame have been read, and that
it may draw into the memory again. If that didn't work, there is an `error`. Those who don't
want to wait use more than one piece of memory. Keep memory that isn't released yet, also after a new size, and
for a moment after the `buffer` is gone: without its owner, the compositor can't open it any more.

## Memory of the GPU

What OpenGL, Vulkan or a video decoder have drawn can stay where it is. On Linux, such memory
is a file descriptor, too: a `dmabuf`. Its `modifier` is a number that says how the driver has
arranged the pixels. It decides whether `path`, `offset` and `stride` are read that way.

```
+buffer game path=/proc/123/fd/9 modifier=0x100000000000002 width=1920 height=1080
  stride=7680 offset=0 format=xrgb8888 frame=0
```

- `stride` and `offset` have one number for each piece that the driver has given out, which can
  be more than there are planes. `path` has one for each, or one for all.
- The picture has to be finished when the command is sent: wait for its fence first. Likewise,
  `.release` is only sent when the GPU has read it.
- `path` has to be `/proc/<pid>/fd/<n>`. The compositor takes the descriptor from the process,
  as these can't be opened. Where only parents may do that (`kernel.yama.ptrace_scope=1`, as on
  Ubuntu), the program has to allow it first, with `prctl(PR_SET_PTRACER, pid)`.

What the GPU can use is the answer to a request, about any view:

```
?buffer-formats 0 picture
.buffer-formats 0 pid=88 device=226:128 formats="argb8888:0x0,0x100000000000002 nv12:0x0"
```

`pid` is the one that takes the descriptors, and `device` the number of the device file that
the memory should come from. `formats` is empty if there are none, for example without a Vulkan
driver that has `VK_EXT_image_drm_format_modifier`.

## When to draw

```
?frame 0 picture                              program
.frame 0 time=81234567 refresh=16666          compositor
```

The answer comes when a frame with what was sent before is on its way to the screen. It
doesn't come while the object can't be seen. `time` is that of the system's monotonic clock,
in microseconds, and `refresh` is the time between two frames of the screen.

A program that sends its new picture together with the next `?frame` is as fast as the screen.

## Screenshots

The other way around, the compositor shares what is on the screen where a view is:

```
?screenshot 0 picture                         program
.screenshot 0 path=/proc/88/fd/31 width=1920 height=1080 stride=7680 format=xrgb8888 scale=1.5 time=81234567
```

It is that of the next frame, with everything that is in front of the view. For all of the screen, use a view that
fills it. The program should open the memory soon, as only the last few pictures are kept. `scale` is how many pixels
there are for a logical one. It can be something such as 1.5, as these are the pixels of the [display](SCALE.md).

| Prop | |
|---|---|
| `pointer` | With the mouse pointer |
| `area="x y width height"` | Only this part of the view, in logical pixels |
| `around="17 17"` | Only so many pixels around the pointer, in those of the screen, not logical ones. `x` and `y` in the answer are the one in the middle. At an edge, there are fewer of them. With `x` or `y`, it is there instead of where the pointer is |
| `last="x y"` | With `around` and `since`: also answer once the pointer isn't there any more |
| `alone` | Only the view and what is in it, with its shadow, and nothing around it. The `format` is `argb8888`, with colors multiplied by alpha |
| `bare` | With `alone`: without the shadow |
| `without` | IDs of objects, separated by spaces, that are blacked out wherever they can be seen, also with `alone` |
| `since` | See below |

What is typed into fields for passwords is black. While the screen is locked, the `error` is `locked`, and it is
`not-found` if the view can't be seen. Only programs with the profile `screen` may ask, see
[`FIREWALL.md`](../orchestrator/FIREWALL.md).

To record the screen, ask for the next picture with `since` and the `time` of the last one.
The answer comes once there is something new on the screen, or with `pointer`, once that has
moved.

As long as someone does that, or asks for one picture after the other, there is a `screen-recording` object, so that
everyone can see it. [`byo-capture`](../../services/capture/CAPTURE.md) has a sign for it in the menu bar.
