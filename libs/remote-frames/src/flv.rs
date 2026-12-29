//! Takes H.264 out of FLV. That is what `ffmpeg` writes for us, as each picture begins with how long it is there, so one knows
//! at once when all of it has come.
//!
//! What comes out is as decoders like it (“Annex B”), with a delimiter after each picture, so that it doesn't wait for the next
//! one.

use crate::bytes::Broken;

/// More than any picture has. A file that begins like that isn't one.
const LARGEST: usize = 16 << 20;

const VIDEO: u8 = 9;
const START: [u8; 4] = [0, 0, 0, 1];
const DELIMITER: [u8; 6] = [0, 0, 0, 1, 9, 0xf0];

#[derive(Default)]
pub struct Flv {
    buffer: Vec<u8>,
    is_begun: bool,
    /// What a decoder has to know before the first picture
    settings: Vec<u8>,
}

impl Flv {
    /// Returns the pictures that are complete.
    pub fn feed(&mut self, data: &[u8]) -> Result<Vec<Vec<u8>>, Broken> {
        self.buffer.extend_from_slice(data);
        let mut at = 0;
        if !self.is_begun {
            let Some(head) = self.buffer.first_chunk::<13>() else {
                return Ok(Vec::new());
            };
            if &head[..3] != b"FLV" || head[5..9] != [0, 0, 0, 9] {
                return Err(Broken("this isn't FLV"));
            }
            self.is_begun = true;
            at = 13;
        }
        let mut all = Vec::new();
        loop {
            let rest = &self.buffer[at..];
            let Some(head) = rest.first_chunk::<11>() else {
                break;
            };
            let length = big_endian(&head[1..4]);
            if length > LARGEST {
                return Err(Broken("the picture is too large"));
            }
            // How long it was comes after it once more.
            if rest.len() < 11 + length + 4 {
                break;
            }
            let body = &rest[11..11 + length];
            at += 11 + length + 4;
            if head[0] & 31 == VIDEO {
                all.extend(take(body, &mut self.settings)?);
            }
        }
        self.buffer.drain(..at);
        Ok(all)
    }
}

fn big_endian(bytes: &[u8]) -> usize {
    bytes.iter().fold(0, |sum, b| sum << 8 | usize::from(*b))
}

fn take(body: &[u8], settings: &mut Vec<u8>) -> Result<Option<Vec<u8>>, Broken> {
    let short = Broken("the picture is too short");
    let [kind, what, _, _, _, data @ ..] = body else {
        return Err(short);
    };
    if kind & 15 != 7 {
        return Err(Broken("this isn't H.264"));
    }
    match what {
        0 => {
            *settings = read_settings(data).ok_or(short)?;
            Ok(None)
        }
        1 => {
            let mut out = Vec::with_capacity(data.len() + settings.len() + 32);
            if kind >> 4 == 1 {
                out.extend_from_slice(settings);
            }
            let mut rest = data;
            while !rest.is_empty() {
                let (length, after) = rest.split_first_chunk::<4>().ok_or(short)?;
                let length = big_endian(length);
                let unit = after.get(..length).ok_or(short)?;
                out.extend(START);
                out.extend_from_slice(unit);
                rest = &after[length..];
            }
            out.extend(DELIMITER);
            Ok(Some(out))
        }
        // The end
        _ => Ok(None),
    }
}

/// Two lists of units, each with its length before it
fn read_settings(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 5;
    for mask in [31, 255] {
        let count = data.get(at)? & mask;
        at += 1;
        for _ in 0..count {
            let length = big_endian(data.get(at..at + 2)?);
            at += 2;
            out.extend(START);
            out.extend_from_slice(data.get(at..at + length)?);
            at += length;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(kind: u8, body: &[u8]) -> Vec<u8> {
        let length = (body.len() as u32).to_be_bytes();
        let mut all = vec![kind, length[1], length[2], length[3]];
        all.extend([0; 7]);
        all.extend(body);
        all.extend((body.len() as u32 + 11).to_be_bytes());
        all
    }

    fn file() -> Vec<u8> {
        let mut all = b"FLV\x01\x01\0\0\0\x09\0\0\0\0".to_vec();
        all.extend(tag(18, b"whatever"));
        // Settings: one unit of 3 bytes, and one of 2
        let settings = [
            0x17, 0, 0, 0, 0, 1, 66, 0, 30, 255, 0xe1, 0, 3, 7, 8, 9, 1, 0, 2, 5, 6,
        ];
        all.extend(tag(9, &settings));
        all.extend(tag(9, &[0x17, 1, 0, 0, 0, 0, 0, 0, 2, 1, 2, 0, 0, 0, 1, 3]));
        all.extend(tag(9, &[0x27, 1, 0, 0, 0, 0, 0, 0, 1, 4]));
        all.extend(tag(9, &[0x17, 2, 0, 0, 0]));
        all
    }

    fn expected() -> Vec<Vec<u8>> {
        let end = [0, 0, 0, 1, 9, 0xf0];
        let mut first = vec![0, 0, 0, 1, 7, 8, 9, 0, 0, 0, 1, 5, 6];
        first.extend([0, 0, 0, 1, 1, 2, 0, 0, 0, 1, 3]);
        first.extend(end);
        let mut second = vec![0, 0, 0, 1, 4];
        second.extend(end);
        vec![first, second]
    }

    #[test]
    fn in_any_parts() {
        let file = file();
        for size in [1, 7, 30, file.len()] {
            let mut flv = Flv::default();
            let parts = file.chunks(size).map(|part| flv.feed(part).unwrap());
            assert_eq!(parts.flatten().collect::<Vec<_>>(), expected(), "{size}");
        }
    }

    #[test]
    fn half_of_one_is_none() {
        let file = file();
        let mut flv = Flv::default();
        // Without the last byte of the second picture, and the end
        let end = file.len() - (11 + 5 + 4) - 1;
        assert_eq!(flv.feed(&file[..end]).unwrap(), expected()[..1]);
    }

    #[test]
    fn damaged() {
        assert!(Flv::default().feed(&[b'x'; 20]).is_err());
        let file = file();
        for at in 0..file.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut file = file.clone();
                file[at] = value;
                let _ = Flv::default().feed(&file);
            }
        }
    }
}
