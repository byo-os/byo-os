//! A Matroska file of raw pictures and sound, which `ffmpeg` reads while it is written.
//!
//! Each picture says when it was on the screen. So there are only as many as there were changes,
//! and nothing gets out of step if some come late, or if the recording pauses. The formats that
//! only have pictures one after the other can't do that.

use std::io::{self, Write};

pub const PICTURES: u8 = 1;
pub const SOUND: u8 = 2;

pub const RATE: u32 = 48_000;

fn element(id: &[u8], data: &[u8]) -> Vec<u8> {
    let size = (1_u64 << 56) | data.len() as u64;
    [id, &size.to_be_bytes(), data].concat()
}

fn number(id: &[u8], n: u64) -> Vec<u8> {
    let bytes = n.to_be_bytes();
    let first = bytes.iter().position(|b| *b != 0).unwrap_or(7);
    element(id, &bytes[first..])
}

/// How the pixels of pictures are in memory
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pixels {
    /// Blue, green, red and something else, as on the screen
    Bgra,
    /// How bright all are, and then the colors for each four of them, as cameras have it (BT.601). `is_full` if black is 0 and
    /// white 255, instead of 16 and 235
    Yuv420 { is_full: bool },
}

/// What is at the start, for pictures of this size, and sound with two channels
pub fn header(width: u32, height: u32, has_sound: bool) -> Vec<u8> {
    header_of(Pixels::Bgra, width, height, has_sound)
}

/// The same for other pixels
pub fn header_of(pixels: Pixels, width: u32, height: u32, has_sound: bool) -> Vec<u8> {
    let head = [
        number(&[0x42, 0x86], 1),
        number(&[0x42, 0xf7], 1),
        number(&[0x42, 0xf2], 4),
        number(&[0x42, 0xf3], 8),
        element(&[0x42, 0x82], b"matroska"),
        number(&[0x42, 0x87], 4),
        number(&[0x42, 0x85], 2),
    ];
    let info = [
        // Times are in milliseconds.
        number(&[0x2a, 0xd7, 0xb1], 1_000_000),
        element(&[0x4d, 0x80], b"byo-capture"),
        element(&[0x57, 0x41], b"byo-capture"),
    ];
    let (name, color) = match pixels {
        Pixels::Bgra => (b"BGRA", Vec::new()),
        Pixels::Yuv420 { is_full } => {
            let color = [
                number(&[0x55, 0xb1], 6),
                number(&[0x55, 0xb9], if is_full { 2 } else { 1 }),
            ];
            (b"I420", element(&[0x55, 0xb0], &color.concat()))
        }
    };
    let video = [
        number(&[0xb0], width.into()),
        number(&[0xba], height.into()),
        element(&[0x2e, 0xb5, 0x24], name),
        color,
    ];
    let pictures = [
        number(&[0xd7], PICTURES.into()),
        number(&[0x73, 0xc5], PICTURES.into()),
        number(&[0x83], 1),
        number(&[0x9c], 0),
        element(&[0x86], b"V_UNCOMPRESSED"),
        element(&[0xe0], &video.concat()),
    ];
    let mut tracks = element(&[0xae], &pictures.concat());
    if has_sound {
        let audio = [
            element(&[0xb5], &f64::from(RATE).to_be_bytes()),
            number(&[0x9f], 2),
            number(&[0x62, 0x64], 16),
        ];
        let sound = [
            number(&[0xd7], SOUND.into()),
            number(&[0x73, 0xc5], SOUND.into()),
            number(&[0x83], 2),
            number(&[0x9c], 0),
            element(&[0x86], b"A_PCM/INT/LIT"),
            element(&[0xe1], &audio.concat()),
        ];
        tracks.extend(element(&[0xae], &sound.concat()));
    }
    [
        element(&[0x1a, 0x45, 0xdf, 0xa3], &head.concat()),
        // Nobody knows how long it will be.
        vec![0x18, 0x53, 0x80, 0x67, 1, 255, 255, 255, 255, 255, 255, 255],
        element(&[0x15, 0x49, 0xa9, 0x66], &info.concat()),
        element(&[0x16, 0x54, 0xae, 0x6b], &tracks),
    ]
    .concat()
}

