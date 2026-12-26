//! The files with dictionaries: a header, and sections of numbers and texts, which are used where they are in memory.
//!
//! They come from the network and a disk, so nothing in them is trusted: what is out of bounds reads as 0 or empty.
//! A damaged file gives wrong words, but never ends the program.

use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::ops::Range;
use std::path::Path;

const MAGIC: &[u8; 8] = b"byoinput";
/// Has to be increased whenever the meaning of anything in the files changes.
const VERSION: u32 = 1;
const HEADER: usize = 24;
const MAX_SECTIONS: usize = 32;

enum Bytes {
    Mapped(memmap2::Mmap),
    Owned(Vec<u8>),
}

pub struct Table {
    bytes: Bytes,
    sections: Vec<Range<usize>>,
    stamp: u32,
}

impl Table {
    pub fn open(path: &Path, kind: &[u8; 4]) -> Result<Table> {
        let file = File::open(path)?;
        // SAFETY: the files are only ever replaced by renaming, never written to, so what is mapped doesn't change.
        let map = unsafe { memmap2::Mmap::map(&file)? };
        Table::new(Bytes::Mapped(map), kind)
            .map_err(|error| Error::new(error.kind(), format!("{}: {error}", path.display())))
    }

    pub fn from_bytes(bytes: Vec<u8>, kind: &[u8; 4]) -> Result<Table> {
        Table::new(Bytes::Owned(bytes), kind)
    }

    fn new(bytes: Bytes, kind: &[u8; 4]) -> Result<Table> {
        let invalid = |what: &str| Error::new(ErrorKind::InvalidData, what.to_owned());
        let mut table = Table {
            bytes,
            sections: Vec::new(),
            stamp: 0,
        };
        let all = table.all();
        if all.get(..8) != Some(MAGIC) || all.get(12..16) != Some(kind) {
            return Err(invalid("not a dictionary of this kind"));
        }
        if number(all, 8) != Some(VERSION) {
            return Err(invalid("a dictionary of another version"));
        }
        let stamp = number(all, 16).unwrap_or(0);
        let count = number(all, 20)
            .map(|count| count as usize)
            .filter(|count| *count <= MAX_SECTIONS)
            .ok_or_else(|| invalid("a damaged dictionary"))?;
        let sections = (0..count)
            .map(|index| {
                let start = number(all, HEADER + index * 8)? as usize;
                let end = start.checked_add(number(all, HEADER + index * 8 + 4)? as usize)?;
                (end <= all.len()).then_some(start..end)
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| invalid("a damaged dictionary"))?;
        table.stamp = stamp;
        table.sections = sections;
        Ok(table)
    }

    fn all(&self) -> &[u8] {
        match &self.bytes {
            Bytes::Mapped(map) => map,
            Bytes::Owned(bytes) => bytes,
        }
    }

    /// Files that were built together have the same.
    pub fn stamp(&self) -> u32 {
        self.stamp
    }

    pub fn section(&self, index: usize) -> &[u8] {
        self.sections
            .get(index)
            .and_then(|range| self.all().get(range.clone()))
            .unwrap_or(&[])
    }
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

#[inline]
pub fn u16_at(section: &[u8], at: usize) -> u16 {
    match section.get(at..at.saturating_add(2)) {
        Some(&[a, b]) => u16::from_le_bytes([a, b]),
        _ => 0,
    }
}

#[inline]
pub fn u32_at(section: &[u8], at: usize) -> u32 {
    number(section, at).unwrap_or(0)
}

/// A text of the pool, which has its length before it, and where the next thing after it is.
pub fn text_at(pool: &[u8], at: usize) -> (&str, usize) {
    let Some(&length) = pool.get(at) else {
        return ("", at);
    };
    let end = at + 1 + length as usize;
    let text = pool.get(at + 1..end).unwrap_or(&[]);
    (std::str::from_utf8(text).unwrap_or(""), end)
}

/// Adds a text to a pool as `text_at` reads it, and returns where it is. Longer ones than 255 bytes don't fit.
pub fn pack(pool: &mut Vec<u8>, text: &str) -> Option<u32> {
    let at = pool.len() as u32;
    pool.push(u8::try_from(text.len()).ok()?);
    pool.extend_from_slice(text.as_bytes());
    Some(at)
}

/// Makes a file with the sections that are given, in their order.
pub struct Writer {
    pub kind: [u8; 4],
    pub stamp: u32,
    pub sections: Vec<Vec<u8>>,
}

impl Writer {
    pub fn finish(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&self.kind);
        out.extend_from_slice(&self.stamp.to_le_bytes());
        out.extend_from_slice(&(self.sections.len() as u32).to_le_bytes());
        let mut at = HEADER + self.sections.len() * 8;
        for section in &self.sections {
            out.extend_from_slice(&(at as u32).to_le_bytes());
            out.extend_from_slice(&(section.len() as u32).to_le_bytes());
            at += section.len();
        }
        for section in &self.sections {
            out.extend_from_slice(section);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Vec<u8> {
        Writer {
            kind: *b"test",
            stamp: 7,
            sections: vec![vec![1, 0, 2, 0], b"\x02hi".to_vec()],
        }
        .finish()
    }

    #[test]
    fn what_is_written_is_read() {
        let table = Table::from_bytes(example(), b"test").unwrap();
        assert_eq!(table.stamp(), 7);
        assert_eq!(u16_at(table.section(0), 2), 2);
        assert_eq!(text_at(table.section(1), 0), ("hi", 3));
    }

    #[test]
    fn out_of_bounds_is_empty() {
        let table = Table::from_bytes(example(), b"test").unwrap();
        assert_eq!(u16_at(table.section(0), usize::MAX), 0);
        assert_eq!(u32_at(table.section(0), 2), 0);
        assert_eq!(text_at(table.section(1), 1), ("", 106));
        assert!(table.section(9).is_empty());
    }

    #[test]
    fn others_are_refused() {
        assert!(Table::from_bytes(example(), b"else").is_err());
        let mut newer = example();
        newer[8] += 1;
        assert!(Table::from_bytes(newer, b"test").is_err());
        for length in 0..example().len() {
            assert!(Table::from_bytes(example()[..length].to_vec(), b"test").is_err());
        }
    }
}
