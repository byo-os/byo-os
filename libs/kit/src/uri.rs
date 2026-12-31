//! Paths as `file://` addresses, in which some characters are written as `%20` and so on.

use std::borrow::Cow;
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

/// A path as it is after `file://`, but not encoded yet
pub fn written(path: &Path) -> Cow<'_, [u8]> {
    match cfg!(windows) {
        true => Cow::Owned(from_windows(&path.to_string_lossy()).into_bytes()),
        false => Cow::Borrowed(path.as_os_str().as_encoded_bytes()),
    }
}

/// `C:\a` is `/C:/a` in addresses, and `\\computer\a` begins with the name of the computer.
fn from_windows(path: &str) -> String {
    let path = path.replace('\\', "/");
    let path = match path.strip_prefix("//?/") {
        // The long way to write it
        Some(rest) => match rest.strip_prefix("UNC/") {
            Some(rest) => format!("//{rest}"),
            None => rest.to_owned(),
        },
        None => path,
    };
    match path.strip_prefix("//") {
        Some(rest) => rest.to_owned(),
        None if path.starts_with('/') => path,
        None => format!("/{path}"),
    }
}

/// `host` is that before the path in an address.
fn to_windows(host: &str, path: &str) -> String {
    let mut start = path.chars().skip(1);
    let is_drive = start.next().is_some_and(|c| c.is_ascii_alphabetic());
    let is_drive = is_drive && start.next() == Some(':');
    let path = path.replace('/', "\\");
    match host {
        _ if is_drive => path[1..].to_owned(),
        "" | "localhost" => path,
        host => format!("\\\\{host}{path}"),
    }
}

/// The address of a file
pub fn of_path(path: &Path) -> String {
    let path = encode(&written(path));
    // The colon after a drive is written as it is.
    match cfg!(windows) && path.get(2..5) == Some("%3A") {
        true => format!("file://{}", path.replacen("%3A", ":", 1)),
        false => format!("file://{path}"),
    }
}

/// The path in what comes after `file://`. There can be the name of a computer before it.
pub fn to_path(rest: &str) -> Option<PathBuf> {
    let (host, path) = rest.split_at(rest.find('/')?);
    let path = decode(path);
    match cfg!(windows) {
        true => Some(to_windows(host, &path).into()),
        false => Some(path.into()),
    }
}

/// As in `text/uri-list`
pub fn of_paths<P: AsRef<Path>>(paths: &[P]) -> String {
    let line = |p: &P| format!("{}\r\n", of_path(p.as_ref()));
    paths.iter().map(line).collect()
}

/// The files of this computer in such a list
pub fn to_paths(list: &str) -> Vec<PathBuf> {
    let path = |line: &str| to_path(line.trim().strip_prefix("file://")?);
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
    fn paths_of_windows() {
        for (path, address) in [
            ("C:\\a b\\c", "/C:/a b/c"),
            ("C:\\", "/C:/"),
            ("\\\\office\\files\\a", "office/files/a"),
        ] {
            assert_eq!(from_windows(path), address);
            let (host, rest) = address.split_at(address.find('/').unwrap());
            assert_eq!(to_windows(host, rest), path);
        }
        assert_eq!(from_windows("\\\\?\\C:\\a"), "/C:/a");
        assert_eq!(from_windows("\\\\?\\UNC\\office\\a"), "office/a");
        assert_eq!(to_windows("localhost", "/C:/a"), "C:\\a");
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
