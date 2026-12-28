//! What a file with sound says about itself: titles, who it is by, and the cover. Only what audiobooks have, which are MP4
//! (`.m4b`) and MP3. For all else, there is only the name of the file.
//!
//! Files can be broken or made to harm someone, so nothing in here trusts a length.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Larger than any cover. What is longer isn't read.
const MOST: u64 = 64 << 20;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// A picture in a file format such as PNG or JPEG
    pub cover: Vec<u8>,
}

pub fn read(path: &Path) -> Tags {
    let read = || {
        let mut file = File::open(path).ok()?;
        let mut start = [0; 10];
        file.read_exact(&mut start).ok()?;
        match &start {
            [b'I', b'D', b'3', ..] => {
                let size = u64::from(seven_bits(&start[6..10]));
                id3(start[3], start[5], &part(&mut file, size)?)
            }
            _ if &start[4..8] == b"ftyp" => mp4(&index(&mut file)?),
            _ => None,
        }
    };
    read().unwrap_or_default()
}

fn part(file: &mut File, size: u64) -> Option<Vec<u8>> {
    if size > MOST {
        return None;
    }
    let mut data = Vec::new();
    file.take(size).read_to_end(&mut data).ok()?;
    Some(data)
}

fn number(bytes: &[u8]) -> u32 {
    bytes.iter().take(4).fold(0, |n, b| n << 8 | u32::from(*b))
}

/// A number with 7 bits in each byte
fn seven_bits(bytes: &[u8]) -> u32 {
    let bytes = bytes.iter().take(4);
    bytes.fold(0, |n, b| n << 7 | u32::from(b & 0x7f))
}

fn clean(text: &str) -> String {
    let text: String = text.chars().take(500).collect();
    let text = text.replace(char::is_control, " ");
    text.trim().to_owned()
}

// -- MP4 ------------------------------------------------------------------------

/// The box `moov`, which can be before or after the sound
fn index(file: &mut File) -> Option<Vec<u8>> {
    let mut at = 0;
    // A file has a few of them, unless it is made in pieces.
    for _ in 0..1000 {
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut head = [0; 8];
        file.read_exact(&mut head).ok()?;
        let (mut size, mut own) = (u64::from(number(&head)), 8);
        if size == 1 {
            let mut long = [0; 8];
            file.read_exact(&mut long).ok()?;
            (size, own) = (u64::from_be_bytes(long), 16);
        }
        if &head[4..] == b"moov" {
            return part(file, size.checked_sub(own)?);
        }
        if size < own {
            return None;
        }
        at = at.checked_add(size)?;
    }
    None
}

/// The boxes in one, with their names
fn boxes(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let size = number(data.get(..4)?) as usize;
        let name = data.get(4..8)?;
        let inside = data.get(8..size)?;
        data = &data[size..];
        Some((name, inside))
    })
}

fn inside<'a>(data: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    boxes(data).find(|(n, _)| *n == name).map(|(_, d)| d)
}

fn mp4(moov: &[u8]) -> Option<Tags> {
    let meta = inside(inside(moov, b"udta")?, b"meta")?;
    let list = inside(meta.get(4..)?, b"ilst")?;
    let value = |name: &[u8]| {
        // What kind of data it is, and a language that nobody uses, come first.
        let data = inside(inside(list, name)?, b"data")?;
        data.get(8..)
    };
    let text = |name: &[u8]| {
        let text = String::from_utf8_lossy(value(name).unwrap_or_default());
        clean(&text)
    };
    Some(Tags {
        title: text(b"\xa9nam"),
        artist: text(b"\xa9ART"),
        album: text(b"\xa9alb"),
        cover: value(b"covr").unwrap_or_default().to_vec(),
    })
}

// -- MP3 ------------------------------------------------------------------------

/// Text in one of the four encodings of ID3
fn id3_text(encoding: u8, data: &[u8]) -> String {
    let wide = |is_big: bool, data: &[u8]| {
        let pairs = data.chunks_exact(2).map(|p| match is_big {
            true => u16::from_be_bytes([p[0], p[1]]),
            false => u16::from_le_bytes([p[0], p[1]]),
        });
        String::from_utf16_lossy(&pairs.collect::<Vec<_>>())
    };
    let text = match (encoding, data) {
        (0, _) => data.iter().map(|b| char::from(*b)).collect(),
        (1, [0xfe, 0xff, rest @ ..]) => wide(true, rest),
        (1, [0xff, 0xfe, rest @ ..]) => wide(false, rest),
        (1, _) => wide(false, data),
        (2, _) => wide(true, data),
        _ => String::from_utf8_lossy(data).into_owned(),
    };
    // Several values have a zero between them.
    let first = text.split('\0').next().unwrap_or_default();
    clean(first)
}

