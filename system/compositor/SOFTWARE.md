# Without a GPU, and e-ink

The compositor can draw everything itself, for computers without a GPU, virtual machines and tests. That is faster than a driver that only
pretends to be a GPU, as only what has changed is drawn.

| Flag                  | What it does                                                                                  |
|-----------------------|-----------------------------------------------------------------------------------------------|
| `--software`          | looks as on a GPU, with glass, blur and reflections                                            |
| `--software=plain`    | nothing is blurred, bent or mirrored. Glass and bubbles have a color of their own instead. Opacity, round corners and shadows are as before |
| `--software=direct`   | all is drawn right into the picture of the screen                                              |
| `--software=simple`   | the same, without soft shadows, relief and motion, for very slow computers                     |
| `--eink[=<colors>]`   | like `simple`, with the colors of [e-ink](#e-ink)                                              |
| `--colors=<colors>`   | only as many colors as [old screens](#few-colors) had. Can be together with the others           |
| `--gpu`               | uses a GPU, or a driver that pretends to be one, in any case                                   |

`./run.sh` takes them, too. Without any, a GPU is used if there is one. On Linux, that is if there is a `/dev/dri/renderD*`, `/dev/nvidia0`
or `/dev/dxg`. On other systems, there always is one.

They work with `--headless`, screenshots, `virtual-screen` and `screen-copy`, too, and with [`--kms`](KMS.md), which needs no other desktop below.

The compositor can also be built without any support for GPUs, and needs about half of the memory then, see [`MEMORY.md`](MEMORY.md).

## While it runs

Both what draws and the colors can be changed at any time, without starting anything again:

```
byo-settings write display renderer software
byo-settings write display colors -string 256
```

`renderer` is `gpu`, `software`, `plain`, `direct` or `simple`, and `colors` is anything that `--colors` takes, or `all`. With `auto`, or without
them, it is what the compositor was started with. Settings > Display has both. Fewer than 256 colors also turn off glass and blur.

If it was started with a GPU, that stays open, and only shows the finished picture of the software. So every mode can be tried on any computer. Images
and buffers that only the GPU has are read back once, or each time a program draws into them, which is slow for videos. Nothing shows HDR then. If it was
started without a GPU, or has none, `gpu` is ignored.

On a screen of our own that has a palette, [`--kms`](KMS.md) sets that to exactly the colors that the picture has.

### What programs hear about it

Each [`screen`](SCREENS.md) has `renderer` and `colors`, and changes when they do. Most programs only need
[classes](THEME.md#classes-for-some-appearances-only) for it, such as `few-colors:border` or `software:shadow-none`, which follow by themselves. Those that
draw their own pictures can ask `byo_kit::device::drawn()`.

## Composited or direct

Usually, a view with opacity, a layer and so on has a picture of its own, which is then put into that of the screen. So it can have
any effect as a whole, and if it moves, nothing in it is drawn again.

With `direct`, there is only one picture, as in Windows 95 or X11 before there were compositors. Where something has changed, or was
covered and isn't any more, everything that one sees there is drawn again, from the front to the back. Whatever moves is copied within
the picture. Programs don't notice any of it, as the compositor knows the whole tree. It needs no memory
for pictures of groups, but is not always faster than `plain`, which can move a whole group at once. Effects are only about the same:

- each view in something with opacity has that opacity itself, so they shine through each other
- a `drop-shadow` is the shadow of the box
- only views that others show with `$view(id)` still have a picture of their own

Without a GPU, outlines can also have [the opposite color](THEMES.md#edges) of what is behind them, in all of these. Themes in the manner of the
nineties use that when windows are [moved](../../services/windows/WINDOWS.md#moving-and-resizing) and minimized. Lines and
[areas](LAYERS.md#opposite-colors) like that are removed by drawing them again, so what is behind them isn't drawn on the way. Moving an outline
takes about a quarter less time than a window, most of which is for everything else that happens in a frame.
`byo-settings write appearance window-drag outline` has it with every theme.

## Scrolling

What scrolls is moved within the picture, as desktops once did, and only what comes into view is drawn. That only works for whole pixels, so
without a GPU, lists also bounce at their ends by whole ones. In the window of the settings on a screen with 1280 x 720, a step takes drawing 22,000 pixels
with `--software=direct`, instead of 260,000. They are those at the edge, the scroll bar, and buttons near the pointer, as their light
leans to it. With few colors, the dots move with what is scrolled, or they would crawl over it. So they are moved as well, instead of being made again:
in a list of 1280 x 680, that is 29,000 pixels instead of 870,000 for each step. With compositing, what is behind glass has to be drawn again, too, such as below a dock that is in front of the window.

## What is different from a GPU

- Layers at the top level can be moved, turned and tilted in space, with the same perspective as on a GPU, but there is no light, bloom or glass that bends
  what is behind it, and those that go through each other don't cut each other: the one whose middle is farther away is behind the other one
- Borders with a gradient have its middle color.
- Bubbles mirror only what is closer than 40 px.
- HDR is shown as SDR.
- Buffers that are only on a GPU (dma-buf) stay empty.
- If a screen is turned or the theme changes, that isn't animated.

## E-ink

`<colors>` is `mono`, `gray4`, `gray16` (the usual one), `color` (16 steps of red, green and blue, as with a filter in front of gray e-ink)
`color6` (black, white, red, yellow, green and blue ink), or `inks:` with those that a panel has, such as `inks:black,white,orange`. People can choose these in Settings > Display, with “E-Ink Colors” under “Limit colors”. An ink is a
name, `#rrggbb`, or `orange=#c8641e`, where the second one is what it really looks like, if someone has measured that. Everything in between is a pattern of dots, which stay the same as long as
what is there does.

Nothing moves or fades, contrast is high, and there is a new picture at most every 120 ms, with all that has happened until then. The
`screen` objects have `paper`, so `byo-settings` makes everything light, unless someone has chosen dark. With only black and white or a few
inks, lines and text are black, as gray ones would be dots.

Only some patterns of dots look even. So everything with only one color gets the closest color that has such a pattern, or that is there
without any, and what is different from what it is on stays so. With four grays or less, or inks, also:

- Lines are too thin for a pattern. They have one of the colors that there are. One that is hardly different from what it is on is made of
  dots, which are counted once around all of it, so they are as even in round corners and where it ends as anywhere else.
- Edges aren't smooth, as what is between two colors would only be rough. Round lines have one pixel in each column where they are rather flat, and
  in each row where they are steep, like the circles of Bresenham, so there are never two next to each other.
- Letters are made for whole pixels, like those of old systems. They are hinted, automatically if the font has no hints, as is the case for
  most of ours. Each stroke has as many pixels as it is wide, wherever it is, so none is lost or twice as wide as the others, also
  if it is slanted. Where strokes meet, there are neither holes nor lumps. From 18 pixels on, strokes of two pixels or more keep
  the real shape of the letter, and only their inner edges move to make them as wide as they should be. Letters are a whole number of pixels wide, so that the space between
  them is even. Letters whose halves are alike, such as A and T, stay so,
  if need be with a pixel less. Those that still aren't good can be drawn by hand, see [`TUNED.md`](https://github.com/byo-os/tuned-fonts/blob/main/tuned/TUNED.md). Small Chinese,
  Japanese and Korean text has letters from [fonts that are made of pixels](https://github.com/byo-os/tuned-fonts/blob/main/tuned/TUNED.md#chinese-japanese-and-korean). All else is
  in `third_party/bevy_text/src/hard.rs`. Text can be a bit wider or
  narrower than on other screens because of that.
- Symbols that are pale, as they are disabled, are every other pixel, as on the first screens with windows. With four grays, they are gray.
- Shadows aren't soft, as they would only be dirt. Things that are above others have one of every other pixel at the right and below, 4 pixels wide for
  the window in front, and 2 for other windows, menus and so on. Bubbles, such as buttons in toolbars, have a line of one pixel right next to them, which is gray if there is a gray and the appearance is light, or else black, and a whole outline. That of one that can't be used is dotted. Ordinary buttons have none.

Gradients have all patterns, as one would see where they go from one to another otherwise. [Photos](#photos-and-videos) have none.

A color that no mix of the inks can be becomes the closest one that they can, and a gray instead of one on the other side of the color wheel: with black,
white and orange, blue is gray.

The compositor shows this in a window, or full screen. It doesn't talk to panels itself: there are many kinds, and how and when they
refresh is up to their driver. A program for one starts the compositor with `--headless --eink`, makes a `virtual-screen`, and gets each
picture with what has changed in it, see [`SCREENS.md`](SCREENS.md).

## Few colors

`--colors` is for screens that are as fast as others, but have fewer colors:

| Colors                    | What they are                                                                     |
|---------------------------|-----------------------------------------------------------------------------------|
| `565`, `555`, `444`, `332`| bits of red, green and blue. `565` is what is usually called 16-bit color          |
| `256`                     | [a palette](#256-colors) that changes with what is shown                           |
| `64`, `8`                 | 2 bits or one for each of red, green and blue                                      |
| `16` or `vga`, `cga`      | the colors that VGA and CGA begin with                                             |
| `gray64`, `gray16`, `gray4`, `mono` | grays                                                                    |
| `inks:…`                  | any up to 16 colors, as for e-ink                                                 |
| `all`                     | no limit                                                                          |

Those without enough colors for smooth edges (`cga`, `16`, `8`, `64`, `gray4`, `mono` and inks) have the lines, letters and shadows of [e-ink](#e-ink), and nothing is seen through glass. The dock and menus are solid then, without light on their edges, and have the same
sharp lines and shadows as windows.
Text and controls are only black and white with these, unless a theme says [what it is like with few colors](../../assets/themes/THEMES.md#few-colors).
The others have soft shadows, and bubbles the thin line, too, but only a bit darker than what is there.

A window still gets all 24 bits for each pixel, so this shows what it would look like. On [`--kms`](KMS.md#few-colors), it happens by itself, as the screen has it. `Layout` of `byo-raster` writes them as such screens want them, packed
or in planes.

### 256 colors

The first 110 colors never change: a cube with 4 steps of red, 6 of green and 4 of blue, and grays, so that there are 16 with black and white. All can
be drawn with patterns of these. The other 146 are for what is on the screen: first for things with one color, such as
those of the theme, unless the cube has them, and then for pictures.

On old systems, all flashed in wrong colors when the palette changed. Here, colors that will be replaced are left out first: what
had them is drawn with patterns of others, and only after that is on the screen, they change, and all is drawn once more with the new ones. That
happens at most every 700 ms, and only if it makes things clearly better.

### Photos and videos

How colors are mixed depends on what something is:

- Things with one color have even patterns.
- Photos that stay as they are have what is wrong about each pixel passed on to those next to it (Floyd and Steinberg, or Atkinson in black and white). This is
  done once for the whole photo, and kept, so it doesn't flicker when something moves in front of it. A picture is a photo if it is at least 48 pixels wide and high and has many colors.
- Videos, and photos for as long as they move, have noise that is the same in each picture, or they would flicker. So do gradients, shadows, glass and the light on bubbles with 256 colors.

## How it works

`software/collect.rs` finds what each camera would draw after Bevy has done the layout, as a list for [`byo-raster`](../../libs/raster/RASTER.md).
`painter.rs` compares it with the last one and draws the difference, and `present.rs` puts it into the windows, with only the changed parts
where the system can do that. Each window is an `Output` (`output.rs`), and so are the screens of [`--kms`](KMS.md). If one of these has fewer colors, `store.rs` knows
which, and how they are in memory. Bevy has no renderer then. If you add something that is drawn, it needs to be there as well.

`RUST_LOG=byo_compositor::software=trace` says how many pixels were drawn and how long it took. The tests compare what was drawn bit by bit with
the same from the start, for each of the flags.
