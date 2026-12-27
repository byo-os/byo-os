//! What cameras write into pictures: when, where and how they were taken. This is Exif, a small TIFF file that
//! each kind of picture has somewhere else.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use jiff::civil::DateTime;

/// How much is read from the start of a file. Exif in a JPEG is at most 64 KB, and among the first things in it.
const HEAD: u64 = 128 * 1024;

/// What is larger isn't only about a picture.
const MOST: u64 = 1024 * 1024;

/// So many entries are enough for a list of them, and so many parts for a file.
const ENTRIES: usize = 512;
const PARTS: usize = 4096;

/// How the Exif of a JPEG begins
const START: &[u8] = b"Exif\0\0";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Facts {
    /// On the clock of the camera
    pub taken: Option<DateTime>,
    /// Degrees to the north and to the east
    pub spot: Option<(f64, f64)>,
    pub camera: String,
    pub lens: String,
    /// In seconds
    pub exposure: Option<f64>,
    pub aperture: Option<f64>,
    /// In millimeters
    pub focal: Option<f64>,
    pub iso: Option<u32>,
}

impl Facts {
    pub fn of(path: &Path) -> Self {
        raw(path).map(|(data, _)| read(&data)).unwrap_or_default()
    }
}

/// Numbers one after the other, the largest byte first
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(length)?;
        let part = self.data.get(self.at..end)?;
        self.at = end;
        Some(part)
    }

    fn number(&mut self, bytes: usize) -> Option<u64> {
        if bytes > 8 {
            return None;
        }
        let part = self.take(bytes)?;
        Some(part.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
    }
}

/// The boxes in one of HEIF, with their types
fn boxes(data: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut reader = Reader::new(data);
    let mut all = Vec::new();
    let mut next = || {
        let size = reader.number(4)?;
        let kind = reader.take(4)?;
        let length = match size {
            0 => (reader.data.len() - reader.at) as u64,
            1 => reader.number(8)?.checked_sub(16)?,
            size => size.checked_sub(8)?,
        };
        Some((kind, reader.take(usize::try_from(length).ok()?)?))
    };
    while let Some(found) = next() {
        all.push(found);
        if all.len() >= PARTS {
            break;
        }
    }
    all
}

/// Where the Exif in a HEIF file is, from its `meta` box: from which byte, and how many
fn place_in_heif(meta: &[u8]) -> Option<(u64, u64)> {
    let inside = boxes(meta.get(4..)?);
    let find = |name: &[u8]| inside.iter().find(|(kind, _)| *kind == name).map(|b| b.1);
    // Which item it is
    let infos = find(b"iinf")?;
    let skip = if *infos.first()? == 0 { 6 } else { 8 };
    let item = boxes(infos.get(skip..)?)
        .into_iter()
        .find_map(|(_, info)| {
            let mut reader = Reader::new(info);
            let bytes = match reader.number(4)? >> 24 {
                2 => 2,
                3 => 4,
                _ => return None,
            };
            let id = reader.number(bytes)?;
            reader.take(2)?;
            (reader.take(4)? == b"Exif").then_some(id)
        })?;
    // Where that is
    let mut reader = Reader::new(find(b"iloc")?);
    let version = reader.number(4)? >> 24;
    let sizes = reader.number(2)? as usize;
    let [of_offset, of_length, of_base, of_index] = [12, 8, 4, 0].map(|by| sizes >> by & 15);
    let wide = if version < 2 { 2 } else { 4 };
    let count = reader.number(wide)?;
    for _ in 0..count.min(PARTS as u64) {
        let id = reader.number(wide)?;
        // Something else than from the start of the file
        let way = if version > 0 {
            reader.number(2)? & 15
        } else {
            0
        };
        reader.take(2)?;
        let base = reader.number(of_base)?;
        let extents = reader.number(2)?;
        for n in 0..extents.min(PARTS as u64) {
            if version > 0 {
                reader.number(of_index)?;
            }
            let offset = reader.number(of_offset)?;
            let length = reader.number(of_length)?;
            if id == item && n == 0 {
                return (way == 0).then_some((base.checked_add(offset)?, length));
            }
        }
    }
    None
}

