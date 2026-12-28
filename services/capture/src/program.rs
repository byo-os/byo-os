//! Programs of others that we use.

use std::sync::LazyLock;

pub use byo_kit::component::program as find;
use byo_kit::component::{Component, list};

/// What makes and reads videos and most kinds of sound. The project itself only has its source code.
pub static FFMPEG: LazyLock<&Component> = LazyLock::new(|| list::component("ffmpeg"));
