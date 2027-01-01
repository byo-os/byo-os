//! What torrents are made from: `.torrent` files and `magnet:` links. What is in them is read before Transmission
//! gets it, to ask people about it, and so that it only gets what makes sense.

use std::path::Path;

use byo_kit::tr;
use byo_kit::uri;

use crate::bencode::{self, Value};
use crate::names;

/// Larger files aren't torrents of anything that fits on a disk.
pub const LARGEST: u64 = 32 * 1024 * 1024;

const MOST_TRACKERS: usize = 100;

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    File(Vec<u8>),
    Magnet(String),
}

/// A torrent that isn't there yet
#[derive(Debug, Clone, PartialEq)]
pub struct New {
    pub source: Source,
    pub name: String,
    /// The names, starting with that of the folder if there is one, and sizes. Empty for links, as nobody knows it
    /// yet.
    pub files: Vec<(String, u64)>,
    pub trackers: Vec<String>,
}

pub fn read(path: &Path) -> Result<New, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let is_small = std::fs::metadata(path).map(|m| m.is_file() && m.len() <= LARGEST);
    match is_small {
        Err(e) => return Err(tr!("Couldn’t open “{name}”: {error}", name, error = e)),
        Ok(false) => return Err(tr!("“{name}” isn’t a torrent.", name)),
        Ok(true) => {}
    }
    let data =
        std::fs::read(path).map_err(|e| tr!("Couldn’t open “{name}”: {error}", name, error = e))?;
    from_file(data).map_err(|why| why.text(&name))
}

/// What is wrong with a file
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    Damaged,
    Unsafe,
    OnlyV2,
}

impl Wrong {
    fn text(self, name: &str) -> String {
        match self {
            Self::Damaged => tr!("“{name}” isn’t a torrent or is damaged.", name),
            Self::Unsafe => tr!(
                "“{name}” contains file names that point outside its folder, so it can’t be used.",
                name
            ),
            Self::OnlyV2 => tr!(
                "“{name}” uses only BitTorrent v2, which Transmission doesn’t support.",
                name
            ),
        }
    }
}

/// Says what is wrong with it otherwise.
pub fn from_file(data: Vec<u8>) -> Result<New, Wrong> {
    const WRONG: Wrong = Wrong::Damaged;
    const UNSAFE: Wrong = Wrong::Unsafe;
    let root = bencode::read(&data).ok_or(WRONG)?;
    let info = root.get("info").ok_or(WRONG)?;
    let text = |of: &Value, key: &str| {
        let better = of.get(&format!("{key}.utf-8")).and_then(Value::text);
        better.or_else(|| of.get(key)?.text()).map(str::to_owned)
    };
    let name = text(info, "name").ok_or(WRONG)?;
    let mut files = Vec::new();
    if let Some(size) = info.get("length") {
        files.push((name.clone(), size.number().ok_or(WRONG)?));
    } else if let Some(all) = info.get("files") {
        for file in all.list() {
            let size = file.get("length").and_then(Value::number).ok_or(WRONG)?;
            let path = file.get("path.utf-8").or_else(|| file.get("path"));
            let parts = path.ok_or(WRONG)?.list().iter().map(Value::text);
            let parts: Option<Vec<_>> = parts.collect();
            let parts = parts.filter(|p| !p.is_empty()).ok_or(WRONG)?;
            // A slash within one would make it several.
            if parts.iter().any(|p| p.contains('/')) {
                return Err(UNSAFE);
            }
            files.push((format!("{name}/{}", parts.join("/")), size));
        }
    } else if info.get("file tree").is_some() {
        return Err(Wrong::OnlyV2);
    }
    if files.is_empty() {
        return Err(WRONG);
    }
    if name.contains('/') || !files.iter().all(|(name, _)| names::is_safe(name)) {
        return Err(UNSAFE);
    }
    let tiers = root.get("announce-list").map_or(&[][..], Value::list);
    let tiers = tiers.iter().flat_map(Value::list).filter_map(Value::text);
    let first = root.get("announce").and_then(Value::text);
    let mut trackers: Vec<String> = Vec::new();
    for tracker in first.into_iter().chain(tiers).take(MOST_TRACKERS) {
        if !trackers.iter().any(|t| t == tracker) {
            trackers.push(tracker.to_owned());
        }
    }
    drop(root);
    Ok(New {
        source: Source::File(data),
        name,
        files,
        trackers,
    })
}

fn is_hash(hash: &str) -> bool {
    match hash.len() {
        40 => hash.bytes().all(|b| b.is_ascii_hexdigit()),
        // Base32, in old links
        32 => hash
            .bytes()
            .all(|b| b.is_ascii_alphabetic() || (b'2'..=b'7').contains(&b)),
        _ => false,
    }
}

fn is_tracker(url: &str) -> bool {
    let schemes = ["http://", "https://", "udp://"];
    schemes.iter().any(|s| url.starts_with(s)) && !url.chars().any(char::is_control)
}