fn read_at(file: &mut File, at: u64, length: u64) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut data = Vec::new();
    file.take(length.min(MOST)).read_to_end(&mut data).ok()?;
    Some(data)
}

/// In the segments of a JPEG
fn in_jpeg(head: &[u8]) -> Option<Vec<u8>> {
    let mut reader = Reader::new(head);
    reader.take(2)?;
    loop {
        if reader.number(1)? != 0xff {
            return None;
        }
        let mut kind = reader.number(1)?;
        while kind == 0xff {
            kind = reader.number(1)?;
        }
        // The picture itself begins.
        if kind == 0xda || kind == 0xd9 {
            return None;
        }
        let length = (reader.number(2)? as usize).checked_sub(2)?;
        let data = reader.take(length)?;
        if kind == 0xe1
            && let Some(data) = data.strip_prefix(START)
        {
            return Some(data.to_vec());
        }
    }
}

/// In the parts of a PNG or WebP, which can be after the picture
fn in_parts(file: &mut File, is_png: bool) -> Option<Vec<u8>> {
    let mut at = if is_png { 8 } else { 12 };
    for _ in 0..PARTS {
        let head = read_at(file, at, 8)?;
        let head: [u8; 8] = head.try_into().ok()?;
        let (first, second) = (*head.first_chunk::<4>()?, *head.last_chunk::<4>()?);
        let (kind, length) = match is_png {
            true => (second, u32::from_be_bytes(first)),
            false => (first, u32::from_le_bytes(second)),
        };
        let length = u64::from(length);
        if &kind == b"eXIf" || &kind == b"EXIF" {
            let data = read_at(file, at + 8, length)?;
            return Some(match data.strip_prefix(START) {
                Some(data) => data.to_vec(),
                None => data,
            });
        }
        // A PNG has a sum after each, and a WebP is filled up to an even number.
        at += 8 + length + if is_png { 4 } else { length % 2 };
    }
    None
}

fn in_heif(file: &mut File) -> Option<Vec<u8>> {
    let mut at = 0;
    for _ in 0..16 {
        let head = read_at(file, at, 16)?;
        let mut reader = Reader::new(&head);
        let (size, kind) = (reader.number(4)?, reader.take(4)?);
        let (skip, size) = match size {
            0 => return None,
            1 => (16, reader.number(8)?),
            size => (8, size),
        };
        if kind == b"meta" {
            let meta = read_at(file, at + skip, size.checked_sub(skip)?)?;
            let (place, length) = place_in_heif(&meta)?;
            let data = read_at(file, place, length)?;
            // First comes how much is before it.
            let before = Reader::new(&data).number(4)? as usize;
            return data.get(before.checked_add(4)?..).map(<[u8]>::to_vec);
        }
        at = at.checked_add(size.max(8))?;
    }
    None
}

/// The Exif as it is in a file, and whether that is only a part of it. Otherwise it is a TIFF, or a raw picture that is one.
pub fn raw(path: &Path) -> Option<(Vec<u8>, bool)> {
    let mut file = File::open(path).ok()?;
    let start = read_at(&mut file, 0, 12)?;
    if start.starts_with(b"\xff\xd8") {
        return Some((in_jpeg(&read_at(&mut file, 0, HEAD)?)?, true));
    }
    if start.starts_with(b"\x89PNG") {
        return Some((in_parts(&mut file, true)?, true));
    }
    if start.starts_with(b"RIFF") && start.ends_with(b"WEBP") {
        return Some((in_parts(&mut file, false)?, true));
    }
    if start.get(4..8) == Some(b"ftyp") {
        return Some((in_heif(&mut file)?, true));
    }
    let is_tiff = start.starts_with(b"II*\0") || start.starts_with(b"MM\0*");
    is_tiff
        .then(|| read_at(&mut file, 0, MOST))
        .flatten()
        .map(|data| (data, false))
}

