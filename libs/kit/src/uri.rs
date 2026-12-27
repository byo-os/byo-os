//! Paths as `file://` addresses, in which some characters are written as `%20` and so on.

use std::path::{Path, PathBuf};

pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for byte in bytes {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(*byte));
            }
            _ => out += &format!("%{byte:02X}"),
        }
    }
    out
}

/// The same for a part of an address, such as a word to search for, in which a slash would mean something
pub fn encode_part(text: &str) -> String {
    encode(text.as_bytes()).replace('/', "%2F")
}

/// An address that is written as people read it, with spaces and letters that can't be in one
pub fn ascii(address: &str) -> String {
    let mut out = String::with_capacity(address.len());
    for byte in address.bytes() {
        match byte.is_ascii_graphic() {
            true => out.push(char::from(byte)),
            false => out += &format!("%{byte:02X}"),
        }
    }
    out
}

pub fn decode(uri: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = uri.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = (*first == b'%').then(|| std::str::from_utf8(after.get(..2)?).ok());
        let code = code.flatten().and_then(|c| u8::from_str_radix(c, 16).ok());
        rest = if code.is_some() { &after[2..] } else { after };
        bytes.push(code.unwrap_or(*first));
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// As in `text/uri-list`
pub fn of_paths<P: AsRef<Path>>(paths: &[P]) -> String {
    let line = |p: &P| {
        let path = encode(p.as_ref().as_os_str().as_encoded_bytes());
        format!("file://{path}\r\n")
    };
    paths.iter().map(line).collect()
}

/// The files of this computer in such a list
pub fn to_paths(list: &str) -> Vec<PathBuf> {
    let path = |line: &str| {
        let path = line.trim().strip_prefix("file://")?;
        // There can be the name of a computer before it.
        let path = &path[path.find('/')?..];
        Some(PathBuf::from(decode(path)))
    };
    list.lines().filter_map(path).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_of_addresses() {
        assert_eq!(encode_part("a/b c&ü"), "a%2Fb%20c%26%C3%BC");
        assert_eq!(
            ascii("https://a.org/ü x?y=%20"),
            "https://a.org/%C3%BC%20x?y=%20"
        );
    }

    #[test]
    fn lists_of_files() {
        let paths = ["/a b/ü%.txt", "/c"].map(PathBuf::from);
        let list = of_paths(&paths);
        assert_eq!(list, "file:///a%20b/%C3%BC%25.txt\r\nfile:///c\r\n");
        assert_eq!(to_paths(&list), paths);
        let other = "# comment\r\nhttps://x.org/a\r\nfile://host/d%";
        assert_eq!(to_paths(other), [PathBuf::from("/d%")]);
    }
}
