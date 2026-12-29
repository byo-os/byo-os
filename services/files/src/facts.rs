//! What there is to know about files besides their names, sizes and kinds, as far as somebody has
//! written it down: when they were opened, their tags, and the app that they come from.

use std::fs::Metadata;
use std::path::Path;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Facts {
    pub opened: Option<SystemTime>,
    pub created: Option<SystemTime>,
    /// When it was changed in any way, also if only its name or folder is another one
    pub touched: Option<SystemTime>,
    /// Its number on the disk, which stays if it gets another name
    pub number: u64,
    pub tags: Vec<String>,
    pub app: Option<String>,
}

/// The longest attribute that is read
const LONGEST: usize = 4096;

impl Facts {
    /// Without `may_look`, only what costs nothing.
    pub fn of(path: &Path, info: &Metadata, may_look: bool) -> Self {
        use std::os::unix::fs::MetadataExt;
        let since = std::time::Duration::from_secs(info.ctime().max(0) as u64);
        Self {
            opened: info.accessed().ok(),
            created: info.created().ok(),
            touched: SystemTime::UNIX_EPOCH.checked_add(since),
            number: info.ino(),
            tags: if may_look {
                tags_of(path)
            } else {
                Default::default()
            },
            app: may_look.then(|| app_of(path)).flatten(),
        }
    }
}

fn attribute(path: &Path, name: &str) -> Option<Vec<u8>> {
    let mut data = vec![0; LONGEST];
    let length = rustix::fs::getxattr(path, name, &mut data[..]).ok()?;
    data.truncate(length);
    Some(data)
}

fn tags_of(path: &Path) -> Vec<String> {
    let mut tags = match cfg!(target_os = "macos") {
        true => attribute(path, "com.apple.metadata:_kMDItemUserTags")
            .and_then(|data| strings_of(&data))
            .unwrap_or_default(),
        false => attribute(path, "user.xdg.tags")
            .map(|data| split_tags(&String::from_utf8_lossy(&data)))
            .unwrap_or_default(),
    };
    for tag in &mut tags {
        // The number of its color comes after the name.
        let end = tag.find('\n').unwrap_or(tag.len());
        tag.truncate(end);
    }
    tags.retain(|t| !t.is_empty());
    tags
}

fn split_tags(text: &str) -> Vec<String> {
    text.split(',').map(|t| t.trim().to_owned()).collect()
}

fn app_of(path: &Path) -> Option<String> {
    let name = match cfg!(target_os = "macos") {
        true => {
            let data = attribute(path, "com.apple.quarantine")?;
            agent_of(&String::from_utf8_lossy(&data))?
        }
        false => {
            let data = attribute(path, "user.xdg.creator")?;
            String::from_utf8_lossy(&data).trim().to_owned()
        }
    };
    (!name.is_empty()).then_some(name)
}

/// The app in `0083;5f0c1a2b;Safari;1234-…`, which has brought the file here
fn agent_of(text: &str) -> Option<String> {
    let name = text.split(';').nth(2)?;
    Some(name.replace("\\x20", " ").trim().to_owned())
}

/// The strings in a binary property list that is an array of them
fn strings_of(data: &[u8]) -> Option<Vec<String>> {
    data.strip_prefix(b"bplist00")?;
    let end = data.len().checked_sub(32)?;
    let number = |at: usize, size: usize| -> Option<usize> {
        let bytes = data.get(at..at.checked_add(size)?)?;
        let value = bytes.iter().fold(0u64, |n, b| n << 8 | u64::from(*b));
        (size <= 8).then(|| usize::try_from(value).ok()).flatten()
    };
    let (offset, reference) = (usize::from(data[end + 6]), usize::from(data[end + 7]));
    let table = number(end + 24, 8)?;
    // What an object is, where its content begins, and how long that is
    let object = |index: usize| -> Option<(u8, usize, usize)> {
        let at = table.checked_add(index.checked_mul(offset)?)?;
        let at = number(at, offset)?;
        let marker = *data.get(at)?;
        if marker & 15 < 15 {
            return Some((marker >> 4, at + 1, usize::from(marker & 15)));
        }
        let size = 1 << (data.get(at + 1)? & 3);
        Some((marker >> 4, at + 2 + size, number(at + 2, size)?))
    };
    let (kind, start, count) = object(number(end + 16, 8)?)?;
    if kind != 0xA {
        return None;
    }
    let string = |i: usize| -> Option<String> {
        let (kind, start, length) = object(number(start + i * reference, reference)?)?;
        let size = if kind == 6 { 2 } else { 1 };
        let bytes = data.get(start..start.checked_add(length.checked_mul(size)?)?)?;
        match kind {
            5 => Some(String::from_utf8_lossy(bytes).into_owned()),
            6 => {
                let units = bytes.chunks_exact(2);
                let units: Vec<u16> = units.map(|u| u16::from_be_bytes([u[0], u[1]])).collect();
                Some(String::from_utf16_lossy(&units))
            }
            _ => None,
        }
    };
    (0..count.min(100)).map(string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_lists() {
        // ["Red\n6", "Büro"]
        let mut data = b"bplist00".to_vec();
        data.extend([0xA2, 1, 2]);
        data.extend([0x55]);
        data.extend(b"Red\n6");
        data.push(0x64);
        data.extend("Büro".encode_utf16().flat_map(u16::to_be_bytes));
        let table = data.len();
        data.extend([8, 11, 17]);
        data.extend([0; 6]);
        data.extend([1, 1]);
        for number in [3u64, 0, table as u64] {
            data.extend(number.to_be_bytes());
        }
        let found = strings_of(&data).unwrap();
        assert_eq!(found, ["Red\n6", "Büro"]);
        // Nothing that is damaged does any harm.
        for end in 0..data.len() {
            let _ = strings_of(&data[..end]);
        }
        for i in 8..data.len() {
            let mut other = data.clone();
            other[i] = 0xFF;
            let _ = strings_of(&other);
        }
    }

    #[test]
    fn tags_and_apps() {
        assert_eq!(split_tags("work, red"), ["work", "red"]);
        let text = "0083;5f0c1a2b;Google\\x20Chrome;11-22";
        assert_eq!(agent_of(text).as_deref(), Some("Google Chrome"));
        assert_eq!(agent_of("0083"), None);
    }
}