struct Tiff<'a> {
    data: &'a [u8],
    is_little: bool,
}

/// One value, or several of the same type
#[derive(Clone, Copy)]
struct Entry {
    tag: u16,
    kind: u16,
    count: usize,
    /// Where they are
    at: usize,
}

impl<'a> Tiff<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let is_little = match data.get(..4)? {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        Some(Self { data, is_little })
    }

    fn short(&self, at: usize) -> Option<u16> {
        let bytes = *self.data.get(at..)?.first_chunk::<2>()?;
        Some(match self.is_little {
            true => u16::from_le_bytes(bytes),
            false => u16::from_be_bytes(bytes),
        })
    }

    fn long(&self, at: usize) -> Option<u32> {
        let bytes = *self.data.get(at..)?.first_chunk::<4>()?;
        Some(match self.is_little {
            true => u32::from_le_bytes(bytes),
            false => u32::from_be_bytes(bytes),
        })
    }

    fn first(&self) -> Option<usize> {
        Some(self.long(4)? as usize)
    }

    fn entries(&self, list: usize) -> Vec<Entry> {
        let count = usize::from(self.short(list).unwrap_or(0)).min(ENTRIES);
        let entry = |n: usize| {
            let at = list.checked_add(2 + n * 12)?;
            let (tag, kind) = (self.short(at)?, self.short(at + 2)?);
            let count = self.long(at + 4)? as usize;
            let size = match kind {
                3 | 8 => 2,
                4 | 9 | 11 => 4,
                5 | 10 | 12 => 8,
                _ => 1,
            };
            // What fits is right here.
            let at = match count.checked_mul(size)? <= 4 {
                true => at + 8,
                false => self.long(at + 8)? as usize,
            };
            Some(Entry {
                tag,
                kind,
                count,
                at,
            })
        };
        (0..count).map_while(entry).collect()
    }

    fn text(&self, entry: Entry) -> String {
        let end = entry.at.saturating_add(entry.count.min(256));
        let bytes = self.data.get(entry.at..end.min(self.data.len()));
        let bytes = bytes.unwrap_or_default();
        let text = bytes.split(|b| *b == 0).next().unwrap_or_default();
        let text = String::from_utf8_lossy(text);
        text.trim().replace(char::is_control, " ")
    }

    fn number(&self, entry: Entry, n: usize) -> Option<f64> {
        if n >= entry.count {
            return None;
        }
        let number = match entry.kind {
            1 | 7 => f64::from(*self.data.get(entry.at + n)?),
            3 => f64::from(self.short(entry.at + n * 2)?),
            4 => f64::from(self.long(entry.at + n * 4)?),
            5 | 10 => {
                let at = entry.at.checked_add(n * 8)?;
                let (above, below) = (self.long(at)?, self.long(at.checked_add(4)?)?);
                match entry.kind {
                    5 => f64::from(above) / f64::from(below),
                    _ => f64::from(above.cast_signed()) / f64::from(below.cast_signed()),
                }
            }
            _ => return None,
        };
        number.is_finite().then_some(number)
    }
}

/// `2024:06:12 14:03:22`. Cameras without a clock have zeros.
fn date(text: &str) -> Option<DateTime> {
    let mut numbers = text.split([':', ' ', '-', 'T', '.']);
    let mut next = || numbers.next()?.parse::<i16>().ok();
    let (year, month, day) = (next()?, next()?, next()?);
    let (hour, minute, second) = (
        next().unwrap_or(0),
        next().unwrap_or(0),
        next().unwrap_or(0),
    );
    let small = |n: i16| i8::try_from(n).ok();
    if !(1826..=9000).contains(&year) {
        return None;
    }
    DateTime::new(
        year,
        small(month)?,
        small(day)?,
        small(hour)?,
        small(minute)?,
        small(second)?,
        0,
    )
    .ok()
}

