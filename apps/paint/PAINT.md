# Paint

`byo-paint` (`org.byo.Paint`) draws, and changes images. Its toolbox is the one that programs of this kind have had for decades: 16 tools
in two columns, the options of the current one below them, and colors at the bottom, one for each button of the mouse. All windows share the tools.

Windows narrower than 560 px, which only phones have, have all of that below the image, in rows that one can move to the side, and the image in the
middle, as large as fits. One finger draws there, and two move the image or change its size.

| File | |
|---|---|
| `pixels.rs` | An image in memory, and what is done to all of it: turning, sizes, inverting |
| `sheet.rs` | The image that is being changed, and undoing |
| `raster.rs` | Which pixels a path, a line or a color is on |
| `brush.rs`, `shapes.rs`, `letters.rs` | What is drawn by hand, shapes, and text |
| `select.rs` | A part that is selected, and floats |
| `board.rs` | What the tools do when someone presses, drags and lets go. It knows nothing about windows |
| `screen.rs` | Draws what one sees into a [`buffer`](../../system/compositor/BUFFERS.md) |
| `file.rs` | Reading and writing files |
| `window.rs`, `draw.rs`, `main.rs` | Windows, what is in them, and what others say |

## What isn't finished

All that a tool does at the moment is already in the image, but `Sheet` keeps what was there before, in squares of 64 × 64 pixels. While a
shape is dragged, or a selection floats, that is brought back and drawn over again for each step (`revert`). `commit` makes a step to undo of it, with only the
squares that are different. So saving always writes what one sees, and undoing takes back a selection that still floats.

It keeps up to 200 steps, and 384 MB. `state` has a number for each state that an image was in, which says whether it is the one in the file.

`paint` gives the color from before the action, not what the action has made of it. So a stroke that crosses itself doesn't get darker: `Marks`
has how much of the color each pixel gets, and only the largest value counts.

## What one sees

The compositor makes pictures smooth if it enlarges them, and pixels should stay sharp. So the buffer has as many pixels as the screen, with only the part
of the image that one sees, and 192 px more around it. It is in the content of a `scroll-view` and scrolls with it. Another part is only drawn once one gets to the
edge of it.

It draws nothing into the memory before `.release`. If that doesn't come within a second, the compositor was most likely started again, and it goes on.

The outline of what is selected is drawn there, too. The handles and the box for text are views above it.

## Files

It opens what `byo_kit::icons::decode` knows, and writes PNG, JPEG, BMP and WebP (without loss). Everything else, and images that move, can only be saved as another file,
as we would lose something. All of them become 8 bits per channel, and what cameras write about a photo isn't kept.

Files are written next to the old one and then renamed. If someone else has changed the file since, it asks first.

## Text

`letters.rs` uses the same library for layout as the compositor, so text stays where it was while it was typed. Fonts are those of the system, and ours if they are
in `$BYO_ASSETS`, or next to the program in a checkout. Inter is a part of the program, so there always is one.

## Limits

An image can have 16,384 pixels at each side, and 64 million altogether.

There are no layers, and nothing can be skewed or turned by other angles than 90°. There is no printing here, as Viewer does that.
