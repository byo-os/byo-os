//! When and where a video was recorded, and how long it is, from the `moov` box of MP4 and MOV files.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use crate::exif::is_spot;

/// What is larger than that has a list of all frames of a very long video.
const MOST: u64 = 32 * 1024 * 1024;

/// Seconds from 1904, which these files count from, to 1970
const EPOCH: i64 = 2_082_844_800;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Facts {
    pub taken: Option<DateTime>,
    pub spot: Option<(f64, f64)>,
    pub seconds: Option<u32>,
}

impl Facts {
    pub fn of(path: &Path) -> Self {
        let moov = File::open(path).ok().and_then(|mut file| moov(&mut file));
        moov.map(|data| read(&data, &TimeZone::system()))
            .unwrap_or_default()
    }
}

/// The type of a box, where its content begins, and how long that is
fn head(data: &[u8]) -> Option<([u8; 4], u64, u64)> {
    let size = u32::from_be_bytes(*data.first_chunk::<4>()?);
    let kind = *data.get(4..)?.first_chunk::<4>()?;
    match size {
        1 => {
            let size = u64::from_be_bytes(*data.get(8..)?.first_chunk::<8>()?);
            Some((kind, 16, size.checked_sub(16)?))
        }
        size => Some((kind, 8, u64::from(size).checked_sub(8)?)),
    }
}

fn moov(file: &mut File) -> Option<Vec<u8>> {
    let mut at = 0u64;
    for _ in 0..256 {
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut start = Vec::new();
        file.by_ref().take(16).read_to_end(&mut start).ok()?;
        let (kind, skip, length) = head(&start)?;
        if at == 0 && !matches!(&kind, b"ftyp" | b"moov" | b"wide" | b"mdat" | b"free") {
            return None;
        }
        at = at.checked_add(skip)?;
        if &kind == b"moov" {
            if length > MOST {
                return None;
            }
            file.seek(SeekFrom::Start(at)).ok()?;
            let mut data = Vec::new();
            file.take(length).read_to_end(&mut data).ok()?;
            return Some(data);
        }
        at = at.checked_add(length)?;
    }
    None
}

fn read(moov: &[u8], zone: &TimeZone) -> Facts {
    let mut facts = Facts::default();
    let mut rest = moov;
    while let Some((kind, skip, length)) = head(rest) {
        let Some(inside) = rest.get(skip as usize..) else {
            break;
        };
        let length = usize::try_from(length)
            .unwrap_or(usize::MAX)
            .min(inside.len());
        if &kind == b"mvhd"
            && let Some((taken, seconds)) = movie_head(&inside[..length])
        {
            facts.seconds = seconds;
            facts.taken = taken.map(|t| zone.to_datetime(t));
        }
        rest = &inside[length..];
    }
    facts.spot = spot(moov);
    facts
}

/// When it was made, and how many seconds it has
fn movie_head(data: &[u8]) -> Option<(Option<Timestamp>, Option<u32>)> {
    let wide = data.first()? == &1;
    let number = |at: usize, is_wide: bool| -> Option<u64> {
        let data = data.get(at..)?;
        Some(match is_wide {
            true => u64::from_be_bytes(*data.first_chunk()?),
            false => u64::from(u32::from_be_bytes(*data.first_chunk()?)),
        })
    };
    let (made, scale, length) = match wide {
        true => (number(4, true)?, number(20, false)?, number(24, true)?),
        false => (number(4, false)?, number(12, false)?, number(16, false)?),
    };
    // Many programs leave the date empty, and some count from 1970.
    let made = i64::try_from(made).ok().filter(|made| *made > EPOCH);
    let made = made.and_then(|made| Timestamp::from_second(made - EPOCH).ok());
    let seconds = length.checked_div(scale);
    let seconds = seconds
        .and_then(|s| u32::try_from(s).ok())
        .filter(|s| *s < 1_000_000);
    Some((made, seconds))
}

