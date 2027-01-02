# Changed copies of crates

`[patch.crates-io]` in the root `Cargo.toml` uses these instead of those of crates.io. They keep their
own licenses.

- `bevy_text` 0.20.1: a text with a glyph that has no picture isn't shown at all there, which is the case
  for spaces of emoji fonts such as Nudge and Noto Color Emoji. Here, only that glyph is left out. The
  change is in `src/pipeline.rs`, marked with `BYO/OS`. It can go once Bevy does the same. Fonts that are
  made of pixels also stay at whole pixels after a character of another font there.
  Lines can go from top to bottom (`src/vertical.rs`, see [`VERTICAL.md`](../system/compositor/VERTICAL.md)). Bevy has
  nothing like that yet.
- `bevy_ui` 0.20.1: a text with a minimum width or height was measured as if that were its size, so what scrolls
  seemed to be longer than it is. The change is in `src/measurement.rs`, and used in `src/widget/text.rs` and
  `src/layout/ui_surface.rs`, marked with `BYO/OS`. Text with such lines needs the height where others need the width.
  What begins at the right (`direction`) also scrolled to the wrong side, which is repaired in `src/layout/mod.rs`.
- `bevy_text` also draws letters whose pixels are all or nothing if `font_smoothing` is `None`, for screens with few
  colors. See `src/hard.rs` and `src/tuned.rs`, which are only ours.
- `bevy_text` draws letters with smooth edges for the part of a pixel that they begin at, and can use the strips of an LCD. See `src/smooth.rs`, which is
  only ours.
- `bevy_ui_render` 0.20.1: letters can have more contrast, and another share for red, green and blue, which needs another way to blend. See `Letters` in
  `src/lib.rs`, `src/ui.wesl` and `src/pipeline.rs`, marked with `BYO/OS`.
- `bevy_text` has letters in another size than they were laid out with, for [what is shown larger](../system/compositor/TEXT.md#larger-and-smaller). See
  `src/sharp.rs`, which is only ours.
- `parley` 0.11.1: a line with several fonts was measured too short if a later one has ligatures, such as “مُشغَّلاً” after an
  Arabic word, as the letters of others were skipped. The change is in `src/layout/line_break.rs`, marked with `BYO/OS`. With
  `LayoutContext::has_whole_advances`, glyphs are as wide as a whole number of pixels, for letters without smooth edges.

Each copy is the published crate with `<name>.patch`, made by `patch.sh`. After changing a copy, run `./patch.sh --save`,
which writes its patch again. `./patch.sh --check` says whether both are the same, also in CI. For a new version of Bevy or Parley,
change the versions and checksums in `patch.sh`, and run it without anything: it stops where a patch doesn't fit any more.
The copies are in the repository so that building doesn't need any of this.
