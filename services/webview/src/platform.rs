//! All that depends on the system: how the engine is started and talked to, and how it shares memory.
//!
//! On Linux, that is a socket with file descriptors, and the compositor can open the memory of pages itself. On macOS,
//! the engine only takes Mach ports, and pages are in an `IOSurface`, which has to be copied for the compositor.
//! `WEBVIEW.md` says more.
//!
//! Both have the same functions:
//! - `start` runs the hub, and returns a `Sender` and a `Receiver` for messages.
//! - `cut_off` takes away its network, where `can_cut_off` says that this works.
//! - `hosts` is where programs are described that it may start for extensions.
//! - `HAS_MAC_KEYS` and `HAS_MOMENTUM` say what the engine expects there.
//! - `Handle` is a file or memory that comes with a message.
//! - `Pixels` is a picture in such memory, which a `buffer` can show.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mach;
#[cfg(target_os = "macos")]
mod macos;
// These two don't need a Mac, so that they are tested everywhere.
#[cfg(any(target_os = "macos", test))]
mod message;
#[cfg(any(target_os = "macos", test))]
mod part;

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "macos")]
pub use macos::*;

/// A part of a picture: left, top, width and height
pub type Part = (i32, i32, i32, i32);