pub fn read(data: &[u8]) -> Facts {
    let mut facts = Facts::default();
    let Some(tiff) = Tiff::new(data) else {
        return facts;
    };
    let (mut maker, mut model, mut changed) = (String::new(), String::new(), None);
    let (mut more, mut place) = (None, None);
    for entry in tiff.first().map(|at| tiff.entries(at)).unwrap_or_default() {
        match entry.tag {
            0x010f => maker = tiff.text(entry),
            0x0110 => model = tiff.text(entry),
            0x0132 => changed = date(&tiff.text(entry)),
            0x8769 => more = tiff.number(entry, 0),
            0x8825 => place = tiff.number(entry, 0),
            _ => {}
        }
    }
    let list = |at: Option<f64>| at.map(|at| tiff.entries(at as usize)).unwrap_or_default();
    for entry in list(more) {
        let number = || tiff.number(entry, 0).filter(|n| *n > 0.0);
        match entry.tag {
            0x829a => facts.exposure = number(),
            0x829d => facts.aperture = number(),
            0x8827 => facts.iso = number().map(|n| n as u32),
            0x9003 => facts.taken = date(&tiff.text(entry)),
            0x920a => facts.focal = number(),
            0xa434 => facts.lens = tiff.text(entry),
            _ => {}
        }
    }
    // Programs change this one when they save a picture, so it is only better than nothing.
    facts.taken = facts.taken.or(changed);
    // Most models have the maker in their name already.
    let has_maker = model.to_lowercase().starts_with(&maker.to_lowercase());
    facts.camera = match has_maker || maker.is_empty() {
        true => model,
        false => format!("{maker} {model}").trim().to_owned(),
    };
    facts.spot = spot(&tiff, &list(place));
    facts
}

fn spot(tiff: &Tiff, entries: &[Entry]) -> Option<(f64, f64)> {
    let find = |tag| entries.iter().find(|e| e.tag == tag).copied();
    let angle = |of_side, tag, other: &str| {
        let entry = find(tag)?;
        let part = |n| tiff.number(entry, n).unwrap_or(0.0);
        let angle = tiff.number(entry, 0)? + part(1) / 60.0 + part(2) / 3600.0;
        let side = find(of_side).map(|e| tiff.text(e)).unwrap_or_default();
        Some(if side.eq_ignore_ascii_case(other) {
            -angle
        } else {
            angle
        })
    };
    let spot = (angle(1, 2, "S")?, angle(3, 4, "W")?);
    is_spot(spot).then_some(spot)
}

/// Whether it is somewhere. Those that didn't know it often have exactly 0.
pub fn is_spot((lat, lon): (f64, f64)) -> bool {
    lat.abs() <= 90.0 && lon.abs() <= 180.0 && (lat, lon) != (0.0, 0.0)
}

/// The same for a picture that was made from this one: it is upright, and the small picture in it isn't right any more.
pub fn for_copy(mut data: Vec<u8>) -> Option<Vec<u8>> {
    let (turned, next, is_little) = {
        let tiff = Tiff::new(&data)?;
        let list = tiff.first()?;
        let entries = tiff.entries(list);
        let turned = entries.iter().find(|e| e.tag == 0x0112).map(|e| e.at);
        let count = usize::from(tiff.short(list)?);
        (turned, list.checked_add(2 + count * 12)?, tiff.is_little)
    };
    if let Some(at) = turned {
        let upright = if is_little { [1, 0] } else { [0, 1] };
        data.get_mut(at..at.checked_add(2)?)?
            .copy_from_slice(&upright);
    }
    if let Some(next) = data.get_mut(next..next.checked_add(4)?) {
        next.fill(0);
    }
    Some(data)
}

