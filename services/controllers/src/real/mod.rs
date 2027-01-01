//! Controllers that are connected to this computer.

use std::path::PathBuf;
use std::sync::Arc;

use byo_pads::names::{Button, Lettering};
use byo_pads::state::State;

#[cfg(target_os = "linux")]
pub mod database;
#[cfg(target_os = "linux")]
pub mod evdev;
#[cfg(target_os = "linux")]
pub mod iio;
#[cfg(any(target_os = "macos", windows))]
pub mod other;

/// What there is to know about one
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// The same for as long as it is connected
    pub key: String,
    pub name: String,
    pub lettering: Lettering,
    pub buttons: Vec<Button>,
    pub sticks: usize,
    pub can_rumble: bool,
    /// The numbers of who made it and what it is, such as `045e-028e`
    pub kind: String,
    /// Where the kernel has it
    pub path: Option<PathBuf>,
}

pub enum News {
    Added(Info, Option<Handle>),
    Changed(String, Box<State>),
    /// How it was turned, and what pulls at it
    Moved(String, [f32; 3], [f32; 3]),
    Removed(String),
}

pub type Tell = Arc<dyn Fn(News) + Send + Sync>;

#[cfg(target_os = "linux")]
pub use evdev::{Devices, Handle, battery};
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub use none::{Devices, Handle, battery};
#[cfg(any(target_os = "macos", windows))]
pub use other::{Devices, Handle, battery};

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod none {
    use super::Tell;

    pub struct Handle;

    impl Handle {
        pub fn grab(&self, _: bool) -> bool {
            false
        }

        pub fn rumble(&mut self, _: f32, _: f32, _: u16) {}
    }

    pub struct Devices;

    impl Devices {
        pub fn new(_: Tell) -> Self {
            Self
        }

        pub fn look_again(&self) -> bool {
            false
        }
    }

    pub fn battery(_: &std::path::Path) -> Option<(u8, bool)> {
        None
    }
}
