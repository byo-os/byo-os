//! Draws boxes, text and effects without a GPU. See `RASTER.md`.
//!
//! What there is to draw is a list of [`Item`]s, from the back to the front. [`changes`] finds out what of it differs from
//! the last one, and what has only moved, which [`Pixmap::shift`] copies. [`paint`] draws the rest, and of each item only
//! what nothing opaque in front of it covers, so most pixels are written once. [`Paper`] makes pictures for e-ink of it.

mod behind;
mod change;
mod color;
mod curl;
mod effect;
mod group;
mod ink;
mod item;
pub mod matter;
mod order;
mod pack;
mod paint;
mod palette;
mod paper;
mod photo;
mod pixmap;
mod region;
mod scale;
mod shape;
mod soften;
mod stamp;
mod tidy;

pub use change::{Change, changes};
pub use color::{decode, encode, from_srgb, over, to_srgb};
pub use curl::Curl;
pub use effect::{Edges, MOST_LINES, Relief, Splash};
pub use group::{Backdrop, DropShadow, Glass, Group, Mirroring, Opaque};
pub use ink::{Ink, Inks};
pub use item::{Capture, Clip, ClipShape, Item, Look, Scrolled};
pub use order::Dither;
pub use pack::{Layout, Planes, bits, bits565};
pub use paint::{Options, Surfaces, flip, paint};
pub use palette::Palette;
pub use paper::{Area, Paper, Screen, still_dotted};
pub use photo::{Photo, is_photo};
pub use pixmap::Pixmap;
pub use region::{IRect, Region};
pub use shape::{
    Border, Corners, Fill, Glyph, Glyphs, Gradient, Mask, Mix, Picture, Ramp, RoundBox, Shadow,
    Way, letter_light,
};
pub use soften::{blur, blur_step, enlarge_smoothly, reduce};
