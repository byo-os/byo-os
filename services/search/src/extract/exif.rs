//! When a photo was taken, with which camera, and what someone has written about it. That is a small TIFF file somewhere
//! in the picture.

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};

use jiff::civil::Date;

use super::Extract;

const DESCRIPTION: u16 = 0x010e;
const MAKER: u16 = 0x010f;
const MODEL: u16 = 0x0110;
const ARTIST: u16 = 0x013b;
const MORE: u16 = 0x8769;
const TAKEN: u16 = 0x9003;

/// It is near the start, except in some PNGs.
const LONGEST: u64 = 512 * 1024;

pub fn read(file: &mut File) -> Extract {
    let mut head = Vec::new();
    let is_read =
        file.seek(SeekFrom::Start(0)).is_ok() && file.take(LONGEST).read_to_end(&mut head).is_ok();
    let found = is_read.then(|| place(&head)).flatten();
    found.and_then(facts).unwrap_or_default()
}

/// Where the TIFF file is
fn place(data: &[u8]) -> Option<&[u8]> {
    if data.starts_with(&[0xff, 0xd8]) {
        return in_jpeg(data);
    }
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return in_parts(data.get(8..)?, true);
    }
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        return in_parts(data.get(12..)?, false);
    }
    (data.starts_with(b"II*\0") || data.starts_with(b"MM\0*")).then_some(data)
}

fn in_jpeg(data: &[u8]) -> Option<&[u8]> {
    let mut rest = data.get(2..)?;
    loop {
        let [0xff, mark, a, b, ..] = *rest else {
            return None;
        };
        // From here on, it is the picture.
        if mark == 0xda {
            return None;
        }
        let length = usize::from(u16::from_be_bytes([a, b])).max(2);
        let part = rest.get(4..2 + length)?;
        if mark == 0xe1
            && let Some(found) = part.strip_prefix(b"Exif\0\0")
        {
            return Some(found);
        }
        rest = rest.get(2 + length..)?;
    }
}

/// The parts of a PNG have their length first, and those of a WebP their name.
fn in_parts(mut rest: &[u8], is_png: bool) -> Option<&[u8]> {
    loop {
        let (a, b) = (rest.get(..4)?, rest.get(4..8)?);
        let (name, length) = match is_png {
            true => (b, u32::from_be_bytes(a.try_into().ok()?)),
            false => (a, u32::from_le_bytes(b.try_into().ok()?)),
        };
        let length = usize::try_from(length).ok()?;
        if matches!(name, b"eXIf" | b"EXIF") {
            let part = rest.get(8..8usize.checked_add(length)?)?;
            return Some(part.strip_prefix(b"Exif\0\0").unwrap_or(part));
        }
        // There is a sum after each in the one, and a zero in the other if the length is odd.
        let after = if is_png { 12 } else { 8 + length % 2 };
        rest = rest.get(length.checked_add(after)?..)?;
    }
}

struct Tiff<'a> {
    data: &'a [u8],
    is_big: bool,
}

impl Tiff<'_> {
    fn short(&self, at: usize) -> Option<u16> {
        let bytes = self.data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(match self.is_big {
            true => u16::from_be_bytes(bytes),
            false => u16::from_le_bytes(bytes),
        })
    }

    fn long(&self, at: usize) -> Option<usize> {
        let bytes = self.data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        let number = match self.is_big {
            true => u32::from_be_bytes(bytes),
            false => u32::from_le_bytes(bytes),
        };
        usize::try_from(number).ok()
    }

    /// Where the entry with a number is
    fn entry(&self, list: usize, wanted: u16) -> Option<usize> {
        let count = usize::from(self.short(list)?).min(500);
        let mut all = (0..count).filter_map(|n| list.checked_add(2 + 12 * n));
        all.find(|at| self.short(*at) == Some(wanted))
    }

    fn text(&self, list: usize, wanted: u16) -> Option<String> {
        let at = self.entry(list, wanted)?;
        // Letters
        if self.short(at + 2)? != 2 {
            return None;
        }
        let length = self.long(at + 4)?.min(2000);
        let start = if length <= 4 {
            at + 8
        } else {
            self.long(at + 8)?
        };
        let bytes = self.data.get(start..start.checked_add(length)?)?;
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
        (!text.is_empty()).then(|| text.to_owned())
    }
}

