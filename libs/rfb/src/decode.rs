//! Encodings of parts of the picture: how the data that comes for one becomes pixels.

use flate2::{Decompress, FlushDecompress, Status};

use crate::client::Problem;
use crate::picture::Rect;

/// The side of a tile of ZRLE
const TILE: usize = 64;

/// A stream of zlib that goes on for as long as the connection does
pub struct Inflater {
    stream: Decompress,
    out: Vec<u8>,
}

impl Default for Inflater {
    fn default() -> Self {
        Self {
            stream: Decompress::new(true),
            out: Vec::new(),
        }
    }
}

impl Inflater {
    /// What is in the next piece of it. It is an error if that is more than `limit`.
    pub fn inflate(&mut self, input: &[u8], limit: usize) -> Result<&[u8], Problem> {
        let broken = |_| Problem::Broken("damaged compressed data");
        self.out.clear();
        let mut at = 0;
        loop {
            self.out.reserve(32 * 1024);
            let (read, written) = (self.stream.total_in(), self.out.len());
            let rest = &input[at..];
            let status = self
                .stream
                .decompress_vec(rest, &mut self.out, FlushDecompress::Sync)
                .map_err(broken)?;
            let read = (self.stream.total_in() - read) as usize;
            at += read;
            if self.out.len() > limit {
                return Err(Problem::Broken("too much compressed data"));
            }
            let is_full = self.out.len() == self.out.capacity();
            let has_stopped = read == 0 && self.out.len() == written;
            if status == Status::StreamEnd || has_stopped || (at == input.len() && !is_full) {
                break;
            }
        }
        match at == input.len() {
            true => Ok(&self.out),
            false => Err(Problem::Broken("damaged compressed data")),
        }
    }
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], Problem> {
        let (first, rest) = self
            .0
            .split_at_checked(count)
            .ok_or(Problem::Broken("too little data for a picture"))?;
        self.0 = rest;
        Ok(first)
    }

    fn byte(&mut self) -> Result<u8, Problem> {
        Ok(self.take(1)?[0])
    }

    /// Only the three bytes with colors come.
    fn color(&mut self) -> Result<[u8; 4], Problem> {
        let color = self.take(3)?;
        Ok([color[0], color[1], color[2], 0])
    }

    /// How many pixels in a row have the same color
    fn run(&mut self) -> Result<usize, Problem> {
        let mut length = 1;
        loop {
            let more = self.byte()?;
            length += usize::from(more);
            if more < 255 {
                return Ok(length);
            }
        }
    }

    fn palette(&mut self, count: usize) -> Result<Vec<[u8; 4]>, Problem> {
        (0..count).map(|_| self.color()).collect()
    }
}

/// How much data there can be for a part, once it isn't compressed any more
pub fn most_zrle(part: Rect) -> usize {
    let (width, height) = (part.width as usize, part.height as usize);
    let tiles = width.div_ceil(TILE) * height.div_ceil(TILE);
    width * height * 4 + tiles * (1 + 127 * 3)
}

/// Pixels of a part, in rows without gaps, from the data of ZRLE
pub fn zrle(data: &[u8], part: Rect) -> Result<Vec<u8>, Problem> {
    let (width, height) = (part.width as usize, part.height as usize);
    let mut data = Bytes(data);
    let mut rows = vec![0; width * height * 4];
    let mut pixels = Vec::with_capacity(TILE * TILE);
    for top in (0..height).step_by(TILE) {
        for left in (0..width).step_by(TILE) {
            let (across, down) = (TILE.min(width - left), TILE.min(height - top));
            pixels.clear();
            tile(&mut data, across, down, &mut pixels)?;
            for (i, row) in pixels.chunks_exact(across).enumerate() {
                let start = ((top + i) * width + left) * 4;
                rows[start..start + across * 4].copy_from_slice(row.as_flattened());
            }
        }
    }
    Ok(rows)
}

fn tile(
    data: &mut Bytes,
    width: usize,
    height: usize,
    pixels: &mut Vec<[u8; 4]>,
) -> Result<(), Problem> {
    let count = width * height;
    let unknown = Problem::Broken("a color that doesn’t exist");
    match data.byte()? {
        0 => {
            for _ in 0..count {
                pixels.push(data.color()?);
            }
        }
        1 => {
            let color = data.color()?;
            pixels.resize(count, color);
        }
        kind @ 2..=16 => {
            let palette = data.palette(usize::from(kind))?;
            let bits = match kind {
                2 => 1,
                3..=4 => 2,
                _ => 4,
            };
            for _ in 0..height {
                let row = data.take((width * bits).div_ceil(8))?;
                for x in 0..width {
                    let shift = 8 - bits - x * bits % 8;
                    let index = row[x * bits / 8] >> shift & ((1 << bits) - 1);
                    pixels.push(
                        *palette
                            .get(usize::from(index))
                            .ok_or_else(|| unknown.clone())?,
                    );
                }
            }
        }
        128 => {
            while pixels.len() < count {
                let color = data.color()?;
                let end = pixels.len() + data.run()?;
                run(pixels, end, count, color)?;
            }
        }
        kind @ 130..=255 => {
            let palette = data.palette(usize::from(kind - 128))?;
            while pixels.len() < count {
                let index = data.byte()?;
                let color = *palette
                    .get(usize::from(index & 127))
                    .ok_or_else(|| unknown.clone())?;
                let length = if index & 128 == 0 { 1 } else { data.run()? };
                let end = pixels.len() + length;
                run(pixels, end, count, color)?;
            }
        }
        _ => return Err(Problem::Broken("an unknown kind of tile")),
    }
    Ok(())
}

