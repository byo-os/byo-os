//! Makes pictures from frames. They can come from anyone, so there is nothing that one could send to make this panic, or need
//! more memory or time than a picture of this size takes.

use std::io::Read as _;

use flate2::read::DeflateDecoder;

use crate::bytes::{Broken, Reader};
use crate::cache::{Cache, hash};
use crate::encoder::{CACHED, LOSSY, PART, is_kept};
use crate::{Area, Grid, exact, is_possible, lossy, moves, put_into};

pub struct Decoder {
    grid: Grid,
    pixels: Vec<u32>,
    cache: Cache,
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
        Ok(Self {
            grid: Grid { width, height },
            pixels: vec![0; width * height],
            cache: Cache::default(),
        })
    }

    pub fn size(&self) -> (usize, usize) {
        (self.grid.width, self.grid.height)
    }

    /// Red, green and blue of each, in the lower 24 bits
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
        let mut areas = Vec::new();
        for one in moves::read(&mut reader, self.grid)? {
            moves::apply(&mut self.pixels, self.grid.width, &one);
            areas.push(one.to);
        }
        let mut next = 0_usize;
        while !reader.is_empty() {
            let index = next + reader.small()? as usize;
            if index >= self.grid.count() {
                return Err(Broken("there is no such tile"));
            }
            areas.push(self.tile(&mut reader, self.grid.area(index))?);
            next = index + 1;
        }
        Ok(Changed { number, areas })
    }

    fn tile(&mut self, reader: &mut Reader, area: Area) -> Result<Area, Broken> {
        let width = self.grid.width;
        let kind = reader.u8()?;
        let (area, pixels) = match kind {
            CACHED => {
                let tile = self.cache.get(reader.u16()?.into());
                let tile = tile.filter(|t| t.len() == area.width * area.height);
                let tile = tile.ok_or(Broken("this tile was never sent"))?;
                put_into(&mut self.pixels, width, area, tile);
                return Ok(area);
            }
            LOSSY => (area, lossy::read(reader, area.width, area.height)?),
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
        if is_kept(kind, area) {
            self.cache.add(hash(&pixels), &pixels);
        }
        Ok(area)
    }
}
