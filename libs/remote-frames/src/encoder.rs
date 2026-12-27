//! Makes frames from the pictures of a screen.

use std::io::Write as _;

use flate2::Compression;
use flate2::write::DeflateEncoder;

use crate::bytes::Put;
use crate::cache::{Cache, hash};
use crate::exact::{self, cleaned};
use crate::moves::{self, Rows};
use crate::{Area, Grid, TILE, cut_out, is_possible, lossy, put_into};

/// So many milliseconds after a tile has changed last, it is sent exactly.
const STILL: u64 = 350;

/// The first byte of a tile. The others are in `exact.rs`.
pub(crate) const CACHED: u8 = 1;
pub(crate) const LOSSY: u8 = 4;
pub(crate) const PART: u8 = 5;

#[derive(Debug, Clone, Copy, Default)]
struct Tile {
    /// `seen` isn't what is on the screen here.
    is_new: bool,
    /// `sent` isn't what is in `seen` here.
    is_lossy: bool,
    changed: u64,
}

/// What a frame may have
#[derive(Debug, Clone, Copy)]
pub struct Wanted {
    /// For photos, from [`lossy::FINEST`] on. 0 is only for exact ones.
    pub coarseness: u8,
    /// About how many bytes it can have
    pub bytes: usize,
    /// In milliseconds
    pub now: u64,
}

pub struct Encoder {
    grid: Grid,
    /// What is on the screen
    screen: Vec<u32>,
    /// The same, as it was when each part of it was sent
    seen: Vec<u32>,
    /// What the other side has
    sent: Vec<u32>,
    tiles: Vec<Tile>,
    cache: Cache,
    next: u32,
    /// How many bytes become one when they are compressed
    ratio: f64,
}

/// What became of one tile
struct Done {
    index: usize,
    data: Vec<u8>,
    /// What the other side gets, if it isn't exact
    result: Option<Vec<u32>>,
}

impl Encoder {
    /// `None` if a picture can't be that large. All is black at first, for both sides.
    pub fn new(width: usize, height: usize) -> Option<Self> {
        let grid = Grid { width, height };
        is_possible(width, height).then(|| Self {
            grid,
            screen: vec![0; width * height],
            seen: vec![0; width * height],
            sent: vec![0; width * height],
            tiles: vec![Tile::default(); grid.count()],
            cache: Cache::default(),
            next: 0,
            ratio: 2.0,
        })
    }

    pub fn size(&self) -> (usize, usize) {
        (self.grid.width, self.grid.height)
    }

    /// For someone else, who has nothing yet
    pub fn start_over(&mut self) {
        self.seen.fill(0);
        self.sent.fill(0);
        self.cache = Cache::default();
        for tile in &mut self.tiles {
            tile.is_new = true;
            tile.is_lossy = false;
        }
    }

    /// Something was drawn in these places. `pixels` is all of the screen: blue, green, red and something else for each, and
    /// `stride` bytes from one row to the next.
    pub fn update(&mut self, pixels: &[u8], stride: usize, areas: &[Area], now: u64) {
        let Grid { width, height } = self.grid;
        for area in areas {
            let area = area.within(width, height);
            for y in area.y..area.y + area.height {
                let row = pixels.get(y * stride..).unwrap_or_default();
                self.update_row(row, y, (area.x, area.x + area.width), now);
            }
        }
    }

    fn update_row(&mut self, row: &[u8], y: usize, (mut x, end): (usize, usize), now: u64) {
        let start = y * self.grid.width;
        while x < end {
            // As far as the tile goes
            let next = ((x / TILE + 1) * TILE).min(end);
            let Some(new) = row.get(x * 4..next * 4) else {
                return;
            };
            let mut is_new = false;
            let old = &mut self.screen[start + x..start + next];
            for (old, new) in old.iter_mut().zip(new.as_chunks::<4>().0) {
                let new = cleaned(u32::from_le_bytes(*new));
                is_new |= *old != new;
                *old = new;
            }
            if is_new {
                let tile = &mut self.tiles[y / TILE * self.grid.columns() + x / TILE];
                tile.is_new = true;
                tile.changed = now;
            }
            x = next;
        }
    }

    /// Whether there is something to send right now
    pub fn has_new(&self) -> bool {
        self.tiles.iter().any(|t| t.is_new)
    }

