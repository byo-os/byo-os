//! Writing a photo: a JPEG that says when it was taken, and with what.

use byo_kit::tr;
use std::path::{Path, PathBuf};

use byo_cameras::frame::Frame;
use byo_capture::names;
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use jiff::Zoned;

/// One can't see what is lost.
const QUALITY: u8 = 93;

/// What is in a list of Exif
enum Value {
    Text(String),
    Number(u32),
    /// Another list, which is after all of this one
    List(Vec<(u16, Value)>),
}

/// Text as Exif has it, which has only ASCII
fn plain(text: &str) -> String {
    let char = |c: char| {
        if c.is_ascii() && !c.is_control() {
            c
        } else {
            '?'
        }
    };
    text.chars().map(char).take(200).collect()
}

/// A list that begins at `start`, with everything that is in it. The tags have to be in order.
fn list(entries: Vec<(u16, Value)>, start: usize) -> Vec<u8> {
    let mut data = (entries.len() as u16).to_le_bytes().to_vec();
    let mut after: Vec<u8> = Vec::new();
    let after_start = start + 2 + entries.len() * 12 + 4;
    for (tag, value) in entries {
        data.extend(tag.to_le_bytes());
        let mut entry = |kind: u16, count: u32, value: [u8; 4]| {
            data.extend(kind.to_le_bytes());
            data.extend(count.to_le_bytes());
            data.extend(value);
        };
        let place = ((after_start + after.len()) as u32).to_le_bytes();
        match value {
            Value::Number(number) => entry(4, 1, number.to_le_bytes()),
            Value::Text(text) => {
                let mut text = text.into_bytes();
                text.push(0);
                let count = text.len() as u32;
                if text.len() <= 4 {
                    text.resize(4, 0);
                    entry(2, count, [text[0], text[1], text[2], text[3]]);
                } else {
                    entry(2, count, place);
                    after.extend(text);
                }
            }
            Value::List(entries) => {
                entry(4, 1, place);
                let start = after_start + after.len();
                after.extend(list(entries, start));
            }
        }
        // Everything begins at an even place.
        if after.len() % 2 == 1 {
            after.push(0);
        }
    }
    data.extend([0; 4]);
    data.extend(after);
    data
}

fn exif(frame: &Frame, time: &Zoned, camera: &str) -> Vec<u8> {
    let date = time.strftime("%Y:%m:%d %H:%M:%S").to_string();
    let more = vec![
        (0x9003, Value::Text(date.clone())),
        (0x9004, Value::Text(date.clone())),
        (0x9010, Value::Text(time.strftime("%:z").to_string())),
        (0x9011, Value::Text(time.strftime("%:z").to_string())),
        (0xa002, Value::Number(frame.width as u32)),
        (0xa003, Value::Number(frame.height as u32)),
    ];
    let all = vec![
        (0x0110, Value::Text(plain(camera))),
        (0x0131, Value::Text("BYO/OS Camera".to_owned())),
        (0x0132, Value::Text(date)),
        (0x8769, Value::List(more)),
    ];
    [b"II*\0\x08\0\0\0".to_vec(), list(all, 8)].concat()
}

/// The bytes of the file
fn encode(frame: &Frame, time: &Zoned, camera: &str) -> Result<Vec<u8>, String> {
    let mut jpeg = Vec::new();
    let (width, height) = (frame.width as u32, frame.height as u32);
    JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
        .encode(&frame.to_rgb(), width, height, ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    let exif = exif(frame, time, camera);
    let length = (exif.len() + 8) as u16;
    // It has to be the first thing in there, after the two bytes that say that it is a JPEG.
    let parts: [&[u8]; 5] = [
        b"\xff\xd8\xff\xe1",
        &length.to_be_bytes(),
        b"Exif\0\0",
        &exif,
        jpeg.get(2..).unwrap_or_default(),
    ];
    Ok(parts.concat())
}

/// Save it in a folder, which is made if it isn't there. Returns where it is.
pub fn save(frame: &Frame, folder: &Path, time: &Zoned, camera: &str) -> Result<PathBuf, String> {
    let data = encode(frame, time, camera)?;
    names::save(folder, &names::title(tr!("Photo"), time), "jpg", &data).map_err(|e| {
        tr!(
            "Can’t write to “{folder}”: {error}",
            folder = folder.display(),
            error = e
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time() -> Zoned {
        let time = jiff::civil::date(2026, 5, 4).at(14, 3, 9, 0);
        time.to_zoned(jiff::tz::TimeZone::fixed(jiff::tz::offset(2)))
            .unwrap()
    }

    #[test]
    fn it_says_when_and_with_what() {
        let frame = Frame::plain(16, 8, [100, 128, 128]);
        let data = encode(&frame, &time(), "Kamera Müller").unwrap();
        let has = |text: &[u8]| data.windows(text.len()).any(|w| w == text);
        assert!(data.starts_with(b"\xff\xd8\xff\xe1"));
        assert!(has(b"2026:05:04 14:03:09\0") && has(b"+02:00\0"));
        assert!(has(b"Kamera M?ller\0"));
        // The length is that of the part with it, so what follows is the next one.
        let length = usize::from(u16::from_be_bytes([data[4], data[5]]));
        assert_eq!(data[4 + length], 0xff);
        // The part with the date begins where the last entry of the first list says.
        let exif = &data[12..];
        let last = &exif[8 + 2 + 3 * 12..][..12];
        assert_eq!(last[..2], 0x8769_u16.to_le_bytes());
        let at = u32::from_le_bytes([last[8], last[9], last[10], last[11]]) as usize;
        assert_eq!(exif[at..at + 4], [6, 0, 0x03, 0x90]);
    }

    #[test]
    fn files() {
        let folder = std::env::temp_dir().join(format!("byo-camera-photo-{}", std::process::id()));
        let frame = Frame::plain(16, 8, [100, 128, 128]);
        let path = save(&frame, &folder.join("Camera"), &time(), "A").unwrap();
        assert!(path.ends_with("Camera/Photo 2026-05-04 at 14.03.09.jpg"));
        let read = Frame::from_jpeg(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!((read.width, read.height), (16, 8));
        let second = save(&frame, &folder.join("Camera"), &time(), "A").unwrap();
        assert_ne!(path, second);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