/// `+38.7223-009.1393+012.3/`, in one of the two places where phones have it
fn spot(moov: &[u8]) -> Option<(f64, f64)> {
    let find = |name: &[u8]| {
        let name = name.to_vec();
        let places = moov.windows(name.len()).enumerate();
        places.filter(move |(_, w)| *w == name).map(|(at, _)| at)
    };
    // After the name, there are how long it is and the language, or the type and the language.
    let old = find(b"\xa9xyz").map(|at| at + 8);
    let new = find(b"data").map(|at| at + 12);
    let read = |at: usize| {
        let text = moov.get(at..moov.len().min(at + 40))?;
        let end = text
            .iter()
            .position(|b| !matches!(b, b'0'..=b'9' | b'+' | b'-' | b'.'))?;
        spot_in(std::str::from_utf8(&text[..end]).ok()?)
    };
    old.chain(new).find_map(read)
}

fn spot_in(text: &str) -> Option<(f64, f64)> {
    let signs = text.match_indices(['+', '-']).map(|(at, _)| at);
    let signs: Vec<_> = signs.collect();
    let (first, second) = (*signs.first()?, *signs.get(1)?);
    let end = signs.get(2).copied().unwrap_or(text.len());
    let (lat, lon) = (&text[first..second], &text[second..end]);
    if first != 0 || !lat.contains('.') || !lon.contains('.') {
        return None;
    }
    let spot = (lat.parse().ok()?, lon.parse().ok()?);
    is_spot(spot).then_some(spot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8], data: &[u8]) -> Vec<u8> {
        let length = (data.len() as u32 + 8).to_be_bytes();
        [&length[..], kind, data].concat()
    }

    fn mvhd(made: u32) -> Vec<u8> {
        let numbers = [0, made, 0, 600, 600 * 75].map(u32::to_be_bytes);
        boxed(b"mvhd", numbers.as_flattened())
    }

    #[test]
    fn a_video() {
        let time: Timestamp = "2024-06-12T14:03:22Z".parse().unwrap();
        let made = (time.as_second() + EPOCH) as u32;
        let place = boxed(b"\xa9xyz", b"\0\x12\x15\xc7+38.7223-009.1393/");
        let moov = [mvhd(made), boxed(b"udta", &place)].concat();
        let facts = read(&moov, &TimeZone::UTC);
        assert_eq!(facts.taken, Some("2024-06-12T14:03:22".parse().unwrap()));
        assert_eq!(facts.seconds, Some(75));
        assert_eq!(facts.spot, Some((38.7223, -9.1393)));

        let folder = std::env::temp_dir().join(format!("byo-movie-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.mp4");
        // It is often at the end.
        let all = [
            boxed(b"ftyp", b"isom"),
            boxed(b"mdat", b"abc"),
            boxed(b"moov", &moov),
        ];
        std::fs::write(&path, all.concat()).unwrap();
        assert_eq!(Facts::of(&path).seconds, Some(75));
        std::fs::write(&path, b"something else that is long enough").unwrap();
        assert_eq!(Facts::of(&path), Facts::default());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_video_of_another_phone() {
        let place = boxed(b"data", b"\0\0\0\x01\0\0\0\0-22.9068-043.1729+004.000/");
        let facts = read(&[mvhd(0), boxed(b"meta", &place)].concat(), &TimeZone::UTC);
        assert_eq!(
            (facts.taken, facts.spot),
            (None, Some((-22.9068, -43.1729)))
        );
    }

    #[test]
    fn places() {
        assert_eq!(spot_in("+1.5+2.5"), Some((1.5, 2.5)));
        for wrong in [
            "",
            "+",
            "1.5+2.5",
            "+12+13",
            "+99.5+1.5",
            "+0.0+0.0",
            "+1.5",
        ] {
            assert_eq!(spot_in(wrong), None, "{wrong}");
        }
    }
}
