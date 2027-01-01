//! Where pictures are drawn to, so that the compositor can read them.

use std::io;

use byo::Prop;
use byo::memory::Shared;
use byo_kit::out::val;
use memmap2::{MmapMut, MmapOptions};

/// One is shown, one may still be read, and one is free.
const COUNT: usize = 3;

struct Memory {
    shared: Shared,
    pixels: MmapMut,
    /// The last picture that was in it
    frame: u64,
}

/// Memory for pictures of one size
pub struct Memories {
    size: (u32, u32),
    all: Vec<Memory>,
    frame: u64,
    released: u64,
}

impl Memories {
    pub fn new(size: (u32, u32)) -> Self {
        Self {
            size,
            all: Vec::new(),
            frame: 0,
            released: 0,
        }
    }

    /// The compositor has read all up to this one.
    pub fn release(&mut self, frame: u64) {
        self.released = self.released.max(frame);
    }

    /// Whether another picture can be put somewhere
    pub fn is_free(&self) -> bool {
        self.all.len() < COUNT || self.all.iter().any(|m| m.frame <= self.released)
    }

    /// Put a picture there. Returns the props of the `buffer`, or nothing if everything may still be read.
    pub fn show(&mut self, rgba: &[u8]) -> io::Result<Option<Vec<Prop>>> {
        let free = self.all.iter().position(|m| m.frame <= self.released);
        let at = match free {
            Some(at) => at,
            None if self.all.len() < COUNT => {
                let shared = Shared::new(rgba.len() as u64)?;
                // SAFETY: Nobody makes it smaller.
                let pixels = unsafe { MmapOptions::new().len(rgba.len()).map_mut(shared.file())? };
                self.all.push(Memory {
                    shared,
                    pixels,
                    frame: 0,
                });
                self.all.len() - 1
            }
            None => return Ok(None),
        };
        let memory = &mut self.all[at];
        if memory.pixels.len() != rgba.len() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.frame += 1;
        memory.frame = self.frame;
        memory.pixels.copy_from_slice(rgba);
        Ok(Some(vec![
            memory.shared.prop(),
            val("width", self.size.0.to_string()),
            val("height", self.size.1.to_string()),
            val("format", "xbgr8888"),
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
        let mut all = Memories::new((2, 1));
        for i in 1..=3 {
            let props = all.show(&[1; 8]).unwrap().unwrap();
            assert_eq!(get(&props, "frame"), Some(&*i.to_string()));
        }
        assert!(!all.is_free() && all.show(&[1; 8]).unwrap().is_none());
        all.release(1);
        assert!(all.is_free() && all.show(&[1; 8]).unwrap().is_some());
        all.release(4);
        assert!(all.show(&[1; 4]).is_err());
    }
}