/// Put it into a JPEG that has none. The same one, if it is too much for that.
pub fn put_into(jpeg: Vec<u8>, exif: &[u8]) -> Vec<u8> {
    let length = exif.len() + START.len() + 2;
    let Ok(length) = u16::try_from(length) else {
        return jpeg;
    };
    if !jpeg.starts_with(b"\xff\xd8") {
        return jpeg;
    }
    let length = length.to_be_bytes();
    let parts: [&[u8]; 5] = [b"\xff\xd8\xff\xe1", &length, START, exif, &jpeg[2..]];
    parts.concat()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// One with a date, a place in the southwest and so on. Offsets are counted by hand below.
    pub fn sample() -> Vec<u8> {
        let mut data = b"II*\0\x08\0\0\0".to_vec();
        // Everything that doesn't fit into an entry is after the lists.
        let lists = 8 + (2 + 5 * 12 + 4) + (2 + 5 * 12 + 4) + (2 + 4 * 12 + 4);
        let mut extra: Vec<u8> = Vec::new();
        let mut entry = |data: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: &[u8]| {
            data.extend(tag.to_le_bytes());
            data.extend(kind.to_le_bytes());
            data.extend(count.to_le_bytes());
            if value.len() <= 4 {
                let mut inline = [0; 4];
                inline[..value.len()].copy_from_slice(value);
                data.extend(inline);
            } else {
                data.extend(((lists + extra.len()) as u32).to_le_bytes());
                extra.extend(value);
            }
        };
        let numbers =
            |all: &[u32]| -> Vec<u8> { all.iter().flat_map(|n| n.to_le_bytes()).collect() };
        let more = 8 + 66u32;
        let place = more + 66;
        data.extend(5u16.to_le_bytes());
        entry(&mut data, 0x010f, 2, 5, b"Acme\0");
        entry(&mut data, 0x0110, 2, 7, b"Snap 2\0");
        entry(&mut data, 0x0112, 3, 1, &[6, 0]);
        entry(&mut data, 0x8769, 4, 1, &numbers(&[more]));
        entry(&mut data, 0x8825, 4, 1, &numbers(&[place]));
        // There is a small picture.
        data.extend(77u32.to_le_bytes());
        data.extend(5u16.to_le_bytes());
        entry(&mut data, 0x829a, 5, 1, &numbers(&[1, 250]));
        entry(&mut data, 0x829d, 5, 1, &numbers(&[18, 10]));
        entry(&mut data, 0x8827, 3, 1, &[100, 0]);
        entry(&mut data, 0x9003, 2, 20, b"2024:06:12 14:03:22\0");
        entry(&mut data, 0x920a, 5, 1, &numbers(&[35, 1]));
        data.extend([0; 4]);
        data.extend(4u16.to_le_bytes());
        entry(&mut data, 1, 2, 2, b"S\0");
        entry(&mut data, 2, 5, 3, &numbers(&[22, 1, 57, 1, 36, 1]));
        entry(&mut data, 3, 2, 2, b"W\0");
        entry(&mut data, 4, 5, 3, &numbers(&[43, 1, 12, 1, 0, 1]));
        data.extend([0; 4]);
        assert_eq!(data.len(), lists);
        data.extend(extra);
        data
    }

    fn file(name: &str, data: &[u8]) -> (std::path::PathBuf, std::path::PathBuf) {
        let folder = std::env::temp_dir().join(format!("byo-exif-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, data).unwrap();
        (folder, path)
    }

    fn check(name: &str, data: &[u8]) {
        let (folder, path) = file(name, data);
        assert_eq!(raw(&path), Some((sample(), true)), "{name}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn all_of_it() {
        let facts = read(&sample());
        assert_eq!(facts.camera, "Acme Snap 2");
        assert_eq!(facts.taken, Some("2024-06-12T14:03:22".parse().unwrap()));
        assert_eq!((facts.iso, facts.focal), (Some(100), Some(35.0)));
        assert_eq!((facts.exposure, facts.aperture), (Some(0.004), Some(1.8)));
        let (lat, lon) = facts.spot.unwrap();
        assert!((lat + 22.96).abs() < 1e-6 && (lon + 43.2).abs() < 1e-6);
    }

    #[test]
    fn dates() {
        assert_eq!(date("0000:00:00 00:00:00"), None);
        assert_eq!(date("2024:13:01 00:00:00"), None);
        assert_eq!(date("    :  :     :  :  "), None);
        assert!(date("2024:06:12").is_some());
    }

    /// Whatever is cut off or changed, nothing panics.
    #[test]
    fn broken() {
        let good = sample();
        for end in 0..good.len() {
            read(&good[..end]);
            for_copy(good[..end].to_vec());
        }
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] = 0xff;
            read(&bad);
            for_copy(bad);
        }
    }

    #[test]
    fn where_it_is() {
        let exif = sample();
        let jpeg = put_into(b"\xff\xd8\xff\xda\0\x02".to_vec(), &exif);
        check("a.jpg", &jpeg);
        let length = exif.len() as u32;
        let other = b"\0\0\0\x03abcdxyz\0\0\0\0";
        let parts: [&[u8]; 5] = [
            b"\x89PNG\r\n\x1a\n",
            other,
            &length.to_be_bytes(),
            b"eXIf",
            &exif,
        ];
        check("a.png", &parts.concat());
        // An odd length, so there is one more byte
        let other = b"VP8 \x03\0\0\0xyz\0";
        let parts: [&[u8]; 5] = [
            b"RIFF\0\0\0\0WEBP",
            other,
            b"EXIF",
            &length.to_le_bytes(),
            &exif,
        ];
        check("a.webp", &parts.concat());
        let nothing = file("b.png", b"\x89PNG\r\n\x1a\n\0\0\0\0IEND\0\0\0\0");
        assert_eq!(raw(&nothing.1), None);
        std::fs::remove_dir_all(nothing.0).unwrap();
    }

    #[test]
    fn in_a_heif_file() {
        let boxed = |kind: &[u8], data: &[u8]| {
            let length = (data.len() as u32 + 8).to_be_bytes();
            [&length[..], kind, data].concat()
        };
        let exif = [&b"\0\0\0\x06Exif\0\0"[..], &sample()].concat();
        let info = |id: u8, kind: &[u8]| {
            boxed(
                b"infe",
                &[&[2, 0, 0, 0, 0, id, 0, 0][..], kind, b"\0"].concat(),
            )
        };
        let infos = [
            &[0, 0, 0, 0, 0, 2][..],
            &info(1, b"hvc1"),
            &info(2, b"Exif"),
        ]
        .concat();
        let place = |id: u8, offset: u32, length: u32| {
            let head = [0, id, 0, 0, 0, 1];
            [&head[..], &offset.to_be_bytes(), &length.to_be_bytes()].concat()
        };
        let meta = |offset: u32| {
            let head = [0, 0, 0, 0, 0x44, 0, 0, 2];
            let places = [
                &head[..],
                &place(1, 0, 5),
                &place(2, offset, exif.len() as u32),
            ];
            let parts = [boxed(b"iinf", &infos), boxed(b"iloc", &places.concat())];
            boxed(b"meta", &[&[0; 4][..], &parts.concat()].concat())
        };
        let kind = boxed(b"ftyp", b"heic\0\0\0\0");
        let offset = (kind.len() + meta(0).len() + 8) as u32;
        let all = [kind, meta(offset), boxed(b"mdat", &exif)].concat();
        check("a.heic", &all);
    }

    #[test]
    fn for_a_picture_made_from_it() {
        let copy = for_copy(sample()).unwrap();
        let tiff = Tiff::new(&copy).unwrap();
        let entries = tiff.entries(8);
        let turned = entries.iter().find(|e| e.tag == 0x0112).unwrap();
        assert_eq!(tiff.number(*turned, 0), Some(1.0));
        assert_eq!(tiff.long(8 + 62), Some(0));
        assert_eq!(read(&copy), read(&sample()));
        // It is too long for a JPEG.
        assert_eq!(put_into(b"\xff\xd8x".to_vec(), &[0; 70_000]), b"\xff\xd8x");
    }
}
