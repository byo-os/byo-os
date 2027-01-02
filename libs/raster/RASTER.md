# Drawing without a GPU

`byo-raster` draws boxes with round corners, borders, shadows, gradients, pictures, letters, groups and glass into memory. It knows
nothing about Bevy, windows or our protocol. The compositor uses it if there is no GPU, see
[`SOFTWARE.md`](../../system/compositor/SOFTWARE.md).

```rust
let items = vec![Item::new((1, 0), place, Clip::all(), Look::Fill(fill))];
let change = changes(&old, &items, target.rect());
if let Some((region, by)) = &change.shift {
    target.shift(region, *by);
}
let drawn = paint(&items, &change.damage, &mut target, &mut surfaces, &Options::default());
```

## Items

There is no tree, only a list of items from the back to the front. Each has a `key`, which is the same as long as it is the same
thing, a `place` (where its left upper corner is, and how it is turned), a `clip`, and a `look`. Whoever uses this makes the whole list
for each frame, which is little work compared to drawing.

## Only what one can see

- `changes` compares the list with the last one, and returns the damage: where something is new, gone or different. If several things
  have moved together, as when something scrolls, it also returns a `shift`, which is a copy within the picture. Then only what that has
  uncovered is drawn. Something that stays where it is in front of it, such as a label or a border, is only drawn again where it is, not
  what is between its lines. Nothing can be copied by a part of a pixel, so whatever moves should do that by whole ones.
- `paint` goes through the items from the front to the back first. What is opaque takes its area away from all that is behind it, so
  each pixel is drawn about once, however many windows there are.

This is how desktops drew before they had compositors, only that nobody has to ask the programs to do it again. It works with a single
picture, which can be that of the screen.

A part that is drawn again is exactly the same as if everything was. `tests/changes.rs` checks that with random changes.

## Colors

A pixel is a `u32` with alpha, red, green and blue, as most systems want it in a window. Colors are mixed as light, as on the GPU, with
tables for the way there and back. Pictures that are drawn into have their colors multiplied by alpha, and a `Picture` doesn't.

## Groups and glass

A `Group` puts a picture from `Surfaces` into another one, with opacity, round corners, a shadow and what glass does. A `Capture` keeps
what was drawn so far, blurred, for the glass that comes after it. Only what the panes show of it is blurred, and if any of that
changes, all of it is drawn again (`behind.rs`).

A `Curl` bends one like a page that is turned (`curl.rs`). Only the sides of it that one sees are read, so it costs about as much as one that
is scaled.

## What is kept

Soft shadows and the edges of bubbles take far longer to calculate than anything else, and are mostly the same. Once one is there for the
second time, its colors are kept (`stamp.rs`), up to 32 MB of them for the whole program.

## E-ink

`Paper` makes a picture with the colors of a `Screen`: black and white, grays, colors in steps or with some bits, up to 16 inks, or 256 colors. Colors in between are
patterns of dots. These don't depend on what is around them, so what hasn't changed keeps its dots, and the screen doesn't have to show
it again. `show` returns what has really changed.

What is scrolled has its `Scrolled` in each `Item`, and `by` of an `Area` moves the pattern with it. `still_dotted` says for which pixels
the old dots are right after a `shift`, so that these are copied, too.

`tidy` comes before drawing. It changes the list so that what has only one color gets one that is an even pattern: 1, 2, 4, 8, 12, 14 or 15 of
16 parts between two colors, or none or a half if there are many grays. It can only know what has one color from the list, as a slow gradient
looks the same in the pixels. So it also works out what something translucent is on top of. Lines, letters and pale pictures get a pure
color, and `dots` if they need some. See `tidy.rs`.

## Areas

`show` is told what is where, as an `Area` with the dots that suit it: even ones for what is plain, `Dither::Noise` for slow gradients and shadows, where a
pattern would have visible edges, and a `Photo` for pictures. Those have the error of each pixel passed on to the next ones (Floyd–Steinberg, or Atkinson with
black and white only), which is made once for the whole picture, so that it doesn't change if only a part is shown again. That is too slow and
restless for videos, which get noise. `is_photo` finds out which pictures are photos.

## 256 colors

A `Palette` has 110 colors that never change: a cube of 4 × 6 × 4 steps of red, green and blue (one sees more steps of green), and 14 grays. The
other 146 follow what is shown. All is drawn with the fixed ones first. Then `look_for` finds which colors would help the most, they get places that
no pixel uses, and only then what is better with them is drawn again. So nothing flashes, as it did when programs exchanged the whole palette.

## Packing

`pack.rs` writes what a `Paper` has made as old hardware wants it: several pixels in a byte, planes of bits as in the 16 colors of EGA and VGA, Mode X with four
planes of bytes, the two halves of CGA and the four of Hercules, or 16 bits for each pixel.

## Opposite colors

`Invert`, and rings of `Edges` that are `inverted`, have the opposite color of what has been drawn below them. Drawing them again gives back exactly
what was there. So if nothing but these has changed, they are in `flips` of a `Change`, both as they were and as they are, and `flip` draws them
without anything below. That doesn't work where something is on top of them, for round corners, if something has moved by copying it, or without
smooth edges, as everything becomes black or white there. Then they are drawn like all others. Of outlines and borders, only the lines themselves count as changed, and not what
is in the middle, so a large one that moves is hardly any work.

## What makes it fast

`cargo run --release -p byo-raster --example speed` measures each kind of pixel with one thread. On a Xeon at 2.1 GHz, a plain area or a picture that is
copied takes about 0.5 ns for a pixel, which is as fast as the memory is, letters 5 ns, a translucent picture or one in another size 13 ns, and a photo that is shown with
16 inks up to 300 ns, once.

Vectors of the processor matter less than one would think. Building everything for AVX2 (`-C target-cpu=x86-64-v3`) changed nothing that could be measured, as colors
are mixed as light, and looking up what that is in tables takes most of the time. What helps is not to do something for each pixel that is the same for many:

- Opaque pictures are copied row by row, also those with round corners, except for the corners (`To::spans`).
- Pictures in another size are first made wider and then higher, so each of their pixels is looked at once instead of four times or more (`scale.rs`).
- A plain area on paper is the same few dots again and again, which are copied as a block.
- Columns are blurred eight at a time, as the next pixel in a row is in memory that is already there, and the one below it isn't.
- What takes long is kept, as above, also which inks a color is made of.

So it is as fast on processors that have no such vectors, and there is nothing that has to be written again for each of them. Anything that is faster has to look
the same as asking for each pixel, which a test in `scale.rs` checks.

Something in `Paper` that can change through a shared reference, such as a `Mutex`, has to be in a `Box`. Otherwise, everything in it is read again for each pixel,
which makes it half as fast.

## Threads

Large parts are drawn by several threads, each with some of the rows. The result is the same for any number of them.