/// Write a picture, or a piece of sound, that begins at a time in milliseconds.
pub fn block(out: &mut impl Write, track: u8, time: u64, data: &[u8]) -> io::Result<()> {
    let time = number(&[0xe7], time);
    // The track, how long after that time, and that nothing else is needed to show it
    let start = [0x80 | track, 0, 0, 0x80];
    let size = |n: usize| ((1_u64 << 56) | n as u64).to_be_bytes();
    let length = start.len() + data.len();
    let mut head = vec![0x1f, 0x43, 0xb6, 0x75];
    head.extend(size(time.len() + 1 + 8 + length));
    head.extend(time);
    head.push(0xa3);
    head.extend(size(length));
    head.extend(start);
    // Pictures are large, so they aren't copied for this.
    out.write_all(&head)?;
    out.write_all(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The elements in some data, and what is in each
    fn elements(mut data: &[u8]) -> Vec<(Vec<u8>, &[u8])> {
        let mut found = Vec::new();
        while !data.is_empty() {
            let id = data[0].leading_zeros() as usize + 1;
            let size: [u8; 8] = data[id..id + 8].try_into().unwrap();
            assert_eq!(size[0], 1, "all have the same length");
            let size = u64::from_be_bytes(size) & ((1 << 56) - 1);
            let start = id + 8;
            let end = match size == (1 << 56) - 1 {
                true => start,
                false => start + size as usize,
            };
            found.push((data[..id].to_vec(), &data[start..end]));
            data = &data[end..];
        }
        found
    }

    #[test]
    fn numbers_are_short() {
        assert_eq!(number(&[0xd7], 0), [0xd7, 1, 0, 0, 0, 0, 0, 0, 1, 0]);
        assert_eq!(number(&[0xd7], 300), [0xd7, 1, 0, 0, 0, 0, 0, 0, 2, 1, 44]);
    }

    #[test]
    fn it_has_its_parts() {
        let data = header(640, 480, true);
        let all = elements(&data);
        assert_eq!(all.len(), 4);
        assert_eq!(all[1].0, [0x18, 0x53, 0x80, 0x67]);
        let tracks = elements(all[3].1);
        assert_eq!(tracks.len(), 2);
        let names: Vec<_> = tracks
            .iter()
            .map(|t| elements(t.1).into_iter().find(|e| e.0 == [0x86]).unwrap().1)
            .collect();
        assert_eq!(names, [&b"V_UNCOMPRESSED"[..], &b"A_PCM/INT/LIT"[..]]);
        let silent = header(640, 480, false);
        assert_eq!(elements(elements(&silent)[3].1).len(), 1);
    }

    #[test]
    fn pixels_of_cameras() {
        let data = header_of(Pixels::Yuv420 { is_full: true }, 640, 480, false);
        let has = |part: &[u8]| data.windows(part.len()).any(|w| w == part);
        assert!(has(b"I420") && has(&number(&[0x55, 0xb9], 2)));
        let screen = header(640, 480, false);
        assert!(!screen.windows(2).any(|w| w == [0x55, 0xb0]));
    }

    #[test]
    fn blocks_have_times() {
        let mut data = Vec::new();
        block(&mut data, SOUND, 1234, &[7, 8, 9]).unwrap();
        block(&mut data, PICTURES, 1300, &[1]).unwrap();
        let clusters = elements(&data);
        assert_eq!(clusters.len(), 2);
        let parts = elements(clusters[0].1);
        assert_eq!(parts[0], (vec![0xe7], &1234_u16.to_be_bytes()[..]));
        assert_eq!(parts[1], (vec![0xa3], &[0x82, 0, 0, 0x80, 7, 8, 9][..]));
    }
}
