//! The parts of WinUI 3 that the host needs. `platforms/winui/generate` makes them from Microsoft's metadata, so never change them by hand.
#![cfg(windows)]
#![allow(warnings, clippy::all)]

mod bindings;

pub use bindings::*;

// So that it can be put into an `IReference`, as `UIElement.AddHandler` wants it.
// SAFETY: it can only be made from a closure that is both, and counts who has it with atomic numbers.
unsafe impl Send for PointerEventHandler {}
// SAFETY: as above
unsafe impl Sync for PointerEventHandler {}