/// The picture in a frame with one: its kind and a description are before it.
fn id3_picture(data: &[u8]) -> Option<&[u8]> {
    let (encoding, rest) = data.split_first()?;
    let end = rest.iter().position(|b| *b == 0)?;
    // Which picture it is
    let rest = rest.get(end + 2..)?;
    let after = match encoding {
        1 | 2 => rest.chunks_exact(2).position(|p| p == [0, 0])? * 2 + 2,
        _ => rest.iter().position(|b| *b == 0)? + 1,
    };
    rest.get(after..)
}

fn id3(version: u8, flags: u8, mut data: &[u8]) -> Option<Tags> {
    const CHANGED: u8 = 0x80;
    const HAS_MORE: u8 = 0x40;
    if !matches!(version, 3 | 4) || flags & CHANGED != 0 {
        return None;
    }
    let size = match version {
        3 => number,
        _ => seven_bits,
    };
    if flags & HAS_MORE != 0 {
        // Only the newer version counts the length itself.
        let own = if version == 3 { 4 } else { 0 };
        data = data.get(size(data.get(..4)?) as usize + own..)?;
    }
    let mut tags = Tags::default();
    while let Some(head) = data.get(..10).filter(|h| h[0] != 0) {
        let end = 10 + size(&head[4..8]) as usize;
        let Some(content) = data.get(10..end) else {
            break;
        };
        // One that is packed or encrypted says so in the second byte.
        if head[9] & 0xfe == 0
            && let Some((encoding, text)) = content.split_first()
        {
            match &head[..4] {
                b"TIT2" => tags.title = id3_text(*encoding, text),
                b"TPE1" => tags.artist = id3_text(*encoding, text),
                b"TALB" => tags.album = id3_text(*encoding, text),
                b"APIC" if tags.cover.is_empty() => {
                    tags.cover = id3_picture(content).unwrap_or_default().to_vec();
                }
                _ => {}
            }
        }
        data = &data[end..];
    }
    Some(tags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    fn atom(name: &[u8], inside: &[u8]) -> Vec<u8> {
        let size = u32::try_from(inside.len() + 8).unwrap().to_be_bytes();
        [&size[..], name, inside].concat()
    }

    fn read_from(data: &[u8]) -> Tags {
        let folder = Folder::new();
        std::fs::create_dir_all(&folder.0).unwrap();
        let path = folder.0.join("a");
        std::fs::write(&path, data).unwrap();
        read(&path)
    }

    #[test]
    fn m4b() {
        let value =
            |name: &[u8], text: &[u8]| atom(name, &atom(b"data", &[&[0; 8][..], text].concat()));
        let list = [
            value(b"\xa9nam", b"Emma"),
            value(b"\xa9ART", b"Jane Austen\n"),
            value(b"covr", b"\x89PNG"),
        ];
        let meta = [&[0; 4][..], &atom(b"ilst", &list.concat())].concat();
        let moov = atom(b"moov", &atom(b"udta", &atom(b"meta", &meta)));
        let file = [atom(b"ftyp", b"M4B "), atom(b"mdat", &[7; 50]), moov].concat();
        let tags = read_from(&file);
        assert_eq!((&*tags.title, &*tags.artist), ("Emma", "Jane Austen"));
        assert_eq!(tags.cover, b"\x89PNG");
        // Any part of it may be missing or wrong.
        for end in 0..file.len() {
            read_from(&file[..end]);
        }
        for at in 0..file.len() {
            let mut file = file.clone();
            file[at] = 0xff;
            read_from(&file);
        }
    }

    #[test]
    fn mp3() {
        let frame = |name: &[u8], data: &[u8]| {
            let size = u32::try_from(data.len()).unwrap().to_be_bytes();
            [name, &size, &[0, 0], data].concat()
        };
        let frames = [
            frame(b"TIT2", b"\x01\xff\xfeE\0m\0"),
            frame(b"TPE1", b"\x00J\xe4ne"),
            frame(b"APIC", b"\x00image/png\0\x03cover\0\x89PNG"),
            vec![0; 20],
        ]
        .concat();
        let size = u8::try_from(frames.len()).unwrap();
        let file = [&b"ID3\x03\0\0\0\0\0"[..], &[size], &frames].concat();
        let tags = read_from(&file);
        assert_eq!((&*tags.title, &*tags.artist), ("Em", "Jäne"));
        assert_eq!(tags.cover, b"\x89PNG");
        for end in 0..file.len() {
            read_from(&file[..end]);
        }
    }
}
