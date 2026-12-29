//! Makes frames from the pictures of a screen, or of a window.
//!
//! A video can cover some of the tiles, see `begin_video`. What the other side shows there isn't known exactly, so nothing may
//! come from there until it was sent as a whole again.

use std::io::Write as _;

use flate2::Compression;
use flate2::write::DeflateEncoder;

use crate::bytes::{Put, Reader};
use crate::cache::{Cache, hash};
use crate::exact::{self, cleaned};
use crate::moves::{self, Rows, Tiles};
use crate::{Area, Grid, TILE, cut_out, is_newer, is_possible, lossy, put_into};

/// So many milliseconds after a tile has changed last, it is sent exactly.
const STILL: u64 = 350;

/// The first byte of a tile. The others are in `exact.rs`.
pub(crate) const CACHED: u8 = 1;
pub(crate) const LOSSY: u8 = 4;
pub(crate) const PART: u8 = 5;

/// How many changes of each tile are remembered
const TIMES: usize = 5;

/// If a tile has changed [`TIMES`] times in so many milliseconds, it may be a part of a video. An app on a slow connection
/// doesn't draw more often than this.
const OFTEN: u64 = 1500;

/// The number before the first one
pub(crate) const NONE: u32 = u32::MAX;

#[derive(Debug, Clone, Copy)]
struct Tile {
    /// `seen` isn't what is on the screen here.
    is_new: bool,
    /// `sent` isn't what is in `seen` here.
    is_lossy: bool,
    /// `sent` isn't what the other side has.
    is_unknown: bool,
    /// The video shows it.
    is_carried: bool,
    /// It was like a photo when it was sent last.
    is_natural: bool,
    changed: u64,
    /// The last times that it has changed, the newest one first
    times: [u64; TIMES],
    /// The frame that has changed it last
    sent_in: u32,
}

impl Default for Tile {
    fn default() -> Self {
        Self {
            is_new: false,
            is_lossy: false,
            is_unknown: false,
            is_carried: false,
            is_natural: false,
            changed: 0,
            times: [0; TIMES],
            sent_in: NONE,
        }
    }
}

impl Tile {
    fn change(&mut self, now: u64) {
        self.is_new = true;
        self.changed = now;
        // Several areas of one picture count once.
        if self.times[0] != now {
            self.times.rotate_right(1);
            self.times[0] = now;
        }
    }

    /// Changes in a second, if it changes often right now
    fn is_busy(&self, now: u64) -> Option<f64> {
        let oldest = self.times[TIMES - 1];
        let is_busy = oldest > 0 && oldest + OFTEN >= now;
        let span = self.times[0].saturating_sub(oldest).max(1);
        is_busy.then_some((TIMES - 1) as f64 * 1000.0 / span as f64)
    }
}

/// Where a video could be
#[derive(Debug, Clone, PartialEq)]
pub struct Busy {
    /// For each tile whether it is like a photo, and changes all the time
    pub tiles: Vec<bool>,
    pub columns: usize,
    /// About how many bytes a second these need without a video
    pub needs: f64,
    /// How many pictures there are in a second
    pub rate: f64,
}

/// A picture for the video
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// From the same row of numbers as the frames
    pub number: u32,
    /// The last frame before it. The other side has to have that before it shows this.
    pub after: u32,
    /// Which tiles of the video it is for, row by row, a bit for each. Others have something else on top.
    pub mask: Vec<u8>,
    /// Blue, green, red and nothing. Both sides are even, so the last row and column can be there twice.
    pub pixels: Vec<u8>,
}

/// So many bytes a mask has
pub(crate) fn mask_length(grid_tiles: usize) -> usize {
    grid_tiles.div_ceil(8)
}

/// Videos need even sides.
pub fn even(side: usize) -> usize {
    side.next_multiple_of(2)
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
    /// The number of the last frame, without pictures of videos
    last: u32,
    /// How many bytes become one when they are compressed
    ratio: f64,
    has_alpha: bool,
    /// The other side doesn't know yet that it has everything, so there is another frame, even if nothing is in it.
    is_partial: bool,
    /// Where the video is
    video: Option<Area>,
    /// Where to go on, so that each tile has its turn if there is never enough space for all
    turn: usize,
    /// About how many bytes a lossy tile needs
    lossy_bytes: f64,
}

/// What became of one tile
struct Done {
    index: usize,
    data: Vec<u8>,
    pixels: Vec<u32>,
    /// What the other side gets, if it isn't exact
    result: Option<Vec<u32>>,
}

