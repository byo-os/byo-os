# Colors, and what is brighter than white

Many displays can show more than sRGB has: colors such as the red of Display P3, and light that is several times as bright as the
white of a page (HDR). White stays as bright as it is, and there is headroom above that. A `buffer` says what its numbers stand
for, and the compositor converts it to what the screen can show.

## The setting

`hdr` in the domain `display` (High Dynamic Range in Settings > Display, which is only there if a display can do it), or in the entry of a
[screen](SCREENS.md#where-they-are) in `screens`:

| `hdr`  | |
|--------|---|
| `off`  | If it isn't set. Everything is drawn in sRGB, as if none of this existed, and all else is converted to that |
| `auto` | It is on while there is a `buffer` whose `color` isn't `srgb` |
| `on`   | Always, so also for colors in classes and for pictures |

It costs energy and memory: there is a picture of the screen with 8 bytes for each pixel, even with a single screen.

## What programs hear

A [`screen`](SCREENS.md), and `display` for the main one, say:

| Prop          | Meaning |
|---------------|---|
| `hdr-capable` | The display can show more than white |
| `hdr`         | It would, as the setting is `auto` or `on`. This is the one to look at before drawing something in HDR |
| `headroom`    | How bright something can be, where 1 is white. While HDR is on, it is what is possible right now: less if the display is at its brightest already |
| `gamut`       | `display-p3` or `bt2020`, if it has more colors than sRGB |

In Rust, `byo::screens::Screen` has them. A program that only has SDR needs nothing of this.

## Buffers

| `color` of a [`buffer`](BUFFERS.md) | |
|----------------|---|
| `srgb`         | If there is none, and what nobody knows |
| `display-p3`   | The curve of sRGB, with other primaries |
| `bt2020-pq`    | Most HDR videos (HDR10). Dolby Vision and what HDR10+ adds aren't known |
| `bt2020-hlg`   | HDR of TV stations and phones |
| `scrgb-linear` | Light in the primaries of sRGB, below 0 for other colors. Only makes sense with `abgr16161616f` |

| Prop              | Meaning, in cd/m² |
|-------------------|---|
| `white-luminance` | How bright the white of a page is in it: 203 if left out, and 80 for `scrgb-linear`. That becomes the white of everything else |
| `max-luminance`   | How bright the brightest thing in it is, such as `MaxCLL` or that of the display that it was made on. 1000 if left out. For `scrgb-linear`, nothing is made less bright then, but cut off at the headroom |

```
+buffer film path=/proc/123/fd/4 width=3840 height=2160 format=p010 color=bt2020-pq max-luminance=4000 frame=0
```

- Formats with 8 bits work, but have visible steps. Use `p010`, `xrgb2101010` or `xbgr16161616f`.
- `color-matrix` of YUV is `bt2020` for both of these if it is left out.
- Colors are multiplied by alpha as numbers, not as light, except in `scrgb-linear`.

If the brightest thing doesn't fit into the headroom, everything above half of that comes closer to each other, so highlights keep some detail.
What is darker stays as it is. The same is done for sRGB with a headroom of 1, so an HDR video looks a bit darker there, but not washed out.

When the setting, the screen or its headroom changes, buffers in shared memory are converted again by themselves. Memory of the GPU
belongs to the program again by then, so these follow with their next frame.

Wayland apps say the same with `color-management` (see [`WAYLAND.md`](../../services/wayland/WAYLAND.md)), and `byo-media` does it for videos
(see [`MEDIA.md`](../../services/media/MEDIA.md)). X11 has nothing for that.

## Colors and pictures

Wherever classes and props take a color, there is `color()` of CSS with `srgb`, `srgb-linear` or `display-p3`. Numbers may be
above 1. In classes, `_` is a space, and the opacity comes after the brackets:

```
+view a background-color="color(display-p3 1 0 0)"
+view b class="bg-[color(display-p3_1_0_0)]/50"
+view c background-color="color(srgb-linear 3 3 3)"
```

PNGs of the [Kitty graphics protocol](../../AGENTS.md) with an ICC profile of other colors are converted if a screen shows HDR when they are uploaded.
Otherwise, their numbers are taken for sRGB, as always. PNGs in PQ (`cICP`) aren't known.

## How it is drawn

Everything is light in the primaries of sRGB, where 1 is white. Without HDR, that is in textures with 8 bits (`Rgba8UnormSrgb`), which the GPU
encodes. With it, the main camera draws into the picture of all screens (see [`SCREENS.md`](SCREENS.md#one-plane)) in `Rgba16Float`, as do
[groups](LAYERS.md) in it. Blending is that of light in both. So all that isn't brighter than white has the same colors, but isn't rounded to 256 steps after each
of them.

The window gets its part of that with the last pass (`render/reduce.wgsl`, or `turn.wgsl`). If the plane has HDR, but the screen has less headroom
than another one or none, what is brighter gets as bright as it can there, and a bit whiter.

- Pictures of others stay in SDR: screenshots, `screen-copy`, `virtual-screen` and `$view(id)`. What is brighter than white is treated the same way.
- A `layer` at the top level or in a `window` is a picture with 8 bits, unless it has the class `format-rgba16float`. Those inside views follow the screen.
- Glass blurs light above white, too, so it glows a bit through it.

### The window

Bevy only makes surfaces in sRGB. While a window shows HDR, `hdr/surface.rs` takes its handle away from Bevy, and makes a surface with `Rgba16Float` in
extended linear sRGB instead. That needs no other version of Bevy. As long as no screen shows HDR, Bevy does all of it.

| | |
|---|---|
| macOS | All displays where `NSScreen` has headroom. It says how much, all the time |
| Linux | If the Vulkan driver has `VK_COLOR_SPACE_EXTENDED_SRGB_LINEAR_EXT` for the window, so with a compositor that manages colors. Nobody says how much headroom there is, so it is taken for 4. Not every compositor agrees that 1 is the white of everything else |
| Alone on a screen (`cage`) | No, as the compositor around it has no HDR |

## Trying it

`examples/buffer/hdr.py` shows a test picture. Each row should look like this:

| Row | With HDR | Without |
|---|---|---|
| White, 203 to 4000 cd/m² | Each patch is brighter than the one before, up to the headroom. The first one is exactly as bright as the bar above it, which is `bg-white` (with a headroom of 2 or more) | They get brighter up to white, in smaller steps. The first one is a bit darker than the bar |
| Ramp from black to 1000 cd/m² | No visible steps, and no edge where white is | The same, but the bright part is closer to white |
| Red, green, blue | The upper half (P3) has stronger colors than the lower one (sRGB) | Both halves look the same |

`./run.sh`, then Settings > Display > High Dynamic Range > On, and then `examples/buffer/hdr.py` with `byo-attach` or as a process in
`system.toml`. On a MacBook, turn the brightness down to about half first, as there is more headroom then. The picture in a screenshot of ours is always
the one without HDR.
