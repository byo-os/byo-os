//! Makes pictures from frames. They can come from anyone, so there is nothing that one could send to make this panic, or need
//! more memory or time than a picture of this size takes.

use std::io::Read as _;

use flate2::read::DeflateDecoder;

use crate::bytes::{Broken, Reader};
use crate::cache::{Cache, hash};
use crate::encoder::{CACHED, LOSSY, NONE, PART, is_kept, mask_length};
use crate::{Area, Grid, TILE, exact, is_newer, is_possible, lossy, moves, put_into};

const LOSSY_ALPHA: u8 = LOSSY | exact::ALPHA;

pub struct Decoder {
    grid: Grid,
    pixels: Vec<u32>,
    cache: Cache,
    /// The number of what each tile shows. Pictures of a video come on their own way, and what is older than that is ignored.
    orders: Vec<u32>,
    /// The last frame
    applied: u32,
}

/// What a frame has changed
#[derive(Debug, PartialEq)]
pub struct Changed {
    /// To be said once it is shown
    pub number: u32,
    pub areas: Vec<Area>,
}

impl Decoder {
    pub fn new(width: usize, height: usize) -> Result<Self, Broken> {
        if !is_possible(width, height) {
            return Err(Broken("the screen is too large"));
        }
        let grid = Grid { width, height };
        Ok(Self {
            grid,
            pixels: vec![0; width * height],
            cache: Cache::default(),
            orders: vec![NONE; grid.count()],
            applied: NONE,
        })
    }

    /// All is transparent at first instead of black, as [`Encoder::set_alpha`](crate::encoder::Encoder::set_alpha) says. This
    /// has to be said before the first frame.
    pub fn set_alpha(&mut self, has_alpha: bool) {
        self.pixels.fill(exact::nothing(has_alpha));
    }

    /// There is a new connection. Returns what [`Encoder::resume`](crate::encoder::Encoder::resume) needs.
    pub fn resume(&mut self) -> u32 {
        self.cache = Cache::default();
        self.applied
    }

    pub fn size(&self) -> (usize, usize) {
        (self.grid.width, self.grid.height)
    }

    /// Red, green and blue of each, in the lower 24 bits. The upper 8 are how transparent it is, so 0 is opaque.
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// After an error, nothing that comes later makes sense, so the other side has to begin anew.
    pub fn decode(&mut self, frame: &[u8]) -> Result<Changed, Broken> {
        let mut head = Reader::new(frame);
        let number = head.u32()?;
        let length = head.u32()? as usize;
        if length > self.grid.most_bytes() {
            return Err(Broken("the frame is too large"));
        }
        let mut raw = Vec::new();
        let unpacked = DeflateDecoder::new(head.rest())
            .take(length as u64)
            .read_to_end(&mut raw);
        if unpacked.is_err() || raw.len() != length {
            return Err(Broken("the frame can't be unpacked"));
        }
        let mut reader = Reader::new(&raw);
        let moves = moves::read(&mut reader, self.grid)?;
        moves::apply(&mut self.pixels, self.grid, &moves);
        let mut areas: Vec<Area> = moves.iter().map(|m| m.to).collect();
        for index in areas.iter().flat_map(|a| self.grid.tiles(*a)) {
            self.orders[index] = number;
        }
        let mut kept = Vec::new();
        let mut next = 0_usize;
        while !reader.is_empty() {
            let index = next + reader.small()? as usize;
            if index >= self.grid.count() {
                return Err(Broken("there is no such tile"));
            }
            let (area, tile) = self.tile(&mut reader, self.grid.area(index))?;
            self.orders[index] = number;
            areas.push(area);
            kept.extend(tile);
            next = index + 1;
        }
        for tile in kept {
            self.cache.add(hash(&tile), &tile);
        }
        self.applied = number;
        Ok(Changed { number, areas })
    }

    /// Whether the frames that a picture builds on are there
    pub fn can_show(&self, after: u32) -> bool {
        after == NONE || self.applied != NONE && !is_newer(after, self.applied)
    }

    /// Whether a video can be there: whole tiles, up to the edges
    pub fn is_place(&self, area: Area) -> bool {
        let Grid { width, height } = self.grid;
        let ends = |end: usize, most: usize| end == most || end.is_multiple_of(TILE);
        !area.is_empty()
            && area.within(width, height) == area
            && area.x.is_multiple_of(TILE)
            && area.y.is_multiple_of(TILE)
            && ends(area.x + area.width, width)
            && ends(area.y + area.height, height)
    }

    /// A picture of a video, for the tiles in `mask` that don't have anything newer. `pixels` has rows of `stride` pixels.
    pub fn show(
        &mut self,
        number: u32,
        area: Area,
        mask: &[u8],
        (pixels, stride): (&[u32], usize),
    ) -> Result<Vec<Area>, Broken> {
        if !self.is_place(area) {
            return Err(Broken("the video isn't in the picture"));
        }
        let tiles: Vec<usize> = self.grid.tiles(area).collect();
        let is_enough = stride >= area.width && pixels.len() >= stride * area.height;
        if mask.len() != mask_length(tiles.len()) || !is_enough {
            return Err(Broken("the size of a picture"));
        }
        let mut areas = Vec::new();
        for (i, index) in tiles.into_iter().enumerate() {
            let is_shown = mask[i / 8] >> (i % 8) & 1 == 1;
            if !is_shown || !is_newer(number, self.orders[index]) {
                continue;
            }
            self.orders[index] = number;
            let tile = self.grid.area(index);
            for y in tile.y..tile.y + tile.height {
                let from = (y - area.y) * stride + tile.x - area.x;
                let to = y * self.grid.width + tile.x;
                self.pixels[to..to + tile.width].copy_from_slice(&pixels[from..from + tile.width]);
            }
            areas.push(tile);
        }
        Ok(areas)
    }

    /// Where something has changed, and what both sides keep of it
    fn tile(
        &mut self,
        reader: &mut Reader,
        area: Area,
    ) -> Result<(Area, Option<Vec<u32>>), Broken> {
        let width = self.grid.width;
        let kind = reader.u8()?;
        let (area, pixels) = match kind {
            CACHED => {
                let tile = self.cache.get(reader.u16()?.into());
                let tile = tile.filter(|t| t.len() == area.width * area.height);
                let tile = tile.ok_or(Broken("this tile was never sent"))?;
                put_into(&mut self.pixels, width, area, tile);
                return Ok((area, None));
            }
            LOSSY | LOSSY_ALPHA => {
                let has_alpha = kind == LOSSY_ALPHA;
                (
                    area,
                    lossy::read_all(reader, has_alpha, area.width, area.height)?,
                )
            }
            PART => {
                let mut side = || reader.u8().map(usize::from);
                let part = Area::new(side()?, side()?, side()?, side()?);
                if part.is_empty() || part.within(area.width, area.height) != part {
                    return Err(Broken("the part isn't in its tile"));
                }
                let kind = reader.u8()?;
                let pixels = exact::read(kind, reader, part.width, part.height)?;
                let part = Area {
                    x: area.x + part.x,
                    y: area.y + part.y,
                    ..part
                };
                (part, pixels)
            }
            kind => (area, exact::read(kind, reader, area.width, area.height)?),
        };
        put_into(&mut self.pixels, width, area, &pixels);
        Ok((area, is_kept(kind, area).then_some(pixels)))
    }
}
