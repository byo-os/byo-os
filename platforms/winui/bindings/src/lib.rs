//! The parts of WinUI 3 that the host needs. `platforms/winui/generate` makes them from Microsoft's metadata, so never change them by hand.
#![cfg(windows)]
#![allow(warnings, clippy::all)]

mod bindings;

pub use bindings::*;