fn facts(data: &[u8]) -> Option<Extract> {
    let tiff = Tiff {
        data,
        is_big: match data.get(..2)? {
            b"MM" => true,
            b"II" => false,
            _ => return None,
        },
    };
    let list = tiff.long(4)?;
    let text = |wanted| tiff.text(list, wanted).unwrap_or_default();
    let more = tiff.entry(list, MORE).and_then(|at| tiff.long(at + 8));
    let taken = more.and_then(|m| tiff.text(m, TAKEN));
    let (maker, model) = (text(MAKER), text(MODEL));
    let camera = match model.starts_with(&maker) {
        true => model,
        false => format!("{maker} {model}"),
    };
    let description = text(DESCRIPTION);
    Some(Extract {
        author: text(ARTIST),
        // So that people find what was taken with it
        text: format!("{description}\n{camera}"),
        camera,
        taken: taken.and_then(|t| day(&t)),
        ..Extract::default()
    })
}

/// `2026:12:29 10:00:00` in days since 1970
fn day(text: &str) -> Option<i64> {
    let mut parts = text.get(..10)?.split([':', '-']);
    let mut next = || parts.next();
    let date = Date::new(
        next()?.parse().ok()?,
        next()?.parse().ok()?,
        next()?.parse().ok()?,
    )
    .ok()?;
    Some(number_of(date))
}

/// Days since 1970
pub fn number_of(date: Date) -> i64 {
    let start = jiff::civil::date(1970, 1, 1);
    // Between two days, this is always in days.
    start.until(date).map_or(0, |s| i64::from(s.get_days()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiff() -> Vec<u8> {
        let mut data = b"MM\0*\0\0\0\x08".to_vec();
        let entry = |data: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
            data.extend(tag.to_be_bytes());
            data.extend(kind.to_be_bytes());
            data.extend(count.to_be_bytes());
            data.extend(value.to_be_bytes());
        };
        // The list at 8 has two entries and ends at 38, the one at 38 has one and ends at 56.
        data.extend(2_u16.to_be_bytes());
        entry(&mut data, MODEL, 2, 7, 56);
        entry(&mut data, MORE, 4, 1, 38);
        data.extend([0; 4]);
        data.extend(1_u16.to_be_bytes());
        entry(&mut data, TAKEN, 2, 20, 63);
        data.extend([0; 4]);
        data.extend(b"Cam 10\0");
        data.extend(b"2026:12:29 10:00:00\0");
        data
    }

    fn of(data: &[u8]) -> Extract {
        place(data).and_then(facts).unwrap_or_default()
    }

    #[test]
    fn in_each_kind_of_picture() {
        let tiff = tiff();
        let inside = [&b"Exif\0\0"[..], &tiff[..]].concat();
        let length = (inside.len() as u16 + 2).to_be_bytes();
        let start = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xe1];
        let jpeg = [&start[..], &length[..], &inside[..]].concat();
        let length = (tiff.len() as u32).to_be_bytes();
        let start = &b"\x89PNG\r\n\x1a\n\0\0\0\0IHDR\0\0\0\0"[..];
        let png = [start, &length[..], &b"eXIf"[..], &tiff[..]].concat();
        for data in [&tiff, &jpeg, &png] {
            let found = of(data);
            assert_eq!(found.camera, "Cam 10");
            assert_eq!(
                found.taken,
                Some(number_of(jiff::civil::date(2026, 12, 29)))
            );
        }
        // Whatever is cut or changed, it may only find less.
        for data in [tiff, jpeg, png] {
            for at in 0..data.len() {
                of(&data[..at]);
                let mut other = data.clone();
                other[at] ^= 0xff;
                of(&other);
            }
        }
    }

    #[test]
    fn days() {
        assert_eq!(day("1970:01:02 00:00:00"), Some(1));
        for text in ["", "0000:00:00 00:00:00", "äääääääää", "2026-12"] {
            assert_eq!(day(text), None, "{text}");
        }
    }
}