fn run(pixels: &mut Vec<[u8; 4]>, end: usize, count: usize, color: [u8; 4]) -> Result<(), Problem> {
    if end > count {
        return Err(Problem::Broken("too many pixels"));
    }
    pixels.resize(end, color);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [0, 0, 255, 0];
    const BLUE: [u8; 4] = [255, 0, 0, 0];

    fn small(data: &[u8]) -> Result<Vec<[u8; 4]>, Problem> {
        let rows = zrle(data, Rect::new(5, 5, 3, 2))?;
        Ok(rows.as_chunks::<4>().0.to_vec())
    }

    #[test]
    fn tiles_of_all_kinds() {
        let mixed = [RED, BLUE, RED, BLUE, BLUE, BLUE];
        let raw = [
            0, 0, 0, 255, 255, 0, 0, 0, 0, 255, 255, 0, 0, 255, 0, 0, 255, 0, 0,
        ];
        assert_eq!(small(&raw).unwrap(), mixed);
        assert_eq!(small(&[1, 0, 0, 255]).unwrap(), [RED; 6]);
        let packed = [2, 0, 0, 255, 255, 0, 0, 0b0100_0000, 0b1110_0000];
        assert_eq!(small(&packed).unwrap(), mixed);
        // The same, with 2 bits for each
        let packed = [3, 0, 0, 255, 255, 0, 0, 9, 9, 9, 0b0001_0000, 0b0101_0100];
        assert_eq!(small(&packed).unwrap(), mixed);
        let runs = [128, 0, 0, 255, 0, 255, 0, 0, 0, 0, 0, 255, 0, 255, 0, 0, 2];
        assert_eq!(small(&runs).unwrap(), mixed);
        let runs = [130, 0, 0, 255, 255, 0, 0, 0, 1, 0, 129, 2];
        assert_eq!(small(&runs).unwrap(), mixed);
    }

    #[test]
    fn wrong_tiles_are_errors() {
        assert!(small(&[0, 0, 0]).is_err());
        assert!(small(&[77]).is_err());
        assert!(
            small(&[128, 0, 0, 255, 6]).is_err(),
            "7 pixels are too many"
        );
        assert!(small(&[130, 0, 0, 255, 255, 0, 0, 5]).is_err());
        assert!(small(&[3, 1, 1, 1, 2, 2, 2, 3, 3, 3, 0xff, 0xff]).is_err());
    }

    #[test]
    fn larger_than_a_tile() {
        let part = Rect::new(0, 0, 70, 65);
        // Four tiles, each with one color
        let data: Vec<u8> = (1..=4).flat_map(|i| [1, i, i, i]).collect();
        let rows = zrle(&data, part).unwrap();
        let at = |x: usize, y: usize| rows[(y * 70 + x) * 4];
        assert_eq!([at(0, 0), at(69, 63), at(63, 64), at(64, 64)], [1, 2, 3, 4]);
        // A run that needs more than a byte
        let data = [128, 7, 7, 7, 255, 255, 255, 255, 3];
        let rows = zrle(&data, Rect::new(0, 0, 32, 32)).unwrap();
        assert!(rows.chunks_exact(4).all(|p| p[0] == 7));
    }

    #[test]
    fn one_stream_for_all() {
        use flate2::{Compress, Compression, FlushCompress};
        let mut stream = Compress::new(Compression::fast(), true);
        let mut inflater = Inflater::default();
        for text in ["one one one one", "two one two one"] {
            let mut packed = Vec::with_capacity(1000);
            stream
                .compress_vec(text.as_bytes(), &mut packed, FlushCompress::Sync)
                .unwrap();
            assert_eq!(inflater.inflate(&packed, 100).unwrap(), text.as_bytes());
        }
        let mut packed = Vec::with_capacity(1000);
        let zeros = vec![0; 100_000];
        stream
            .compress_vec(&zeros, &mut packed, FlushCompress::Sync)
            .unwrap();
        assert!(inflater.inflate(&packed, 90_000).is_err());
    }
}
