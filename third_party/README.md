# Changed copies of crates

`[patch.crates-io]` in the root `Cargo.toml` uses these instead of those of crates.io. They keep their
own licenses.

- `bevy_text` 0.20.1: a text with a glyph that has no picture isn't shown at all there, which is the case
  for spaces of emoji fonts such as Nudge and Noto Color Emoji. Here, only that glyph is left out. The
  change is in `src/pipeline.rs`, marked with `BYO/OS`. It can go once Bevy does the same. Fonts that are
  made of pixels also stay at whole pixels after a character of another font there.
