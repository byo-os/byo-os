//! BYO/OS: fonts of X11, which are only pictures of letters in one size (Portable Compiled Format). Some of the best ones for Chinese
//! are in these files. See <https://fontforge.org/docs/techref/pcf-format.html>.
//!
//! Files of others can have anything in them, so nothing here counts on what they say.

use crate::hard::HardGlyph;

const METRICS: u32 = 1 << 2;
const BITMAPS: u32 = 1 << 3;
const ENCODINGS: u32 = 1 << 5;
/// Tables and glyphs of more than these are broken.
const MOST_TABLES: usize = 64;
const MOST_PIXELS: i32 = 256;
/// What stands for a character that isn't there
const NOTHING: u16 = 0xffff;

/// Numbers in a table, whose bytes are in an order that it says itself
#[derive(Clone, Copy, Debug)]
struct Table {
    start: usize,
    format: u32,
}

impl Table {
    /// Bytes of numbers, and bits of pictures: the first is the highest one.
    fn is_big(self) -> bool {
        self.format & 4 != 0
    }

    fn has_high_bits_first(self) -> bool {
        self.format & 8 != 0
    }

    /// Each metric has five bytes instead of twelve.
    fn is_small(self) -> bool {
        self.format & 0x100 != 0
    }

    fn u16(self, data: &[u8], at: usize) -> Option<u16> {
        let at = self.start.checked_add(at)?;
        let bytes = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.is_big() { u16::from_be_bytes(bytes) } else { u16::from_le_bytes(bytes) })
    }

    fn u32(self, data: &[u8], at: usize) -> Option<usize> {
        let at = self.start.checked_add(at)?;
        let bytes = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        let number = if self.is_big() { u32::from_be_bytes(bytes) } else { u32::from_le_bytes(bytes) };
        usize::try_from(number).ok()
    }
}

/// Where a letter is, from the point on the baseline that it begins at
#[derive(Clone, Copy, Debug, PartialEq)]
struct Metrics {
    left: i32,
    right: i32,
    advance: i32,
    up: i32,
    down: i32,
}

#[derive(Debug)]
pub(crate) struct Pcf {
    data: Vec<u8>,
    metrics: Table,
    bitmaps: Table,
    encodings: Table,
}

impl Pcf {
    pub(crate) fn is_one(data: &[u8]) -> bool {
        data.starts_with(b"\x01fcp")
    }

    pub(crate) fn new(data: Vec<u8>) -> Option<Self> {
        if !Self::is_one(&data) {
            return None;
        }
        // The list of tables always begins with the lowest byte.
        let list = Table { start: 4, format: 0 };
        let count = list.u32(&data, 0)?.min(MOST_TABLES);
        let table = |kind: u32| {
            let at = (0..count).map(|i| 4 + 16 * i);
            let at = at.into_iter().find(|at| list.u32(&data, *at) == Some(kind as usize))?;
            let start = list.u32(&data, at + 12)?;
            let format = Table { start, format: 0 }.u32(&data, 0)?;
            Some(Table {
                start,
                format: u32::try_from(format).ok()?,
            })
        };
        let (metrics, bitmaps, encodings) = (table(METRICS)?, table(BITMAPS)?, table(ENCODINGS)?);
        Some(Self {
            data,
            metrics,
            bitmaps,
            encodings,
        })
    }

    /// The number of the glyph for a character. All are from the first 65536.
    fn find(&self, c: char) -> Option<usize> {
        let code = u16::try_from(u32::from(c)).ok()?;
        let (row, column) = (usize::from(code >> 8), usize::from(code & 0xff));
        let edge = |i: usize| self.encodings.u16(&self.data, 4 + 2 * i).map(usize::from);
        let (first, last, top, bottom) = (edge(0)?, edge(1)?, edge(2)?, edge(3)?);
        if !(first..=last).contains(&column) || !(top..=bottom).contains(&row) {
            return None;
        }
        let at = (row - top) * (last - first + 1) + column - first;
        let glyph = self.encodings.u16(&self.data, 14 + 2 * at)?;
        (glyph != NOTHING).then_some(usize::from(glyph))
    }

    fn metrics(&self, glyph: usize) -> Option<Metrics> {
        let table = self.metrics;
        let all = if table.is_small() {
            (glyph < usize::from(table.u16(&self.data, 4)?)).then_some(())?;
            let at = table.start.checked_add(6 + 5 * glyph)?;
            let bytes = self.data.get(at..at.checked_add(5)?)?;
            [0, 1, 2, 3, 4].map(|i| i32::from(bytes[i]) - 0x80)
        } else {
            (glyph < table.u32(&self.data, 4)?).then_some(())?;
            let mut all = [0; 5];
            for (i, one) in all.iter_mut().enumerate() {
                *one = i32::from(table.u16(&self.data, 8 + 12 * glyph + 2 * i)?.cast_signed());
            }
            all
        };
        let [left, right, advance, up, down] = all;
        let is_fine = |from: i32, to: i32| (0..=MOST_PIXELS).contains(&(to - from));
        (is_fine(left, right) && is_fine(-up, down) && is_fine(0, advance)).then_some(Metrics {
            left,
            right,
            advance,
            up,
            down,
        })
    }