impl Encoder {
    /// `None` if a picture can't be that large. All is black at first, for both sides, or transparent with
    /// [`Encoder::set_alpha`].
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
            last: NONE,
            ratio: 2.0,
            has_alpha: false,
            is_partial: true,
            video: None,
            turn: 0,
            lossy_bytes: 1500.0,
        })
    }

    /// Whether the fourth byte of each pixel says how opaque it is, with colors that are multiplied with that. Otherwise, it
    /// means nothing. This has to be said before anything is drawn, and to the [`Decoder`](crate::decoder::Decoder), too.
    pub fn set_alpha(&mut self, has_alpha: bool) {
        self.has_alpha = has_alpha;
        let nothing = exact::nothing(has_alpha);
        self.screen.fill(nothing);
        self.seen.fill(nothing);
        self.sent.fill(nothing);
    }

    pub fn size(&self) -> (usize, usize) {
        (self.grid.width, self.grid.height)
    }

    /// For someone else, who has nothing yet
    pub fn start_over(&mut self) {
        self.end_video();
        let nothing = exact::nothing(self.has_alpha);
        self.seen.fill(nothing);
        self.sent.fill(nothing);
        self.cache = Cache::default();
        self.last = NONE;
        self.is_partial = true;
        for tile in &mut self.tiles {
            tile.is_new = true;
            tile.is_lossy = false;
            tile.is_unknown = false;
            tile.sent_in = NONE;
        }
    }

    /// The connection was lost, and `last` is the last frame that the other side has. What was sent after it is sent again.
    /// Returns `false` if that can't be, and all has to begin anew, with a new decoder.
    pub fn resume(&mut self, last: u32) -> bool {
        if last == NONE || self.last == NONE || is_newer(last, self.last) {
            self.start_over();
            return false;
        }
        self.end_video();
        self.cache = Cache::default();
        self.last = last;
        self.is_partial = true;
        for tile in &mut self.tiles {
            if tile.sent_in != NONE && is_newer(tile.sent_in, last) {
                tile.is_new = true;
                tile.is_lossy = false;
                tile.is_unknown = true;
            }
        }
        true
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
        let has_alpha = self.has_alpha;
        while x < end {
            // As far as the tile goes
            let next = ((x / TILE + 1) * TILE).min(end);
            let Some(new) = row.get(x * 4..next * 4) else {
                return;
            };
            let mut is_new = false;
            let old = &mut self.screen[start + x..start + next];
            for (old, new) in old.iter_mut().zip(new.as_chunks::<4>().0) {
                let new = u32::from_le_bytes(*new);
                let new = match has_alpha {
                    // 0 is opaque.
                    true => new ^ 0xff00_0000,
                    false => cleaned(new),
                };
                is_new |= *old != new;
                *old = new;
            }
            if is_new {
                let tile = &mut self.tiles[y / TILE * self.grid.columns() + x / TILE];
                tile.change(now);
            }
            x = next;
        }
    }

    /// Whether there is something to send right now, except for what the video shows
    pub fn has_new(&self) -> bool {
        self.is_partial || self.has_new_tiles()
    }

    fn has_new_tiles(&self) -> bool {
        self.tiles.iter().any(|t| t.is_new && !t.is_carried)
    }

    /// Whether there is something that the video doesn't show yet
    pub fn has_new_picture(&self) -> bool {
        let Some(area) = self.video else { return false };
        self.grid.tiles(area).any(|i| self.tiles[i].is_new)
    }

    /// When photos that don't change any more can be sent exactly
    pub fn refines_at(&self) -> Option<u64> {
        let lossy = self.tiles.iter().filter(|t| t.is_lossy && !t.is_carried);
        lossy.map(|t| t.changed + STILL).min()
    }

    // -- Videos -------------------------------------------------------------------

    /// Which tiles a video would be good for
    pub fn busy(&self, now: u64) -> Busy {
        let (mut needs, mut most) = (0.0, 0.0_f64);
        let tiles = (0..self.tiles.len()).map(|index| {
            let Some(rate) = self.tiles[index].is_busy(now) else {
                return false;
            };
            let is_natural = self.tiles[index].is_carried || self.is_natural(index);
            if is_natural {
                needs += rate * self.lossy_bytes;
                most = most.max(rate);
            }
            is_natural
        });
        let tiles = tiles.collect();
        Busy {
            tiles,
            columns: self.grid.columns(),
            needs,
            rate: most,
        }
    }

    /// Photos that are transparent can't be in a video.
    fn is_natural(&self, index: usize) -> bool {
        let area = self.grid.area(index);
        let pixels = cut_out(&self.screen, self.grid.width, area);
        !exact::has_alpha(&pixels) && exact::is_natural(&pixels, area.width)
    }

    /// From now on, [`Encoder::picture`] shows what is like a photo there. Returns the pixels that these tiles have, or `None` if
    /// there is nothing. `tiles` counts tiles, not pixels.
    pub fn begin_video(&mut self, tiles: Area) -> Option<Area> {
        self.end_video();
        let area = Area::new(
            tiles.x.checked_mul(TILE)?,
            tiles.y.checked_mul(TILE)?,
            tiles.width.checked_mul(TILE)?,
            tiles.height.checked_mul(TILE)?,
        );
        let area = area.within(self.grid.width, self.grid.height);
        self.video = (!area.is_empty()).then_some(area);
        self.video
    }

    /// Its tiles are sent as they are. They stay as they are at the other side until then.
    pub fn end_video(&mut self) {
        let Some(area) = self.video.take() else {
            return;
        };
        for index in self.grid.tiles(area) {
            let tile = &mut self.tiles[index];
            if tile.is_carried {
                tile.is_carried = false;
                // If nothing is new there, it is only better than before, and comes exactly once it has been still.
                tile.is_lossy = !tile.is_new;
            }
        }
    }

    /// When something that the video shows has changed last
    pub fn video_changed(&self) -> Option<u64> {
        let all = self.grid.tiles(self.video?).map(|i| &self.tiles[i]);
        all.filter(|t| t.is_carried).map(|t| t.changed).max()
    }

    /// Which pixels the video has
    pub fn video(&self) -> Option<Area> {
        self.video
    }

    /// How much of its place the video fills, in percent
    pub fn video_share(&self) -> usize {
        let Some(area) = self.video else { return 0 };
        let all = self.grid.tiles(area).count();
        let carried = self.grid.tiles(area).filter(|i| self.tiles[*i].is_carried);
        carried.count() * 100 / all.max(1)
    }

    /// The next picture, if something is new there. All that isn't like a photo stays with the tiles.
    pub fn picture(&mut self) -> Option<Picture> {
        let area = self.video?;
        let mut mask = vec![0; mask_length(self.grid.tiles(area).count())];
        let mut is_new = false;
        for (i, index) in self.grid.tiles(area).enumerate() {
            if self.tiles[index].is_new {
                let is_natural = self.is_natural(index);
                let tile = &mut self.tiles[index];
                // Either way, nobody knows what is there now.
                tile.is_unknown |= is_natural || tile.is_carried;
                tile.is_carried = is_natural;
                tile.is_new = !is_natural;
                is_new |= is_natural;
            }
            if self.tiles[index].is_carried {
                mask[i / 8] |= 1 << (i % 8);
            }
        }
        if !is_new {
            return None;
        }
        let (width, height) = (even(area.width), even(area.height));
        let mut pixels = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            let start = (area.y + y.min(area.height - 1)) * self.grid.width + area.x;
            let row = &self.screen[start..start + area.width];
            pixels.extend(row.iter().flat_map(|p| p.to_le_bytes()));
            if width > area.width {
                pixels.extend_from_within(pixels.len() - 4..);
            }
        }
        let number = self.next;
        self.next = self.next.wrapping_add(1);
        Some(Picture {
            number,
            after: self.last,
            mask,
            pixels,
        })
    }

    // -- Frames -------------------------------------------------------------------

    /// The next frame, unless there is nothing to say
    pub fn next(&mut self, wanted: Wanted) -> Option<Vec<u8>> {
        let mut raw = Vec::new();
        let moves = self.find_moves();
        moves::write(&moves, &mut raw);
        let all = self.choose(wanted);
        if moves.is_empty() && all.is_empty() && !self.is_partial {
            return None;
        }
        let most = (wanted.bytes as f64 * self.ratio) as usize;
        let most = most.clamp(4096, self.grid.most_bytes() / 2);
        let threads = threads();
        let mut chosen: Vec<Done> = Vec::new();
        let (mut bytes, mut at) = (raw.len(), 0);
        while at < all.len() && (chosen.is_empty() || bytes < most) {
            // Not too many at once, as the rest may have to wait
            let average = (self.lossy_bytes * self.ratio).max(500.0);
            let likely = (most.saturating_sub(bytes) as f64 / average) as usize;
            let count = likely.clamp(1, threads * 8).min(all.len() - at);
            for done in self.draw(&all[at..at + count], wanted, threads) {
                if !chosen.is_empty() && bytes >= most {
                    break;
                }
                bytes += done.data.len() + 1;
                self.turn = done.index + 1;
                chosen.push(done);
            }
            at += count;
        }
        chosen.sort_by_key(|d| d.index);
        let number = self.next;
        self.next = self.next.wrapping_add(1);
        self.last = number;
        for one in &moves {
            for index in self.grid.tiles(one.to) {
                self.tiles[index].sent_in = number;
            }
        }
        let mut last: Option<usize> = None;
        // Tiles in the frame only refer to what was there before all of it.
        let mut kept = Vec::new();
        for done in chosen {
            let skipped = last.map_or(done.index, |last| done.index - last - 1);
            last = Some(done.index);
            raw.put_small(skipped as u32);
            raw.put(&done.data);
            kept.extend(self.add(done, number));
        }
        for tile in kept {
            self.cache.add(hash(&tile), &tile);
        }
        self.is_partial = self.has_new_tiles();
        Some(self.pack(number, &raw))
    }

    fn pack(&mut self, number: u32, raw: &[u8]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(raw.len() / 2 + 16);
        frame.put_u32(number);
        frame.put_u32(raw.len() as u32);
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
        let all = &self.tiles;
        let tiles = Tiles {
            is_new: |i: usize| all[i].is_new && !all[i].is_carried,
            is_known: |i: usize| !all[i].is_unknown,
            is_free: |i: usize| !all[i].is_carried,
        };
        let moves = moves::find(rows(&self.seen), rows(&self.screen), self.grid, tiles);
        moves::apply(&mut self.seen, self.grid, &moves);
        moves::apply(&mut self.sent, self.grid, &moves);
        for one in &moves {
            for index in self.grid.tiles(one.to) {
                // What was moved there may have been a photo.
                self.tiles[index].is_new = true;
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

    /// Which tiles to send now, in the order in which they matter: photos come after everything else, and those that only get
    /// better if there is nothing else at all.
    fn choose(&mut self, wanted: Wanted) -> Vec<usize> {
        let mut all = Vec::new();
        for index in 0..self.tiles.len() {
            let tile = self.tiles[index];
            if !tile.is_new || tile.is_carried {
                continue;
            }
            let area = self.grid.area(index);
            if !tile.is_unknown && self.is_same(&self.seen, &self.screen, area) {
                // It has changed back, or has moved there.
                let is_lossy = !self.is_same(&self.sent, &self.screen, area);
                self.tiles[index].is_new = false;
                self.tiles[index].is_lossy = is_lossy;
            } else {
                all.push(index);
            }
        }
        if all.is_empty() {
            let is_still =
                |t: &Tile| t.is_lossy && !t.is_carried && t.changed + STILL <= wanted.now;
            let still = (0..self.tiles.len()).filter(|i| is_still(&self.tiles[*i]));
            all.extend(still);
        }
        all.sort_by_key(|i| (self.tiles[*i].is_natural, *i < self.turn, *i));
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
        } else if let Some(part) = Some(area)
            // The rest has to be exact already.
            .filter(|_| !tile.is_unknown && self.is_same(&self.seen, &self.sent, area))
            .and_then(|area| self.changed_part(area))
        {
            data.put_u8(PART);
            for side in [part.x - area.x, part.y - area.y, part.width, part.height] {
                data.put_u8(side as u8);
            }
            exact::write(&cut_out(&self.screen, width, part), part.width, &mut data);
        } else if tile.is_new && wanted.coarseness > 0 && exact::is_natural(&pixels, area.width) {
            data.put_u8(LOSSY);
            let has_alpha = lossy::write_all(&pixels, area.width, wanted.coarseness, &mut data);
            if has_alpha {
                data[0] |= exact::ALPHA;
            }
            let mut reader = Reader::new(&data[1..]);
            let back = lossy::read_all(&mut reader, has_alpha, area.width, area.height);
            result = Some(back.expect("we have just written it"));
        } else {
            exact::write(&pixels, area.width, &mut data);
        }
        Done {
            index,
            data,
            pixels,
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

    /// Remember what the other side has once this is there. Returns what both keep in the cache.
    fn add(&mut self, done: Done, number: u32) -> Option<Vec<u32>> {
        let index = done.index;
        let area = self.grid.area(index);
        let width = self.grid.width;
        put_into(&mut self.seen, width, area, &done.pixels);
        let result = done.result.as_deref().unwrap_or(&done.pixels);
        put_into(&mut self.sent, width, area, result);
        let tile = &mut self.tiles[index];
        tile.is_new = false;
        tile.is_lossy = done.result.as_ref().is_some_and(|r| *r != done.pixels);
        tile.is_unknown = false;
        tile.sent_in = number;
        let kind = done.data[0];
        if !matches!(kind, CACHED | PART) {
            tile.is_natural = done.result.is_some();
        }
        if done.result.is_some() {
            let bytes = done.data.len() as f64 / self.ratio;
            self.lossy_bytes += (bytes - self.lossy_bytes) * 0.05;
        }
        is_kept(kind, area).then_some(done.pixels)
    }
}

fn is_whole(area: Area) -> bool {
    (area.width, area.height) == (TILE, TILE)
}

/// Whether both sides remember a tile that was sent like that
pub(crate) fn is_kept(kind: u8, area: Area) -> bool {
    is_whole(area) && matches!(kind & !exact::ALPHA, exact::PALETTE | exact::PREDICTED)
}

fn threads() -> usize {
    let count = std::thread::available_parallelism().map_or(1, usize::from);
    // Others need the computer, too.
    (count / 2).clamp(1, 6)
}
