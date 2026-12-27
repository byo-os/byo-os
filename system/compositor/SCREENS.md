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

Nothing is cut off at the edge of a screen. What should be on all of them, such as what covers everything while someone chooses something,
can be as large as all screens together, or have one view for each.

With a single screen, everything is drawn right into its window, as if none of this existed. With several, all of it is drawn into one picture, and
each window shows a part of that. It has as many pixels as the screen with the largest `scale` needs, so others look like something
that was scaled down.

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
(`byo::screens::settle`). One that isn't in the list is to the right of the others. `scale` is as in [`SCALE.md`](SCALE.md), instead of that for all. The
name is that of the plug, as we don't get to know which monitor it is: two that are swapped get the settings of each other.

## In a window

`byo-compositor --screens 2` opens two windows, and each is a screen. One can add more in Settings > Display, or with

```
.add compositor:screen-1
.remove compositor:screen-2
```

which needs the profile `screen-count`. There can be 8. Closing a window removes its screen, and the desktop ends with the last one.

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

The numbers are pixels. `damage` is what is different from the picture before, and the memory has everything. It is only drawn to
again after the `!ack`, and there is no other `!frame` before that, so slow programs get fewer pictures, and only
the last one. If nothing changes, nothing is sent. `path` is the same one until the size changes.

`!cursor 3 v1 name=text` says what the pointer looks like: a name as in CSS, `none`, or `custom` for a picture of its own.

While there is a `screen-copy`, there is a `screen-recording` object, so everyone at the computer sees a sign for it in the menu bar. Password fields are black
in it, but not in a `virtual-screen`, as whoever has that types there. While the screen is locked, both show the lock.

`byo-compositor --headless` has no window at all, only virtual screens. To use what is on one, there are `.point`, `.press`, `.release` and `.scroll`,
see [`INPUT.md`](INPUT.md#a-mouse-somewhere-else).

## Open

- The pictures of all screens are one, so a screen with `scale=1` next to one with 2 costs four times as many pixels as it would need. The picture
  can't be larger than the GPU allows. Everything is drawn with fewer pixels then.
- Wayland apps are told of a single output, with the size of the main screen. Their windows can be on any.
- All screens are drawn at the same time, so if they have different refresh rates, nobody promises which one counts.