    pub(crate) fn has(&self, c: char) -> bool {
        self.find(c).is_some()
    }

    /// How many pixels the next letter is away
    pub(crate) fn advance(&self, c: char) -> Option<f32> {
        Some(self.metrics(self.find(c)?)?.advance as f32)
    }

    pub(crate) fn glyph(&self, c: char) -> Option<HardGlyph> {
        let glyph = self.find(c)?;
        let metrics = self.metrics(glyph)?;
        let (width, height) = ((metrics.right - metrics.left) as usize, (metrics.up + metrics.down) as usize);
        let table = self.bitmaps;
        let count = table.u32(&self.data, 4)?;
        (glyph < count).then_some(())?;
        let offset = table.u32(&self.data, 8 + 4 * glyph)?;
        // Behind the offsets are four sizes of all pictures, and then those.
        let start = count.checked_mul(4)?.checked_add(24)?.checked_add(offset)?;
        let start = table.start.checked_add(start)?;
        let padding = 1 << (table.format & 3);
        let stride = width.div_ceil(8).next_multiple_of(padding);
        let picture = self.data.get(start..start.checked_add(stride * height)?)?;
        // Bytes are turned around in units of this many, if their order isn't that of the bits.
        let unit = 1 << (table.format >> 4 & 3);
        let turn = if table.is_big() == table.has_high_bits_first() { 0 } else { unit - 1 };
        let pixel = |x: usize, y: usize| {
            let byte = picture.get(y * stride + (x / 8 ^ turn)).copied().unwrap_or(0);
            let bit = if table.has_high_bits_first() { 7 - x % 8 } else { x % 8 };
            byte >> bit & 1 == 1
        };
        Some(HardGlyph {
            left: metrics.left,
            top: -metrics.up,
            width: width as u32,
            height: height as u32,
            pixels: (0..width * height).map(|i| pixel(i % width, i / width)).collect(),
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A font with one letter, 国, of 3 × 2 pixels
    pub(crate) fn one_letter() -> Vec<u8> {
        let mut tables: Vec<(u32, Vec<u8>)> = Vec::new();
        let words = |all: &[u32]| all.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        // Small metrics: one pixel to the right, 5 wide, 1 above the baseline and 1 below
        let mut metrics = words(&[0x100]);
        metrics.extend([1, 0, 0x81, 0x84, 0x85, 0x81, 0x81]);
        tables.push((METRICS, metrics));
        // Four bytes for each row, the first bit is the highest one
        let mut bitmaps = words(&[2 | 8 | 4, 0, 0]);
        bitmaps[4..8].copy_from_slice(&1_u32.to_be_bytes());
        bitmaps.extend([0; 16]);
        bitmaps.extend([0b1010_0000, 0, 0, 0, 0b0110_0000, 0, 0, 0]);
        tables.push((BITMAPS, bitmaps));
        let mut encodings = words(&[0]);
        for number in [0xfd_u16, 0xfd, 0x56, 0x56, 0, 0] {
            encodings.extend(number.to_le_bytes());
        }
        tables.push((ENCODINGS, encodings));
        let mut font = b"\x01fcp".to_vec();
        font.extend(words(&[tables.len() as u32]));
        let mut start = 8 + 16 * tables.len() as u32;
        for (kind, table) in &tables {
            font.extend(words(&[*kind, 0, table.len() as u32, start]));
            start += table.len() as u32;
        }
        font.extend(tables.into_iter().flat_map(|(_, table)| table));
        font
    }

    #[test]
    fn a_letter() {
        let font = Pcf::new(one_letter()).unwrap();
        assert_eq!(font.advance('国'), Some(5.0));
        let on = |text: &str| text.bytes().map(|b| b == b'@').collect::<Vec<_>>();
        let right = HardGlyph {
            left: 1,
            top: -1,
            width: 3,
            height: 2,
            pixels: on("@.@.@@"),
        };
        assert_eq!(font.glyph('国'), Some(right));
        assert!(!font.has('國') && !font.has('a') && !font.has('𠀀'));
    }

    #[test]
    fn broken_ones_are_harmless() {
        let whole = one_letter();
        for length in 0..whole.len() {
            if let Some(font) = Pcf::new(whole[..length].to_vec()) {
                let _ = (font.glyph('国'), font.advance('国'));
            }
        }
        for at in 0..whole.len() {
            for byte in [0, 1, 0x7f, 0x80, 0xff] {
                let mut data = whole.clone();
                data[at] = byte;
                if let Some(font) = Pcf::new(data) {
                    let _ = (font.glyph('国'), font.advance('国'));
                }
            }
        }
    }
}
