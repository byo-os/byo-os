//! Reading parts of files that are too large to have them in memory.

use std::fs::File;
use std::io::{self, BufRead as _, BufReader, Read as _, Seek as _, SeekFrom};
use std::path::Path;

/// A longer line than this isn't from a dictionary.
const LONGEST: u64 = 1024 * 1024;

/// How large a file with words can be. The largest one that we offer has 32 MB.
const LARGEST: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Latin1,
}

impl Encoding {
    pub fn decode(self, bytes: &[u8]) -> String {
        match self {
            Self::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Self::Latin1 => bytes.iter().map(|b| char::from(*b)).collect(),
        }
    }
}

pub fn wrong(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// All of a file
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    if size > LARGEST {
        return Err(wrong("the file is too large"));
    }
    let mut data = Vec::with_capacity(size as usize);
    file.read_to_end(&mut data)?;
    Ok(data)
}

/// Lines from some place on, without their ends. There can be fewer of them.
pub fn lines(file: &File, at: u64, most: usize) -> io::Result<Vec<Vec<u8>>> {
    let mut file = file;
    file.seek(SeekFrom::Start(at))?;
    let mut reader = BufReader::new(file);
    let mut all = Vec::new();
    while all.len() < most {
        let mut line = Vec::new();
        if (&mut reader).take(LONGEST).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        while matches!(line.last(), Some(b'\n' | b'\r')) {
            line.pop();
        }
        all.push(line);
    }
    Ok(all)
}

pub fn line(file: &File, at: u64) -> io::Result<Vec<u8>> {
    let line = lines(file, at, 1)?.pop();
    line.ok_or_else(|| wrong("the file ends too early"))
}

/// Each line of a file, and where it starts
pub fn each_line(data: &[u8], mut f: impl FnMut(u32, &[u8])) {
    let mut at = 0;
    for line in data.split(|b| *b == b'\n') {
        let Ok(start) = u32::try_from(at) else {
            return;
        };
        f(start, line.strip_suffix(b"\r").unwrap_or(line));
        at += line.len() + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_of_files() {
        let path = std::env::temp_dir().join(format!("byo-dictionary-{}", std::process::id()));
        std::fs::write(&path, "one\ntwo\r\nthree").unwrap();
        let file = File::open(&path).unwrap();
        assert_eq!(line(&file, 4).unwrap(), b"two");
        assert_eq!(lines(&file, 4, 9).unwrap(), [&b"two"[..], b"three"]);
        assert!(line(&file, 99).is_err());
        let mut all = Vec::new();
        each_line(&read(&path).unwrap(), |at, line| {
            all.push((at, line.to_vec()));
        });
        assert_eq!(
            all,
            [
                (0, b"one".to_vec()),
                (4, b"two".to_vec()),
                (9, b"three".to_vec())
            ]
        );
        std::fs::remove_file(path).unwrap();
        assert_eq!(Encoding::Latin1.decode(b"sch\xf6n"), "schön");
    }
}
