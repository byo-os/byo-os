//! Tiles that were loaded before, in files, as those who give them away ask for.
//!
//! Each file begins with a line that says until when it is good, and what to say to the server to
//! find out whether it still is afterwards.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::tiles::Tile;

const START: &str = "byo-tile 1";
/// If the server doesn't say how long something is good
const USUAL: u64 = 7 * 86400;
/// Longer than this isn't believed.
const LONGEST: u64 = 365 * 86400;

/// What the server has said about a tile
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Facts {
    /// In seconds since 1970
    pub until: u64,
    pub etag: String,
    pub modified: String,
}

pub struct Cached {
    pub facts: Facts,
    pub data: Vec<u8>,
}

pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or(Duration::ZERO).as_secs()
}

pub fn folder() -> PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.filter(|c| c.is_absolute());
    let cache = cache.unwrap_or_else(|| match cfg!(target_os = "macos") {
        true => byo_kit::folders::home().join("Library/Caches"),
        false => byo_kit::folders::home().join(".cache"),
    });
    cache.join("byo-os/maps")
}

/// Each server has its own folder.
pub fn folder_of(cache: &Path, server: &str) -> PathBuf {
    let name = server.split_once("://").map_or(server, |(_, rest)| rest);
    let safe = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
    // Different ones could look the same otherwise.
    let sum = server.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |sum, b| {
        (sum ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    let name: String = name.chars().map(safe).take(60).collect();
    cache.join(format!("{name}-{sum:016x}"))
}

pub fn path(folder: &Path, tile: Tile) -> PathBuf {
    folder.join(format!("{}/{}/{}", tile.z, tile.x, tile.y))
}

impl Facts {
    /// From the headers of an answer. If there were several answers, the last one counts.
    pub fn read(headers: &str, now: u64) -> Self {
        let mut facts = Self::default();
        let mut most = None;
        let mut age = 0;
        let mut expires = None;
        for line in headers.lines() {
            if line.starts_with("HTTP/") {
                (facts, most, age, expires) = (Self::default(), None, 0, None);
                continue;
            }
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            // They are given back to the server later, so they shouldn't break anything.
            let is_plain = value.len() < 200 && !value.contains(|c: char| c.is_control());
            match name.trim().to_ascii_lowercase().as_str() {
                "cache-control" => {
                    for part in value.split(',').map(str::trim) {
                        let seconds = part.strip_prefix("max-age=");
                        most = seconds.and_then(|s| s.parse::<u64>().ok()).or(most);
                    }
                }
                "age" => age = value.parse().unwrap_or(0),
                "expires" => expires = jiff::fmt::rfc2822::parse(value).ok(),
                "etag" if is_plain => value.clone_into(&mut facts.etag),
                "last-modified" if is_plain => value.clone_into(&mut facts.modified),
                _ => {}
            }
        }
        let expires = expires.map(|e| u64::try_from(e.timestamp().as_second()).unwrap_or(0));
        let until = match (most, expires) {
            (Some(most), _) => now.saturating_add(most.saturating_sub(age)),
            (None, Some(expires)) => expires,
            (None, None) => now + USUAL,
        };
        facts.until = until.min(now + LONGEST);
        facts
    }
}

pub fn read(path: &Path) -> Option<Cached> {
    let mut data = fs::read(path).ok()?;
    let end = data.iter().position(|b| *b == b'\n')?;
    let line = std::str::from_utf8(&data[..end]).ok()?;
    let mut parts = line.split('\t');
    if parts.next()? != START {
        return None;
    }
    let facts = Facts {
        until: parts.next()?.parse().ok()?,
        etag: parts.next()?.to_owned(),
        modified: parts.next()?.to_owned(),
    };
    data.drain(..=end);
    Some(Cached { facts, data })
}

/// Another program that reads it gets either the old one or the new one, never half of it.
pub fn write(path: &Path, facts: &Facts, data: &[u8]) -> io::Result<()> {
    let place = path.parent().unwrap_or(path);
    fs::create_dir_all(place)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = place.join(format!(".{name}-{}", std::process::id()));
    let mut file = fs::File::create(&new)?;
    let Facts {
        until,
        etag,
        modified,
    } = facts;
    writeln!(file, "{START}\t{until}\t{etag}\t{modified}")?;
    file.write_all(data)?;
    drop(file);
    fs::rename(new, path)
}

/// Remove the oldest ones until there are at most `most` bytes.
pub fn prune(cache: &Path, most: u64) {
    let mut files = Vec::new();
    let mut folders = vec![cache.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(about) = entry.metadata() else {
                continue;
            };
            match about.is_dir() {
                true => folders.push(entry.path()),
                false => {
                    let written = about.modified().unwrap_or(UNIX_EPOCH);
                    files.push((written, about.len(), entry.path()));
                }
            }
        }
    }
    let mut size: u64 = files.iter().map(|(_, size, _)| size).sum();
    if size <= most {
        return;
    }
    files.sort();
    // A bit more, so that it isn't needed each time
    let enough = most / 10 * 9;
    for (_, len, path) in files {
        if size <= enough {
            break;
        }
        if fs::remove_file(path).is_ok() {
            size -= len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn test_folder(name: &str) -> PathBuf {
        let name = format!("byo-maps-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        drop(fs::remove_dir_all(&folder));
        folder
    }

    #[test]
    fn how_long_it_is_good() {
        let read = |headers: &str| Facts::read(headers, NOW);
        let facts = read(
            "HTTP/2 200 \r\nCache-Control: max-age=1000, stale-while-revalidate=5\r\n\
             age: 400\r\nExpires: Thu, 01 Jan 1970 00:00:00 GMT\r\nETag: \"abc\"\r\n\r\n",
        );
        assert_eq!(facts.until, NOW + 600);
        assert_eq!(facts.etag, "\"abc\"");
        let facts = read("HTTP/1.1 200 OK\r\nexpires: Fri, 15 Jan 2027 09:00:00 GMT\r\n");
        assert_eq!(facts.until, 1_800_003_600);
        assert_eq!(read("HTTP/2 200\r\n").until, NOW + USUAL);
        assert_eq!(read("").until, NOW + USUAL);
        assert_eq!(
            read("cache-control: max-age=99999999999").until,
            NOW + LONGEST
        );
        // From a proxy first
        let facts = read("HTTP/1.1 200\r\netag: x\r\n\r\nHTTP/2 200\r\nlast-modified: y\r\n");
        assert_eq!((&*facts.etag, &*facts.modified), ("", "y"));
        assert_eq!(read("etag: a\tb").etag, "", "it would break the line");
    }

    #[test]
    fn files() {
        let cache = test_folder("cache");
        let folder = folder_of(&cache, "https://example.org/{z}/{x}/{y}.png");
        assert!(folder.starts_with(&cache));
        assert_ne!(
            folder,
            folder_of(&cache, "https://example.org/{z}/{x}-{y}.png")
        );
        let tile = Tile { z: 3, x: 2, y: 1 };
        assert!(read(&path(&folder, tile)).is_none());
        let facts = Facts {
            until: NOW,
            etag: "\"e\"".into(),
            modified: String::new(),
        };
        write(&path(&folder, tile), &facts, b"one\ntwo").unwrap();
        let cached = read(&path(&folder, tile)).unwrap();
        assert_eq!((cached.facts, &cached.data[..]), (facts, &b"one\ntwo"[..]));
        fs::write(path(&folder, tile), "something else\n").unwrap();
        assert!(read(&path(&folder, tile)).is_none());
        fs::remove_dir_all(cache).unwrap();
    }

    #[test]
    fn the_oldest_go_first() {
        let cache = test_folder("prune");
        for y in 0..10 {
            let tile = Tile { z: 5, x: 1, y };
            write(&path(&cache, tile), &Facts::default(), &[0; 1000]).unwrap();
            let file = fs::File::options().write(true).open(path(&cache, tile));
            let written = UNIX_EPOCH + Duration::from_secs(NOW + y as u64);
            file.unwrap().set_modified(written).unwrap();
        }
        let is_there = |y| read(&path(&cache, Tile { z: 5, x: 1, y })).is_some();
        prune(&cache, 1 << 20);
        assert!((0..10).all(is_there));
        prune(&cache, 6000);
        assert!(!is_there(0) && !is_there(3) && is_there(6) && is_there(9));
        fs::remove_dir_all(cache).unwrap();
    }
}
