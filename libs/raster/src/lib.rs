//! Draws boxes, text and effects without a GPU. See `RASTER.md`.
//!
//! What there is to draw is a list of [`Item`]s, from the back to the front. [`changes`] finds out what of it differs from
//! the last one, and what has only moved, which [`Pixmap::shift`] copies. [`paint`] draws the rest, and of each item only
//! what nothing opaque in front of it covers, so most pixels are written once. [`Paper`] makes pictures for e-ink of it.

mod behind;
mod change;
mod color;
mod effect;
mod group;
mod item;
mod paint;
mod paper;
mod pixmap;
mod region;
mod shape;
mod soften;
mod stamp;
mod tidy;

pub use change::{Change, changes};
pub use color::{decode, encode, from_srgb, over, to_srgb};
pub use effect::{Edges, MOST_LINES, Relief, Splash};
pub use group::{Backdrop, DropShadow, Glass, Group, Mirroring, Opaque};
pub use item::{Capture, Clip, ClipShape, Item, Look};
pub use paint::{Options, Surfaces, flip, paint};
pub use paper::{Paper, Screen};
pub use pixmap::Pixmap;
pub use region::{IRect, Region};
pub use shape::{
    Border, Corners, Fill, Glyph, Glyphs, Gradient, Mask, Mix, Picture, Ramp, RoundBox, Shadow, Way,
};
pub use soften::{blur, blur_step, reduce};
