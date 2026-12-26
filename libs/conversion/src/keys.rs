//! Sorted readings. Those with the same beginning are next to each other, so a word is found by narrowing a range,
//! symbol after symbol, and what the range contains at each step are the words that go on.

use crate::table::{u16_at, u32_at};
use std::ops::Range;

/// Symbols are numbers from 1, as 0 is the end of a reading.
#[derive(Clone, Copy)]
pub struct Keys<'a> {
    offsets: &'a [u8],
    symbols: &'a [u8],
    /// Bytes for each symbol, 1 or 2
    width: usize,
}

impl<'a> Keys<'a> {
    pub fn new(offsets: &'a [u8], symbols: &'a [u8], width: usize) -> Self {
        Keys {
            offsets,
            symbols,
            width,
        }
    }

    pub fn len(&self) -> usize {
        (self.offsets.len() / 4).saturating_sub(1)
    }

    /// How many symbols a reading has. Only damaged files say that it has more than 255.
    pub fn length(&self, key: usize) -> usize {
        let start = u32_at(self.offsets, key * 4);
        u32_at(self.offsets, key * 4 + 4)
            .saturating_sub(start)
            .min(255) as usize
    }

    /// The symbol at a place of a reading, or 0 after its end.
    #[inline]
    pub fn symbol(&self, key: usize, at: usize) -> u16 {
        let place = u32_at(self.offsets, key * 4) as usize + at;
        if place >= u32_at(self.offsets, key * 4 + 4) as usize {
            0
        } else if self.width == 1 {
            self.symbols.get(place).copied().unwrap_or(0).into()
        } else {
            u16_at(self.symbols, place * 2)
        }
    }

    /// Those of a range, which begin alike for `depth` symbols, whose next one is from `low` to `high`.
    pub fn narrow(&self, range: Range<usize>, depth: usize, low: u16, high: u16) -> Range<usize> {
        let first = |range: Range<usize>, symbol: u16| {
            let (mut start, mut end) = (range.start, range.end);
            while start < end {
                let middle = start + (end - start) / 2;
                if self.symbol(middle, depth) < symbol {
                    start = middle + 1;
                } else {
                    end = middle;
                }
            }
            start
        };
        let start = first(range.clone(), low);
        let end = match high.checked_add(1) {
            Some(after) => first(start..range.end, after),
            None => range.end,
        };
        start..end
    }
}

/// The two sections that `Keys` reads. The readings have to be sorted.
pub fn write_keys<'a>(keys: impl Iterator<Item = &'a [u16]>, width: usize) -> [Vec<u8>; 2] {
    let mut offsets = 0u32.to_le_bytes().to_vec();
    let mut symbols = Vec::new();
    let mut count = 0u32;
    for key in keys {
        for symbol in key {
            symbols.extend_from_slice(&symbol.to_le_bytes()[..width]);
        }
        count += key.len() as u32;
        offsets.extend_from_slice(&count.to_le_bytes());
    }
    [offsets, symbols]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrowing() {
        for width in [1, 2] {
            let list: [&[u16]; 5] = [&[1], &[1, 2], &[1, 2, 9], &[1, 3], &[2]];
            let [offsets, symbols] = write_keys(list.into_iter(), width);
            let keys = Keys::new(&offsets, &symbols, width);
            assert_eq!(keys.len(), 5);
            assert_eq!(keys.length(2), 3);
            let one = keys.narrow(0..5, 0, 1, 1);
            assert_eq!(one, 0..4);
            assert_eq!(keys.narrow(one.clone(), 1, 2, 2), 1..3);
            assert_eq!(keys.narrow(one.clone(), 1, 2, 3), 1..4);
            assert!(keys.narrow(one, 1, 7, u16::MAX).is_empty());
        }
    }
}
