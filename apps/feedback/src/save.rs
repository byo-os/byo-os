//! Reports as files: Markdown, or a zip archive with that and a screenshot.

use byo_kit::tr;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;

/// Larger files aren't screenshots.
const MOST: u64 = 100 << 20;

/// The first day that zip archives know, 1980-01-01. When it was is nobody's business.
const DAY: u16 = 0x0021;

/// Names are in UTF-8.
const FLAGS: u16 = 0x0800;

/// Which pictures can be in a report. Files say what they are by their names here.
pub const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

/// Returns what to tell people if it doesn't work.
pub fn write(path: &Path, text: &str, picture: Option<&Path>) -> Result<(), String> {
    let data = match picture {
        Some(picture) => {
            let kind = kind_of(picture).ok_or(tr!("The screenshot isn’t an image."))?;
            let data = read(picture).map_err(|e| match e.kind() {
                ErrorKind::NotFound => tr!("The screenshot no longer exists."),
                ErrorKind::FileTooLarge => tr!("The screenshot is too large."),
                _ => tr!("The screenshot can’t be opened."),
            })?;
            let name = format!("Screenshot.{kind}");
            let files = [("Feedback.md", text.as_bytes()), (name.as_str(), &data[..])];
            zip(&files)
        }
        None => text.as_bytes().to_vec(),
    };
    let result = File::create(path).and_then(|mut file| file.write_all(&data));
    result.map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => {
            tr!("You don’t have permission to save in this folder.").into()
        }
        ErrorKind::StorageFull => tr!("There isn’t enough space to save the report.").into(),
        _ => tr!("The report couldn’t be saved: {error}", error = e),
    })
}

pub fn kind_of(picture: &Path) -> Option<&'static str> {
    let end = picture.extension()?.to_str()?;
    let mut kinds = PICTURES.iter();
    kinds.find(|k| k.eq_ignore_ascii_case(end)).copied()
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?.take(MOST + 1).read_to_end(&mut data)?;
    match data.len() as u64 > MOST {
        true => Err(ErrorKind::FileTooLarge.into()),
        false => Ok(data),
    }
}

/// An archive with these files as they are. Pictures wouldn't get smaller anyway.
fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut list): (Vec<u8>, Vec<u8>) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let start = out.len() as u32;
        let mut about: Vec<u8> = Vec::new();
        for part in [20, FLAGS, 0, 0, DAY] {
            about.extend(u16::to_le_bytes(part));
        }
        for part in [crc32(data), data.len() as u32, data.len() as u32] {
            about.extend(part.to_le_bytes());
        }
        about.extend((name.len() as u16).to_le_bytes());
        // Nothing else about it
        about.extend([0; 2]);
        out.extend(b"PK\x03\x04");
        out.extend(&about);
        out.extend(name.as_bytes());
        out.extend(*data);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&about);
        list.extend([0; 10]);
        list.extend(start.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let (count, place) = (files.len() as u16, out.len() as u32);
    out.extend(&list);
    out.extend(b"PK\x05\x06\x00\x00\x00\x00");
    out.extend([count.to_le_bytes(), count.to_le_bytes()].concat());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(place.to_le_bytes());
    out.extend([0; 2]);
    out
}

/// The checksum that zip archives have
fn crc32(data: &[u8]) -> u32 {
    let mut table = [0_u32; 256];
    for (i, entry) in table.iter_mut().enumerate() {
        *entry = (0..8).fold(i as u32, |c, _| match c & 1 {
            0 => c >> 1,
            _ => 0xedb8_8320 ^ (c >> 1),
        });
    }
    let sum = data.iter().fold(!0_u32, |sum, byte| {
        table[((sum ^ u32::from(*byte)) & 0xff) as usize] ^ (sum >> 8)
    });
    !sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
        let data = zip(&[("a.md", b"text"), ("é.png", b"picture")]);
        assert!(data.starts_with(b"PK\x03\x04\x14\x00"));
        // Each header has 30 bytes, and then the name and the data.
        let second = 30 + 4 + 4;
        assert_eq!(&data[second..second + 4], b"PK\x03\x04");
        let list = second + 30 + 6 + 7;
        assert_eq!(&data[list..list + 4], b"PK\x01\x02");
        // Where the second one begins is at the end of its entry.
        let entry = list + 46 + 4;
        assert_eq!(&data[entry..entry + 4], b"PK\x01\x02");
        assert_eq!(data[entry + 42..entry + 46], (second as u32).to_le_bytes());
        let end = data.len() - 22;
        assert_eq!(end, entry + 46 + 6);
        assert_eq!(&data[end..end + 4], b"PK\x05\x06");
        assert_eq!(data[end + 16..end + 20], (list as u32).to_le_bytes());
    }

    #[test]
    fn files() {
        let folder = std::env::temp_dir().join(format!("byo-feedback-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (path, picture) = (folder.join("a.md"), folder.join("b.PNG"));
        write(&path, "text", None).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"text");
        let gone = write(&path, "text", Some(&picture)).unwrap_err();
        assert_eq!(gone, "The screenshot no longer exists.");
        std::fs::write(&picture, "pixels").unwrap();
        write(&path, "text", Some(&picture)).unwrap();
        let data = std::fs::read(&path).unwrap();
        assert!(data.windows(14).any(|w| w == b"Screenshot.png"));
        assert!(write(&path, "", Some(&folder.join("c.txt"))).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
