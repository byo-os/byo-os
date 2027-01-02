//! Game controllers, without any devices: what they have, what a game can want of them, and how one looks and works on a screen.
//! `byo-controllers` uses it for the one on this screen, and `byo-trackpad` for the one of another device. See
//! `services/controllers/CONTROLLERS.md`.

pub mod changes;
pub mod draw;
pub mod hands;
pub mod layout;
pub mod names;
#[cfg(target_os = "linux")]
pub mod sensors;
pub mod state;
mod symbols;
pub mod wants;
