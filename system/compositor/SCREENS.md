# Several screens

The compositor has a `screen` object for each one, also if there is only one:

```
+screen dp-1 name="Display (DP-1)" x=0 y=0 width=1512 height=982 scale=2 pixel-ratio=2 pixels="3024 1964" main
+screen dp-2 name="Display (DP-2)" x=1512 y=0 width=1920 height=1080 scale=1 pixel-ratio=1 pixels="1920 1080"
```

| Prop                          | Meaning                                                                        |
|-------------------------------|--------------------------------------------------------------------------------|
| `name`                        | What people call it                                                            |
| `x`, `y`, `width`, `height`   | Which part of the plane it shows, in logical pixels                            |
| `scale`                       | How many of its pixels there are for a logical one                             |
| `pixel-ratio`                 | The same if everything had its normal size                                     |
| `pixels`                      | How many it really has                                                         |
| `main`                        | It is the main one. There is always exactly one                                |
| `window`                      | It is a window of another desktop, so people can add and remove it             |
| `of`                          | It is the one of this `virtual-screen`, so nobody at this computer sees it     |
| `device`                      | What it is used as, such as `phone`. There is nothing for a desktop, see [`DEVICES.md`](../../services/DEVICES.md) |
| `hdr-capable`, `hdr`, `headroom`, `gamut` | Whether it can show more than white, and does, see [`COLOR.md`](COLOR.md#what-programs-hear) |
| `inset-bottom`                | How much below `height` belongs to a keyboard that is always there, see [below](#a-part-that-is-taken-away) |
| `cutout`                      | Where a camera is: `x y width height`, in logical pixels on this screen        |
| `mode`, `modes`, `depth`, `depths` | How many pixels and colors it shows, and could show. Only if that can be changed, see [`KMS.md`](KMS.md#screens) |
| `pixel-size`                  | How many pixels of the display are one of `pixels`, in each direction, if that is [more than one](SCALE.md#larger-pixels) |
| `renderer`, `renderers`       | What draws now, `gpu`, `software`, `plain`, `direct` or `simple`, and what [someone could choose](SOFTWARE.md#while-it-runs) |
| `colors`                      | With how many colors: a name of [`--colors`](SOFTWARE.md#few-colors), or `all`. In Rust, `screen.palette()` has the number |
| `paper`                       | The screen is e-ink, see [`SOFTWARE.md`](SOFTWARE.md#e-ink). Everything is light then, unless someone chooses dark |

Others see the ID with the name of the compositor, as in `compositor:dp-1`, and use it like that. In Rust, `byo::screens::Screens` knows
them all, with one line for each command.

## One plane

All screens show parts of one plane. The coordinates of events (`client-x`), `?measure`, and of all that is at the top level are those of
the plane, and 0 is the left upper corner of the main screen. So something on a screen to the left of it has negative ones.
Windows can be moved from one to another, and can be between two.

A program that doesn't know about any of this is on the main screen, as if there were no other. Something else at the top level can say where it
belongs:

```
+view bar class="absolute left-0 top-0 w-full h-7" screen=compositor:dp-2
```

`left-0`, `w-full`, `h-full` and so on are those of that screen then, and events are still in the plane. If the screen goes away, it is on the main one until
there is one of that name again. `screen` only counts at the top level, as everything else is where its parent is.

Nothing is cut off at the edge of a screen that has others next to it. What should be on all of them, such as what covers everything while someone chooses something,
can be as large as all screens together, or have one view for each.

With a single screen, everything is drawn right into its window, as if none of this existed. With several, all of it is drawn into one picture, and
each window shows a part of that. The same is done while a screen shows [HDR](COLOR.md#how-it-is-drawn). It has as many pixels as the screen with the largest `scale` needs, so others look like something
that was scaled down.

## A part that is taken away

A keyboard that is always there takes the lower part of a screen away from everything else:

```
+screen-inset inset bottom=273 screen=compositor:dp-1
```

For all others, the screen ends above it: its `height` is that much lower, and `h-full`, `bottom-0` and so on are those of what is left. So the home screen,
the dock, panels, sheets and windows in the full screen make space for it without knowing about it. What the client of the `screen-inset` has at the top level is
still on all of the screen, as is a view with the flag `whole-screen`, such as the wallpaper. In Rust, `Screen::whole` is the place with that part, for
those who need to know how screens are next to each other.

Without `screen`, it is the main one. At least a quarter of the screen stays for the others. If there are several on a screen, the highest one counts. It ends with
its object, and while the screen is locked, there is none. Only the [keyboard](../../services/keyboard/KEYBOARD.md) and the
[controller](../../services/controllers/CONTROLLERS.md) on the screen may have one.

## A phone among them

A phone isn't next to anything. It has a part of the plane to the right of the others, or the others are to the right of it if it is the main
one, always with a gap of 64 px (`byo::screens::settle_apart`). As everything is in one picture, that is only as large as it has to be:

- What is at the top level on one of them ends in the middle of the gap, even if it is larger or has a shadow. That is the screen that it names, or
  else the one that its middle is on. Something that covers all screens is on all of them. Layers in 3D space aren't cut off.
- A mouse is only on the other screens, if there are any. If each screen is a window of another desktop, one mouse goes through all of them, and is
  a finger in that of the phone.

Whether something is on a phone is about that object: the closest view or layer around it with `device`, or else the screen. `phone:` and `desktop:`, and
sizes for fingers, follow that, also if something is moved. `device=desktop` ends it for what is inside. Texts and terminals can't say it themselves, and what is
in 3D space, such as the size of a layer there, is as on the main screen.

## Where they are

People arrange them in Settings > Display. `byo-settings` has that in the list `screens` of the domain `display`, one per line:

```toml
[display]
screens = ["dp-1 x=0 y=0 main", "dp-2 x=1512 y=0 scale=1.25"]
```

and makes an object of each, which the compositor observes:

```
+screen-settings screen-dp-2 name=dp-2 x=1512 y=0 scale=1.25
```

Only where they are to each other matters. They are moved so that there is no gap, and none covers another one
(`byo::screens::settle`). One that isn't in the list is to the right of the others. `scale` is as in [`SCALE.md`](SCALE.md), instead of that for all, and so is `hdr` (see [`COLOR.md`](COLOR.md#the-setting)).

An entry can also have `device=phone` or `device=desktop`, and `cutout=130,0,130,40`, with commas as it can have no spaces. `mode=1024x768@60` and `depth=16` are for
[screens of our own](KMS.md#screens). Without `device`, `byo-settings` says that a
screen is a phone if its shorter side has less than 500 px, also for those that have no entry. A monitor with 640 × 480 on [KMS](KMS.md) isn't, and neither is a
wide one that only has that little space because of [larger pixels](SCALE.md#larger-pixels).
The name is that of the plug, as we don't get to know which monitor it is: two that are swapped get the settings of each other.

## Orientation

What is on a screen can be turned inside of it, as on a phone that someone holds sideways. The display stays as it is. Its `screen` has another
`width`, `height` and `pixels` then, and says how it is turned:

```
+screen dsi-1 x=0 y=0 width=844 height=390 … device=phone cutout="0 130 40 130" orientation=landscape-left
```

| `orientation` | |
|---|---|
| none | as it was built |
| `landscape-left` | the device was turned to the left, so its right side is up |
| `landscape-right` | to the right |
| `upside-down` | |
| `portrait` | for one that was built wide |

Everyone lays out again as for any other new size, and nobody else has to know about it: everything on the [plane](#one-plane) is upright, so are pictures and copies of the
screen, and what pointers and fingers do is turned back in the first step (`screens/pointer.rs`). Only when its part of the plane is put into the window is it turned
(`render/turn.rs`). That is why there also is a plane with a single screen while that is turned. `cutout` in `screen-settings` is always as if nothing were turned.

What decides, the first one that says something:

1. the app in front on a phone, with `orientation=landscape` or `portrait` of its [`app-window`](../../services/windows/WINDOWS.md). `byo-windows` passes that on:
   `+screen-orientation o to=landscape screen=compositor:dsi-1`;
2. `orientation` of its `screen-settings`, from `screens = ["dsi-1 orientation=portrait"]` in the domain `display`. It can also be `landscape` for whichever side fits. This is the
   rotation lock;
3. for a phone, the side that is up: `+orientation-sensor orientation up=right` of [`byo-hardware`](../../services/hardware/HARDWARE.md). If that is the bottom, or unknown, nothing changes.

People and programs with the profile `hardware` turn it with a message to the settings:

```
.turn settings:screen-dsi-1 to=landscape
.turn settings:screen-dsi-1 by=left
.turn settings:screen-dsi-1 to=auto
```

When it changes, the last picture stays until nobody has anything more to say, for 350 ms at most. Then it turns within the display, gets the shape of the new one on the way, and
fades into it. Without motion, it only fades. `screens/turn.rs` has the steps.

In a window on a computer, the display lies there like a phone on a table, so what is in it is on its side. ⌃⇧F7 turns a phone to the left. With `--turn-window`,
as `./run.sh --phone` has it, the window gets the other shape instead, and everything stays upright, without the motion. `./run.sh --phone --turn-inside` is for looking at that. `--size 844x390` is one that was built wide.

## In a window

`byo-compositor --screens 2` opens two windows, and each is a screen. One can add more in Settings > Display, or with

```
.add compositor:screen-1
.remove compositor:screen-2
```

which needs the profile `screen-count`. `--screens phone,desktop` opens one with the size of a phone (390x844, or what `--size` says) and one for a desktop. The first one is
the main one. `./run.sh --phone-and-desktop` does that. There can be 8. Closing a window removes its screen, and the desktop ends with the last one.

With `--fullscreen`, as in the real session, each monitor has a window that fills it, and they come and go with the monitors. If there is only
one window for all of them, as cage has it, each part of it that is on a monitor is a screen.

## Screens for others

A program with the profile `screens` can have one more, which nobody sees, or a copy of one that there is. That is for remote desktops:

```
+virtual-screen v1 name="Remote" width=1280 height=800 scale=2
+screen-copy c1 of=compositor:dp-1
```

The first has a `screen` like any other, `virtual-<client>-v1`. With the flag `pointer`, the pointer is on the pictures. Whoever has
made one gets them:

```
!frame 7 v1 path=/proc/123/fd/9 width=2560 height=1600 stride=10240 format=xrgb8888 scale=2 damage="0 0 64 64, 200 10 30 20"
!ack frame 7
```

The numbers are pixels. `damage` is what is different from the picture before, and the memory has everything. Only what was drawn again is copied from the GPU, if the picture is all of a screen without a pointer in it. It is only drawn to
again after the `!ack`, and there is no other `!frame` before that, so slow programs get fewer pictures, and only
the last one. If nothing changes, nothing is sent. `path` is the same one until the size changes.

`!cursor 3 v1 name=text` says what the pointer looks like: a name as in CSS, `none`, or `custom` for a picture of its own.

While there is a `screen-copy`, there is a `screen-recording` object, so everyone at the computer sees a sign for it in the menu bar. Password fields are black
in it, but not in a `virtual-screen`, as whoever has that types there. While the screen is locked, both show the lock.

A `screen-copy` can also be `of` a view, such as that of a window. It shows only that and what is in it, also if something is in front of it, or it isn't on the screen:

```
+screen-copy c2 of=windows:notes-app_-notes-root
!frame 8 c2 path=/proc/123/fd/11 width=1600 height=1200 stride=6400 format=argb8888 scale=2 damage="0 0 1600 1200"
!cursor 4 c2 name=text x=120.5 y=48
```

- It has the natural size of the view, so it stays the same while a window is zooming or in the dock. If the size changes, so does `path`.
- `format` is `argb8888`, with colors multiplied by alpha, as windows have round corners.
- `!cursor` also says where the pointer is on it, in logical pixels, and comes again when that changes. Without `x` and `y`, it isn't there, or something else is in front.
  The flag `pointer` draws it.
- If the view isn't drawn at all, e.g. with `display=none`, the last picture stays. While the screen is locked, nothing comes.
- If the view is gone, there are no more pictures, until there is one with that ID again.

`byo-compositor --headless` has no window at all, only virtual screens. To use what is on one, there are `.point`, `.press`, `.release` and `.scroll`,
see [`INPUT.md`](INPUT.md#a-mouse-somewhere-else).

## Open

- The pictures of all screens are one, so a screen with `scale=1` next to one with 2 costs four times as many pixels as it would need. The picture
  can't be larger than the GPU allows. Everything is drawn with fewer pixels then.
- All screens are drawn at the same time, so if they have different refresh rates, nobody promises which one counts.
