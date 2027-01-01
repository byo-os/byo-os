//! Where finished pictures go: a window of another system, or a screen of our own.
//!
//! Whoever draws only knows [`Output`]. It says how large it is, how pixels are in its memory ([`Format`]), and lends that
//! memory for a moment. What was in it before is so many frames old, so only what has changed since then is put into it.

use std::sync::Arc;

use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use byo_raster::{IRect, Screen};

use super::store::screen_of;
use crate::pointer::Pointer;

/// How pixels are in memory. Numbers with more than one byte begin with the lowest one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(
    not(all(target_os = "linux", feature = "kms")),
    expect(dead_code, reason = "windows only have the first one")
)]
pub enum Format {
    /// 32 bits: blue, green, red and a byte that nobody looks at
    #[default]
    Xrgb8888,
    /// 24 bits: blue, green and red
    Rgb888,
    /// 16 bits, with red in the highest five
    Rgb565,
    /// 16 bits, of which the highest one doesn't count
    Xrgb1555,
    /// 8 bits, which are the number of a color in the palette
    Indexed8,
    /// 8 bits, from black to white
    Gray8,
    /// So few bits that several pixels are in a byte: 1, 2 or 4, which are the number of a color in the palette
    Packed {
        bits: u8,
        /// The first pixel is in the highest bits. Otherwise, it is in the lowest ones.
        is_high_first: bool,
    },
    /// 4 bits for the 16 colors of VGA, each in a plane of its own. Here, the planes are one after the other in each row, with a
    /// quarter of the stride for each.
    Planar4,
}

impl Format {
    /// How many bits each pixel has
    pub fn bits(self) -> u32 {
        match self {
            Self::Xrgb8888 => 32,
            Self::Rgb888 => 24,
            Self::Rgb565 | Self::Xrgb1555 => 16,
            Self::Indexed8 | Self::Gray8 => 8,
            Self::Packed { bits, .. } => bits.into(),
            Self::Planar4 => 4,
        }
    }

    /// How many colors its palette has, if it has one
    pub fn colors(self) -> Option<usize> {
        match self {
            Self::Indexed8 | Self::Packed { .. } | Self::Planar4 => Some(1 << self.bits()),
            _ => None,
        }
    }
}

/// The memory that the next picture goes into
pub struct Memory<'a> {
    pub bytes: &'a mut [u8],
    /// How many bytes there are from one row to the next
    pub stride: usize,
    /// How many frames old what is in it is: 1 is the last one. 0 if nobody knows what is in it.
    pub age: usize,
}

/// Puts what has changed into the memory, and returns which pixels look different from the last frame that was shown.
pub type Fill<'a> = dyn FnMut(Memory<'_>) -> Vec<IRect> + 'a;

pub trait Output {
    fn format(&self) -> Format {
        Format::Xrgb8888
    }

    /// Have `fill` put a picture of this size, in pixels, into the memory, and show it.
    fn show(&mut self, size: UVec2, fill: &mut Fill) -> Result<(), String>;

    /// Whether it can take a picture now. `None` if it doesn't know, so there is one every 16 ms at most.
    fn is_ready(&self) -> Option<bool> {
        None
    }

    /// Whether nothing of what was shown is there any more, e.g. as someone else had the screen
    fn is_lost(&self) -> bool {
        false
    }

    /// The colors from number `first` on, as `0xRRGGBB`. Only for formats with a palette.
    fn set_palette(&mut self, _first: usize, _colors: &[u32]) -> Result<(), String> {
        Ok(())
    }

    /// The mouse pointer, and where it points, if that has to be in the picture, as the screen can't show it by itself
    fn pointer(&self) -> Option<(Arc<Pointer>, IVec2)> {
        None
    }
}

/// Those of windows that aren't from another system. A non-send resource.
#[derive(Default)]
pub struct Outputs(pub EntityHashMap<Box<dyn Output>>);

impl Outputs {
    /// The colors that all of them have, if these are only a few
    pub fn screen(&self) -> Option<Screen> {
        let mut all = self.0.values().map(|o| screen_of(o.format()));
        let first = all.next()?;
        first.filter(|_| all.all(|other| other == first))
    }

    /// Whether all of them can take a picture now, if they know
    pub fn are_ready(&self) -> Option<bool> {
        let known = self.0.values().filter_map(|o| o.is_ready());
        known.reduce(|a, b| a && b)
    }
}
