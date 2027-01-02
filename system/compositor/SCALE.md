# The size of everything

Two settings say how large everything on a display is, and how it is drawn. One can combine them, and change them at any time:

```sh
byo-settings write display scale 1.25
byo-settings write display rendering composited
```

They are also in Settings > Display. The slider there shows the whole scale of the display, with its pixel ratio in it: 200% is the recommended one
of a Retina display, and 100% that of an ordinary one. What is kept is only the part that is on top of that, as below. The compositor gets them as `display-settings settings:display`. If there are several of these, the
one that was made last counts. Apps can't make one.

## Size

`scale` goes from `0.5` to `3`, and is `1` if nobody says otherwise. It is on top of what the display itself wants (its *pixel ratio*,
such as 2 for a Retina display):

    scale of the display = pixel ratio × `scale`
    size of the desktop  = pixels of the display / scale of the display

So a display with 3840 × 2160 pixels and a pixel ratio of 2 is a desktop of 1920 × 1080, and one of 2560 × 1440 with `0.75`. Nothing gets larger if
the desktop would be smaller than 800 × 500, as one couldn't get back to the settings then. With `1`, nothing is different.

This isn't the `text-scale` of the [appearance](../../services/DESKTOP.md#appearance), which only makes text larger. The mouse pointer has
its own size, too.

## Drawing

| `rendering` | |
|---|---|
| `mixed` | Everything of ours is laid out and drawn with exactly the pixels that the display has, so text and curves are as sharp as they can be. Only programs that draw by themselves are at a whole scale. This is so without a setting |
| `composited` | Everything is laid out and drawn at the next whole scale, and then made smaller, as on a Mac. Lines and gaps that should be the same are, and fonts made of pixels stay even, but nothing is quite as sharp, and there are more pixels to draw |

If the scale of the display is whole already, both are the same, and nothing is made smaller.

With `composited`, a scale of 1.5 means that there are two pixels for a logical one in each direction, and 4 of these become 3 of the
display. Each of those is the average of all that it covers, by how much of them it covers (`render/reduce.wgsl`). That is the same
pass as for windows that are drawn small, see `render/detail.rs`. The average is that of light, not of the numbers in the picture, as
text is mixed with what is behind it in the same way.

That needs memory: 12 bytes for each pixel, or 20 while there is something with HDR. It isn't done with more than 33 million pixels, or
8192 in one direction. Everything is drawn as with `mixed` then, there is a line about it in the log, and the `display` object has the flag
`limited`.

## Larger pixels

`byo-settings write display pixel-size 2` draws everything as if the display had half as many pixels in each direction, and shows each of them as a square of
2 × 2. It can be up to 4. This is another thing than `scale`, which makes everything larger with all the pixels that there are: here, the
pixels themselves are larger, exactly the same size each, and nothing is blurred.

A display with a pixel ratio of 2 shows everything as large as before then, only less finely. One with 1 has less space, as if it
had a lower resolution. With 3 or 4, there can be so little space that the recommended scale goes down in steps of 5%, until a desktop of 1280 × 720 fits, but not below 75%, and not
to less than everything had without larger pixels. That is `pixel-ratio` then, so `scale` is on top of it as always. Without a GPU, a large display is much faster that way: four times as fast to draw with 2. It is also how colors and letters of old
screens look right on a display of today, as their dots would be too small to see.

Everyone hears the smaller number of `pixels`, and events are where they should be. The mouse pointer isn't drawn by us in a window, so it keeps its size. Virtual
screens don't change. Everything is drawn into a picture of its own, as for [several screens](SCREENS.md), and the last pass makes the squares.

## What programs hear

`scale` in `!resize` is how many pixels a program should draw for a logical one. It is always whole, rounded up, whatever is set
above. This is for programs with a [`buffer`](BUFFERS.md), Wayland and X11 apps, websites, maps and so on. We make smaller what they draw. So they
never have to deal with something such as 1.5, which many don't do well.

Views and `!resize` have logical pixels in all cases, and so do places of pointers, and what is scrolled.

Whoever needs the real pixels can observe the `display` object of the compositor:

```
+display compositor:display width=3840 height=2160 pixel-ratio=2 scale=1.5 drawn-scale=2
```

| Prop | |
|---|---|
| `width`, `height` | The pixels of the display |
| `pixel-ratio` | What the display itself wants, or a bit less with [larger pixels](#larger-pixels) |
| `scale` | The scale of the display, with the size that was chosen |
| `drawn-scale` | At which one everything is drawn. It is another one only with `composited` |
| `limited` | A flag: `composited` was chosen, but there would be too many pixels |

[Pictures of the screen](BUFFERS.md#screenshots), and videos of it, have the pixels of the display. Those of a window alone have the ones
that are drawn.

## How it works

`scale.rs` has all of it. The scale of the display is the scale factor of Bevy's window, so Bevy divides the places of pointers and fingers by it.
`Scale::shown` is that one, and `Scale::drawn` the one that is laid out and drawn at. Sizes and places of nodes (`ComputedNode`,
`UiGlobalTransform`) are in pixels that are drawn. So something that has to do with both, such as a screenshot, has to convert
between them: `Scale::on_display`.

The main camera still belongs to the window. Only the size of what it draws into is another one (`fit_camera`), so that the UI, blurred
glass, groups and layers don't know about it. The last pass then writes into the window, or into the picture for a screenshot.

With several displays, each can have a scale of its own, but all are drawn into one picture, with as many pixels as the one with the largest scale
needs. The pass that shows a part of it in each window makes that smaller. The `display` object is about the main one, and `screen` objects are about each, see
[`SCREENS.md`](SCREENS.md).

### Zooming in

There is nothing yet that makes a part of the screen larger for those who can't see well. It could be the same last pass, with a
part of what was drawn instead of all of it: `Drawing::reduction` has an offset and a ratio, which would be less than 1. That pass needs
a smooth filter for it, as the average makes squares then. Places of pointers would have to be converted before Bevy looks for what is
below them, and so would the parts of screenshots. To be sharp, the camera could draw only that part, with more pixels.
