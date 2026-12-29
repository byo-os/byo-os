//! The live picture, in memory that the compositor reads.

use std::io;

use byo::Prop;
use byo::memory::Shared;
use byo_kit::out::val;
use memmap2::{MmapMut, MmapOptions};

use crate::frame::{Frame, Shape, length};

/// One is shown, one may still be read, and one is free.
const COUNT: usize = 3;

struct Memory {
    shared: Shared,
    pixels: MmapMut,
    size: (usize, usize),
    /// The last picture that was in it
    frame: u64,
}

impl Memory {
    fn new(size: (usize, usize)) -> io::Result<Self> {
        let length = length(size.0, size.1);
        if length == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let shared = Shared::new(length as u64)?;
        // SAFETY: Nobody makes it smaller.
        let pixels = unsafe { MmapOptions::new().len(length).map_mut(shared.file())? };
        Ok(Self {
            shared,
            pixels,
            size,
            frame: 0,
        })
    }
}

#[derive(Default)]
pub struct Screen {
    memory: Vec<Memory>,
    frame: u64,
    released: u64,
}

impl Screen {
    /// The compositor has read all up to this one.
    pub fn release(&mut self, frame: u64) {
        self.released = self.released.max(frame);
    }

    /// Whether there was ever something in it
    pub fn has_shown(&self) -> bool {
        self.frame > 0
    }

    /// Put a picture there. Returns the props of the `buffer`, or nothing if there is no memory that nobody reads.
    pub fn show(&mut self, frame: &Frame, is_mirrored: bool) -> io::Result<Option<Vec<Prop>>> {
        let size = (frame.width, frame.height);
        let released = self.released;
        self.memory.retain(|m| m.size == size || m.frame > released);
        let is_free = |m: &Memory| m.size == size && m.frame <= released;
        let at = match self.memory.iter().position(is_free) {
            Some(at) => at,
            // Those with the size from before go once they were read.
            None if self.memory.len() < COUNT * 2
                && self.memory.iter().filter(|m| m.size == size).count() < COUNT =>
            {
                self.memory.push(Memory::new(size)?);
                self.memory.len() - 1
            }
            None => return Ok(None),
        };
        self.frame += 1;
        let memory = &mut self.memory[at];
        memory.frame = self.frame;
        let shape = Shape {
            is_mirrored,
            ..frame.whole()
        };
        frame.shape_into(&shape, size, &mut memory.pixels);
        Ok(Some(vec![
            memory.shared.prop(),
            val("width", size.0.to_string()),
            val("height", size.1.to_string()),
            val("format", "yuv420"),
            val("color-matrix", "bt601"),
            val(
                "color-range",
                if frame.is_full { "full" } else { "limited" },
            ),
            val("frame", self.frame.to_string()),
        ]))
    }
}

#[cfg(test)]
mod tests {
    use byo_kit::props::get;

    use super::*;

    #[test]
    fn nobody_writes_to_what_is_read() {
        let mut screen = Screen::default();
        let frame = Frame::plain(4, 2, [1, 2, 3]);
        for i in 1..=3 {
            let props = screen.show(&frame, false).unwrap().unwrap();
            assert_eq!(get(&props, "frame"), Some(&*i.to_string()));
        }
        assert!(screen.show(&frame, false).unwrap().is_none());
        screen.release(1);
        assert!(screen.show(&frame, true).unwrap().is_some());
        // Another size gets other memory.
        let large = Frame::plain(8, 4, [1, 2, 3]);
        let props = screen.show(&large, false).unwrap().unwrap();
        assert_eq!(get(&props, "width"), Some("8"));
        screen.release(5);
        assert!(screen.show(&large, false).unwrap().is_some());
        assert!(screen.memory.iter().all(|m| m.size == (8, 4)));
    }
}
