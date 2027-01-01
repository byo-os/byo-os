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
  uncovered is drawn.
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

## What is kept

Soft shadows and the edges of bubbles take far longer to calculate than anything else, and are mostly the same. Once one is there for the
second time, its colors are kept (`stamp.rs`), up to 32 MB of them for the whole program.

## E-ink

`Paper` makes a picture with the colors of a `Screen`: black and white, grays, colors in steps, or six inks. Colors in between are
patterns of dots. These don't depend on what is around them, so what hasn't changed keeps its dots, and the screen doesn't have to show
it again. `show` returns what has really changed.

## Threads

Large parts are drawn by several threads, each with some of the rows. The result is the same for any number of them.
