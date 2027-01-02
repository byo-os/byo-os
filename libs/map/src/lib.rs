//! A map that any program can have in its views, with the look of the app Maps: [`map::Map`].
//!
//! It is drawn here from vector tiles, with or without a GPU. What people do with it is in [`hands`], what is in front of
//! it in [`chrome`] and [`drawings`], and looking for places in [`search`]. Programs that only want to show one should use the
//! object `map-view` of `byo-places`, which needs nothing of this. See `apps/maps/MAPS.md` for how it works, and what is sent
//! to whom.

pub mod cache;
pub mod canvas;
pub mod chrome;
pub mod consent;
pub mod drawings;
pub mod geo;
pub mod gpu;
mod handover;
pub mod hands;
pub mod ids;
pub mod labels;
mod line;
pub mod loader;
pub mod locate;
pub mod map;
mod mesh;
pub mod motion;
pub mod mvt;
pub mod paint;
pub mod painters;
pub mod saved;
pub mod search;
pub mod shapes;
pub mod skyline;
pub mod solid;
pub mod sources;
pub mod stage;
pub mod style;
pub mod tiles;
