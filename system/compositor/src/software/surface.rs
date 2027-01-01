//! Windows of another system as an [`Output`], with softbuffer.

use bevy::prelude::UVec2;
use bevy::window::RawHandleWrapper;

use super::output::{Fill, Output};

#[cfg(feature = "windows")]
pub struct Surface(
    softbuffer::Surface<
        bevy::window::ThreadLockedRawWindowHandleWrapper,
        bevy::window::ThreadLockedRawWindowHandleWrapper,
    >,
);

#[cfg(feature = "windows")]
impl Surface {
    pub fn new(handle: &RawHandleWrapper) -> Result<Self, String> {
        // SAFETY: This is the main thread, as the system that draws isn't used elsewhere.
        let handles = unsafe { [handle.get_handle(), handle.get_handle()] };
        let [display, window] = handles;
        let context = softbuffer::Context::new(display).map_err(|e| e.to_string())?;
        let surface = softbuffer::Surface::new(&context, window);
        Ok(Self(surface.map_err(|e| e.to_string())?))
    }
}

#[cfg(feature = "windows")]
impl Output for Surface {
    fn show(&mut self, size: UVec2, fill: &mut Fill) -> Result<(), String> {
        use std::num::NonZeroU32;

        use super::output::Memory;

        let (Some(width), Some(height)) = (NonZeroU32::new(size.x), NonZeroU32::new(size.y)) else {
            return Ok(());
        };
        let surface = &mut self.0;
        surface.resize(width, height).map_err(|e| e.to_string())?;
        let mut buffer = surface.buffer_mut().map_err(|e| e.to_string())?;
        let age = usize::from(buffer.age());
        // SAFETY: Each pixel is four bytes, and any bytes are a pixel.
        let (_, bytes, _) = unsafe { buffer.align_to_mut::<u8>() };
        let stride = size.x as usize * 4;
        let damage = fill(Memory { bytes, stride, age });
        let rect = |r: &byo_raster::IRect| {
            Some(softbuffer::Rect {
                x: r.x0 as u32,
                y: r.y0 as u32,
                width: NonZeroU32::new(r.width() as u32)?,
                height: NonZeroU32::new(r.height() as u32)?,
            })
        };
        let damage: Vec<_> = damage.iter().filter_map(rect).collect();
        buffer
            .present_with_damage(&damage)
            .map_err(|e| e.to_string())
    }
}

/// Without the feature, there are none.
#[cfg(not(feature = "windows"))]
pub enum Surface {}

#[cfg(not(feature = "windows"))]
impl Surface {
    pub fn new(_handle: &RawHandleWrapper) -> Result<Self, String> {
        Err("I was built without windows".to_owned())
    }
}

#[cfg(not(feature = "windows"))]
impl Output for Surface {
    fn show(&mut self, _size: UVec2, _fill: &mut Fill) -> Result<(), String> {
        match *self {}
    }
}
