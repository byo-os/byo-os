//! Pictures that are drawn by code: [`walls`] for behind everything, and [`savers`] for when nobody is there.
//!
//! It knows nothing about the protocol, files or the network, so the same code draws them full screen, in the
//! settings, and in the tests. See `SCENES.md`.

pub mod draw;
pub mod logo;
pub mod noise;
pub mod savers;
pub mod solid;
pub mod text;
pub mod walls;
