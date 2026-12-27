//! The picture of the other side, and which parts of it are new.

use std::sync::{Arc, Mutex, MutexGuard};

use byo::Prop;
use byo::memory::Shared;
use memmap2::MmapOptions;

/// More parts than this are made one.
const MOST_PARTS: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub(crate) fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub(crate) fn fits(self, (width, height): (u32, u32)) -> bool {
        self.x + self.width <= width && self.y + self.height <= height
    }

    fn has(self, other: Self) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.x + other.width <= self.x + self.width
            && other.y + other.height <= self.y + self.height
    }

    /// What has both in it
    fn with(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let right = (self.x + self.width).max(other.x + other.width);
        let bottom = (self.y + self.height).max(other.y + other.height);
        Self::new(x, y, right - x, bottom - y)
    }
}

/// Add a part to others, without letting them become many.
pub(crate) fn add(parts: &mut Vec<Rect>, new: Rect) {
    if new.is_empty() || parts.iter().any(|p| p.has(new)) {
        return;
    }
    parts.retain(|p| !new.has(*p));
    parts.push(new);
    if parts.len() > MOST_PARTS {
        let all = parts.iter().copied().reduce(Rect::with);
        *parts = all.into_iter().collect();
    }
}

/// Pixels with 4 bytes: blue, green, red, and one that means nothing
#[derive(Default)]
pub(crate) struct Pixels {
    pub size: (u32, u32),
    pub bytes: Vec<u8>,
    /// What is new since someone has looked
    pub damage: Vec<Rect>,
    /// Someone was told, and hasn't looked yet.
    pub is_told: bool,
}

impl Pixels {
    pub fn resize(&mut self, size: (u32, u32)) {
        self.size = size;
        self.bytes.clear();
        self.bytes.resize(size.0 as usize * size.1 as usize * 4, 0);
        self.damage.clear();
        // Black is a picture, too, until there is another one.
        add(&mut self.damage, Rect::new(0, 0, size.0, size.1));
    }

    /// The bytes of a part of a row
    fn row(&self, x: u32, y: u32, width: u32) -> std::ops::Range<usize> {
        let start = (y as usize * self.size.0 as usize + x as usize) * 4;
        start..start + width as usize * 4
    }

    /// Put whole rows into a part, which has to fit. `rows` are without gaps.
    pub fn put(&mut self, part: Rect, rows: &[u8]) {
        if part.is_empty() {
            return;
        }
        let stride = part.width as usize * 4;
        for (i, row) in rows
            .chunks_exact(stride)
            .take(part.height as usize)
            .enumerate()
        {
            let to = self.row(part.x, part.y + i as u32, part.width);
            self.bytes[to].copy_from_slice(row);
        }
    }

    /// What is at `x` and `y` is at another place as well now. The two can overlap.
    pub fn copy(&mut self, (x, y): (u32, u32), to: Rect) {
        let mut rows: Vec<u32> = (0..to.height).collect();
        if to.y > y {
            rows.reverse();
        }
        for i in rows {
            let from = self.row(x, y + i, to.width);
            let to = self.row(to.x, to.y + i, to.width).start;
            self.bytes.copy_within(from, to);
        }
    }

    /// Copy a part to other memory of the same size.
    pub fn copy_to(&self, part: Rect, to: &mut [u8]) {
        for y in part.y..part.y + part.height {
            let row = self.row(part.x, y, part.width);
            to[row.clone()].copy_from_slice(&self.bytes[row]);
        }
    }
}

/// What the thread that reads shares with whoever shows it
#[derive(Clone, Default)]
pub struct Picture(Arc<Mutex<Pixels>>);

impl Picture {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Pixels> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn size(&self) -> (u32, u32) {
        self.lock().size
    }

    /// All of it, without gaps, such as for a small picture of it
    pub fn copy(&self) -> ((u32, u32), Vec<u8>) {
        let pixels = self.lock();
        (pixels.size, pixels.bytes.clone())
    }
}

/// What the pointer looks like
#[derive(Clone, PartialEq, Default)]
pub struct Cursor {
    pub width: u32,
    pub height: u32,
    /// The pixel that points
    pub hot: (u32, u32),
    /// As in `argb8888`: blue, green, red and alpha, which the others are multiplied by
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "Cursor({}x{} at {:?})",
            self.width, self.height, self.hot
        )
    }
}

impl Cursor {
    /// There is nothing to see.
    pub fn is_hidden(&self) -> bool {
        self.bytes.chunks_exact(4).all(|p| p[3] == 0)
    }

    /// The props of a `buffer` with it, for as long as the memory is kept, and what `cursor` has to be. `None` if it is
    /// larger than what the compositor takes.
    pub fn buffer(&self, id: &str, frame: u64) -> Option<(Shared, Vec<Prop>, String)> {
        if self.is_hidden() || self.width > 256 || self.height > 256 {
            return None;
        }
        let shared = Shared::new(self.bytes.len() as u64).ok()?;
        // SAFETY: Nobody else has the memory yet.
        let map = unsafe {
            MmapOptions::new()
                .len(self.bytes.len())
                .map_mut(shared.file())
        };
        map.ok()?.copy_from_slice(&self.bytes);
        let props = vec![
            shared.prop(),
            Prop::val("width", self.width.to_string()),
            Prop::val("height", self.height.to_string()),
            Prop::val("format", "argb8888"),
            Prop::val("frame", frame.to_string()),
        ];
        let (x, y) = self.hot;
        Some((shared, props, format!("$buf({id}) {x} {y}")))
    }
}