/// A link is taken apart and made anew, so Transmission only gets what is known here: the hash, the name and the
/// trackers.
pub fn from_magnet(link: &str) -> Option<New> {
    let link = link.trim();
    let start = link.get(..8)?;
    if !start.eq_ignore_ascii_case("magnet:?") {
        return None;
    }
    let (mut hash, mut name, mut trackers) = (None, None, Vec::new());
    for part in link[8..].split('&') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        let value = uri::decode(&value.replace('+', " "));
        // There can be several, with numbers.
        match key.split('.').next().unwrap_or_default() {
            "xt" => {
                let found = value.strip_prefix("urn:btih:").filter(|h| is_hash(h));
                hash = hash.or(found.map(str::to_ascii_lowercase));
            }
            "dn" => name = name.or(Some(value)),
            "tr" if is_tracker(&value) && trackers.len() < MOST_TRACKERS => trackers.push(value),
            _ => {}
        }
    }
    let hash = hash?;
    let mut clean = format!("magnet:?xt=urn:btih:{hash}");
    let name = name.filter(|n| !n.trim().is_empty());
    if let Some(name) = &name {
        clean += &format!("&dn={}", uri::encode_part(name));
    }
    for tracker in &trackers {
        clean += &format!("&tr={}", uri::encode_part(tracker));
    }
    Some(New {
        source: Source::Magnet(clean),
        name: name.unwrap_or_else(|| tr!("Torrent {number}", number = &hash[..8])),
        files: Vec::new(),
        trackers,
    })
}

/// A link for others who have only heard of the torrent. Transmission has a better one, with its trackers, a moment
/// after someone has chosen it.
pub fn link_to(hash: &str, name: &str) -> String {
    let kind = match hash.len() {
        64 => "btmh:1220",
        _ => "btih:",
    };
    format!("magnet:?xt=urn:{kind}{hash}&dn={}", uri::encode_part(name))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// `t/a` with 3 bytes and `t/b/c` with 5
    pub fn example() -> Vec<u8> {
        b"d8:announce15:udp://t.example4:infod5:filesld6:lengthi3e4:pathl1:aeed6:lengthi5e4:pathl1:b1:ceee4:name1:tee"
            .to_vec()
    }

    #[test]
    fn files() {
        let new = from_file(example()).unwrap();
        assert_eq!(new.name, "t");
        assert_eq!(new.files, [("t/a".to_owned(), 3), ("t/b/c".to_owned(), 5)]);
        assert_eq!(new.trackers, ["udp://t.example"]);
        let data = b"d4:infod6:lengthi7e4:name5:a.iso10:name.utf-86:\xc3\xa4.isoee".to_vec();
        let new = from_file(data).unwrap();
        assert_eq!(new.files, [("ä.iso".to_owned(), 7)]);
    }

    #[test]
    fn trackers_are_there_once() {
        let new =
            "d8:announce5:udp:/13:announce-listll5:udp:/el5:http:ee4:infod6:lengthi1e4:name1:aee";
        let new = from_file(new.into()).unwrap();
        assert_eq!(new.trackers, ["udp:/", "http:"]);
    }

    #[test]
    fn names_that_lead_elsewhere() {
        for info in [
            "d5:filesld6:lengthi3e4:pathl2:..1:aeee4:name1:te",
            "d5:filesld6:lengthi3e4:pathl4:a/..eee4:name1:te",
            "d5:filesld6:lengthi3e4:pathl0:1:aeee4:name1:te",
            "d6:lengthi3e4:name2:..e",
            "d6:lengthi3e4:name4:/etce",
        ] {
            let data = format!("d4:info{info}e").into_bytes();
            assert!(from_file(data).unwrap_err() == Wrong::Unsafe, "{info}");
        }
        for info in ["de", "d4:name1:ae", "d6:lengthi-3e4:name1:ae", "i3e"] {
            let data = format!("d4:info{info}e").into_bytes();
            assert!(from_file(data).unwrap_err() == Wrong::Damaged, "{info}");
        }
        let data = b"d4:infod9:file treede4:name1:aee".to_vec();
        assert!(from_file(data).unwrap_err() == Wrong::OnlyV2);
    }

    #[test]
    fn links() {
        let hash = "0123456789ABCDEF0123456789abcdef01234567";
        let link = format!(
            "magnet:?xt=urn:btih:{hash}&dn=A+b%2Fc&tr=udp%3A%2F%2Ft.example%3A1&tr=file%3A%2F%2F%2Fetc&xs=http://x&x.pe=10.0.0.1:1"
        );
        let new = from_magnet(&link).unwrap();
        assert_eq!(new.name, "A b/c");
        assert_eq!(new.trackers, ["udp://t.example:1"]);
        let clean = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=A%20b%2Fc&tr=udp%3A%2F%2Ft.example%3A1";
        assert_eq!(new.source, Source::Magnet(clean.to_owned()));
        let short = format!("MAGNET:?&xt.1=urn:btih:{hash}&");
        assert_eq!(from_magnet(&short).unwrap().name, "Torrent 01234567");
        for wrong in [
            "",
            "magnet:?",
            "magnet:?xt=urn:btih:12",
            "https://x",
            "magnet:?dn=a",
            "ü",
        ] {
            assert_eq!(from_magnet(wrong), None, "{wrong}");
        }
    }
}