    /// When photos that don't change any more can be sent exactly
    pub fn refines_at(&self) -> Option<u64> {
        let lossy = self.tiles.iter().filter(|t| t.is_lossy);
        lossy.map(|t| t.changed + STILL).min()
    }

    /// The next frame, unless there is nothing to say
    pub fn next(&mut self, wanted: Wanted) -> Option<Vec<u8>> {
        let mut raw = Vec::new();
        let moves = self.find_moves();
        moves::write(&moves, &mut raw);
        let nothing = moves.is_empty();
        let start = raw.len();
        let all = self.choose(wanted);
        let most = (wanted.bytes as f64 * self.ratio) as usize;
        let most = most.clamp(8192, self.grid.most_bytes() / 2);
        // What was written last
        let mut last = None;
        let threads = threads();
        // Not too many at once, as the rest may have to wait
        for some in all.chunks(threads * 8) {
            if raw.len() > most {
                break;
            }
            for (index, tile) in some.iter().zip(self.draw(some, wanted, threads)) {
                self.add(*index, tile, &mut last, &mut raw);
            }
        }
        if nothing && raw.len() == start {
            return None;
        }
        Some(self.pack(&raw))
    }

    fn pack(&mut self, raw: &[u8]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(raw.len() / 2 + 16);
        frame.put_u32(self.next);
        frame.put_u32(raw.len() as u32);
        self.next = self.next.wrapping_add(1);
        let mut packer = DeflateEncoder::new(frame, Compression::fast());
        let result = packer.write_all(raw).and_then(|()| packer.finish());
        let frame = result.expect("writing to memory works");
        if raw.len() > 4096 {
            let ratio = raw.len() as f64 / frame.len() as f64;
            self.ratio = (self.ratio * 0.75 + ratio * 0.25).clamp(1.0, 20.0);
        }
        frame
    }

    fn find_moves(&mut self) -> Vec<moves::Move> {
        let width = self.grid.width;
        let rows = |pixels| Rows { pixels, width };
        let is_new = |index: usize| self.tiles[index].is_new;
        let moves = moves::find(rows(&self.seen), rows(&self.screen), self.grid, is_new);
        for one in &moves {
            moves::apply(&mut self.seen, width, one);
            moves::apply(&mut self.sent, width, one);
            let to = one.to;
            for row in to.y / TILE..(to.y + to.height).div_ceil(TILE) {
                for column in to.x / TILE..(to.x + to.width).div_ceil(TILE) {
                    // What was moved there may have been a photo.
                    self.tiles[row * self.grid.columns() + column].is_new = true;
                }
            }
        }
        moves
    }

    fn is_same(&self, a: &[u32], b: &[u32], area: Area) -> bool {
        (area.y..area.y + area.height).all(|y| {
            let start = y * self.grid.width + area.x;
            a[start..start + area.width] == b[start..start + area.width]
        })
    }

    /// Which tiles to send now, from the top. Those that only get better come if there is nothing else.
    fn choose(&mut self, wanted: Wanted) -> Vec<usize> {
        let mut all = Vec::new();
        for index in 0..self.tiles.len() {
            if !self.tiles[index].is_new {
                continue;
            }
            let area = self.grid.area(index);
            if self.is_same(&self.seen, &self.screen, area) {
                // It has changed back, or has moved there.
                let is_lossy = !self.is_same(&self.sent, &self.screen, area);
                self.tiles[index].is_new = false;
                self.tiles[index].is_lossy = is_lossy;
            } else {
                all.push(index);
            }
        }
        if all.is_empty() {
            let is_still = |t: &Tile| t.is_lossy && t.changed + STILL <= wanted.now;
            let still = (0..self.tiles.len()).filter(|i| is_still(&self.tiles[*i]));
            all.extend(still);
        }
        all
    }

    /// What to send for each of these, with several threads if there are many. Those that the other side has already come from
    /// the cache instead.
    fn draw(&self, tiles: &[usize], wanted: Wanted, threads: usize) -> Vec<Done> {
        let share = tiles.len().div_ceil(threads).max(8);
        let draw = |tiles: &[usize]| -> Vec<Done> {
            tiles.iter().map(|i| self.draw_tile(*i, wanted)).collect()
        };
        if share >= tiles.len() {
            return draw(tiles);
        }
        std::thread::scope(|scope| {
            let parts = tiles.chunks(share);
            let parts: Vec<_> = parts.map(|part| scope.spawn(move || draw(part))).collect();
            let parts = parts.into_iter();
            parts
                .flat_map(|part| part.join().expect("drawing doesn't panic"))
                .collect()
        })
    }

