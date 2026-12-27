//! Shows a picture in a `buffer`: memory that the compositor reads. There are a few pieces of it, so that none is drawn to
//! while it is read, see `system/compositor/BUFFERS.md`.

use std::time::Duration;

use byo::Prop;
use byo::memory::Shared;
use memmap2::{MmapMut, MmapOptions};

use crate::picture::{Picture, Rect, add};

/// One that is shown, one that is read, and one to draw into
const MOST: usize = 3;

/// How long the memory stays after the end, for a compositor that is about to open it
const GRACE: Duration = Duration::from_secs(1);

struct Piece {
    shared: Shared,
    map: MmapMut,
    /// The last frame that was in it
    frame: u64,
    /// What is new since then
    damage: Vec<Rect>,
}

impl Piece {
    fn new(size: (u32, u32)) -> std::io::Result<Self> {
        let length = size.0 as usize * size.1 as usize * 4;
        let shared = Shared::new(length as u64)?;
        // SAFETY: Only we write to it, and others only read what was released to them.
        let map = unsafe { MmapOptions::new().len(length).map_mut(shared.file())? };
        Ok(Self {
            shared,
            map,
            frame: 0,
            damage: vec![Rect::new(0, 0, size.0, size.1)],
        })
    }
}

#[derive(Default)]
pub struct Surface {
    pieces: Vec<Piece>,
    /// Of another size, until they were read
    old: Vec<Piece>,
    size: (u32, u32),
    frame: u64,
    released: u64,
    /// What wasn't shown yet
    damage: Vec<Rect>,
    /// There was something new, but no memory to put it into.
    is_behind: bool,
    /// The next frame is a whole one.
    is_whole: bool,
}

impl Surface {
    /// All props of a `buffer` with what is new, to be sent with `+`. `None` if there is nothing new, or if the
    /// compositor has to read what it has first.
    pub fn show(&mut self, picture: &Picture) -> Option<Vec<Prop>> {
        let mut pixels = picture.lock();
        pixels.is_told = false;
        if pixels.size != self.size {
            self.size = pixels.size;
            let old = std::mem::take(&mut self.pieces);
            self.old
                .extend(old.into_iter().filter(|p| p.frame > self.released));
            self.damage.clear();
            self.is_whole = true;
        }
        for new in std::mem::take(&mut pixels.damage) {
            add(&mut self.damage, new);
            self.pieces.iter_mut().for_each(|p| add(&mut p.damage, new));
        }
        self.is_behind = false;
        if self.damage.is_empty() || self.size.0 == 0 || self.size.1 == 0 {
            return None;
        }
        let Some(at) = self.free() else {
            self.is_behind = true;
            return None;
        };
        self.frame += 1;
        let piece = &mut self.pieces[at];
        for part in std::mem::take(&mut piece.damage) {
            pixels.copy_to(part, &mut piece.map);
        }
        piece.frame = self.frame;
        let mut props = vec![
            piece.shared.prop(),
            Prop::val("width", self.size.0.to_string()),
            Prop::val("height", self.size.1.to_string()),
            Prop::val("stride", (self.size.0 * 4).to_string()),
            Prop::val("format", "xrgb8888"),
            Prop::val("frame", self.frame.to_string()),
        ];
        let damage = std::mem::take(&mut self.damage);
        if !std::mem::take(&mut self.is_whole) {
            let parts = damage
                .iter()
                .map(|r| format!("{} {} {} {}", r.x, r.y, r.width, r.height));
            props.push(Prop::val("damage", parts.collect::<Vec<_>>().join(" ")));
        }
        Some(props)
    }

    /// A piece that nobody reads, and that isn't what is shown now
    fn free(&mut self) -> Option<usize> {
        let is_free =
            |p: &Piece| p.frame <= self.released && (p.frame == 0 || p.frame < self.frame);
        let found = self.pieces.iter().position(is_free);
        if found.is_some() || self.pieces.len() >= MOST {
            return found;
        }
        match Piece::new(self.size) {
            Ok(piece) => self.pieces.push(piece),
            Err(e) => {
                tracing::error!("no memory for the picture: {e}");
                return None;
            }
        }
        Some(self.pieces.len() - 1)
    }

    /// The compositor has read all up to a frame, as `.release` says. Returns whether `show` has something now.
    pub fn released(&mut self, frame: u64) -> bool {
        self.released = self.released.max(frame.min(self.frame));
        let released = self.released;
        self.old.retain(|p| p.frame > released);
        self.is_behind
    }

    /// The `buffer` was removed, so the next one has to have everything.
    pub fn start_over(&mut self) {
        let whole = Rect::new(0, 0, self.size.0, self.size.1);
        add(&mut self.damage, whole);
        self.is_whole = true;
        // Nobody says any more that it was read.
        self.released = self.frame;
        self.old.clear();
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        let pieces = (
            std::mem::take(&mut self.pieces),
            std::mem::take(&mut self.old),
        );
        if pieces.0.is_empty() && pieces.1.is_empty() {
            return;
        }
        std::thread::spawn(move || {
            std::thread::sleep(GRACE);
            drop(pieces);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
        props.iter().find_map(|p| match p {
            Prop::Value { key, value } if key == name => Some(&**value),
            _ => None,
        })
    }

    #[test]
    fn only_what_is_new() {
        let picture = Picture::default();
        let mut surface = Surface::default();
        assert!(surface.show(&picture).is_none());
        picture.lock().resize((8, 4));
        let first = surface.show(&picture).unwrap();
        assert_eq!(
            (get(&first, "frame"), get(&first, "damage")),
            (Some("1"), None)
        );
        assert!(surface.show(&picture).is_none(), "nothing is new");

        let part = Rect::new(2, 1, 2, 1);
        let change = |color: u8| {
            let mut pixels = picture.lock();
            pixels.put(part, &[color; 8]);
            add(&mut pixels.damage, part);
        };
        change(1);
        let second = surface.show(&picture).unwrap();
        assert_eq!(get(&second, "damage"), Some("2 1 2 1"));
        assert_ne!(first[0], second[0], "the first one is still read");
        change(2);
        assert!(surface.show(&picture).is_some());
        // Nothing was read, so there is no memory for another one.
        change(3);
        assert!(surface.show(&picture).is_none());
        assert!(surface.released(2));
        let fourth = surface.show(&picture).unwrap();
        assert_eq!(fourth[0], first[0]);
        assert_eq!(get(&fourth, "damage"), Some("2 1 2 1"));
        // It has everything, also what it has missed.
        let piece = surface.pieces.iter().find(|p| p.frame == 4).unwrap();
        assert_eq!(piece.map[(8 + 2) * 4], 3);

        picture.lock().resize((2, 2));
        let other = surface.show(&picture).unwrap();
        assert_eq!(
            (get(&other, "width"), get(&other, "damage")),
            (Some("2"), None)
        );
        assert_eq!(surface.old.len(), 2);
        surface.released(5);
        assert!(surface.old.is_empty());
    }
}