    fn draw_tile(&self, index: usize, wanted: Wanted) -> Done {
        let width = self.grid.width;
        let (tile, area) = (self.tiles[index], self.grid.area(index));
        let pixels = cut_out(&self.screen, width, area);
        let mut data = Vec::new();
        let mut result = None;
        if let Some(slot) = is_whole(area)
            .then(|| self.cache.find(hash(&pixels), &pixels))
            .flatten()
        {
            data.put_u8(CACHED);
            data.put_u16(slot as u16);
        } else if let Some(part) = self
            .changed_part(area)
            // The rest has to be exact already.
            .filter(|_| self.is_same(&self.seen, &self.sent, area))
        {
            data.put_u8(PART);
            for side in [part.x - area.x, part.y - area.y, part.width, part.height] {
                data.put_u8(side as u8);
            }
            exact::write(&cut_out(&self.screen, width, part), part.width, &mut data);
        } else if tile.is_new && wanted.coarseness > 0 && exact::is_natural(&pixels, area.width) {
            data.put_u8(LOSSY);
            lossy::write(&pixels, area.width, wanted.coarseness, &mut data);
            let mut reader = crate::bytes::Reader::new(&data[1..]);
            let back = lossy::read(&mut reader, area.width, area.height);
            result = Some(back.expect("we have just written it"));
        } else {
            exact::write(&pixels, area.width, &mut data);
        }
        Done {
            index,
            data,
            result,
        }
    }

    /// Where something has changed in a tile, if that is only a small part of it
    fn changed_part(&self, area: Area) -> Option<Area> {
        let (mut left, mut right) = (area.width, 0);
        let (mut top, mut bottom) = (area.height, 0);
        for y in 0..area.height {
            let start = (area.y + y) * self.grid.width + area.x;
            let new = &self.screen[start..start + area.width];
            let old = &self.seen[start..start + area.width];
            let is_other = |x: &usize| new[*x] != old[*x];
            let Some(first) = (0..area.width).find(is_other) else {
                continue;
            };
            let last = (0..area.width).rev().find(is_other).unwrap_or(first);
            left = left.min(first);
            right = right.max(last + 1);
            top = top.min(y);
            bottom = y + 1;
        }
        let part = Area::new(
            area.x + left.min(right),
            area.y + top.min(bottom),
            right.saturating_sub(left),
            bottom.saturating_sub(top),
        );
        let is_small = part.width * part.height * 2 <= area.width * area.height;
        (is_small && !part.is_empty()).then_some(part)
    }

    /// Write it into the frame, and remember what the other side has then.
    fn add(&mut self, index: usize, done: Done, last: &mut Option<usize>, raw: &mut Vec<u8>) {
        debug_assert_eq!(index, done.index);
        let area = self.grid.area(index);
        let skipped = last.map_or(index, |last| index - last - 1);
        *last = Some(index);
        raw.put_small(skipped as u32);
        raw.put(&done.data);
        let width = self.grid.width;
        let pixels = cut_out(&self.screen, width, area);
        put_into(&mut self.seen, width, area, &pixels);
        let result = done.result.as_deref().unwrap_or(&pixels);
        put_into(&mut self.sent, width, area, result);
        let tile = &mut self.tiles[index];
        tile.is_new = false;
        tile.is_lossy = done.result.as_ref().is_some_and(|r| *r != pixels);
        if is_kept(done.data[0], area) {
            self.cache.add(hash(&pixels), &pixels);
        }
    }
}

fn is_whole(area: Area) -> bool {
    (area.width, area.height) == (TILE, TILE)
}

/// Whether both sides remember a tile that was sent like that
pub(crate) fn is_kept(kind: u8, area: Area) -> bool {
    is_whole(area) && matches!(kind, exact::PALETTE | exact::PREDICTED)
}

fn threads() -> usize {
    let count = std::thread::available_parallelism().map_or(1, usize::from);
    // Others need the computer, too.
    (count / 2).clamp(1, 6)
}
