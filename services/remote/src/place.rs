//! Files of other computers as places, such as `remote://office/home/ana/a.txt`. See “Sources” in `FILES.md`.

use crate::hosts::is_id;

pub const SCHEME: &str = "remote";

/// The place of a full path of a computer
pub fn of(computer: &str, path: &str) -> String {
    of_scheme(SCHEME, computer, path)
}

/// The same for other sources, such as folders that connected devices share
pub fn of_scheme(scheme: &str, computer: &str, path: &str) -> String {
    format!("{scheme}://{computer}{}", path.trim_end_matches('/'))
}

/// The computer and the path there
pub fn split(place: &str) -> Option<(&str, &str)> {
    split_scheme(SCHEME, place)
}

pub fn split_scheme<'a>(scheme: &str, place: &'a str) -> Option<(&'a str, &'a str)> {
    let rest = place.strip_prefix(scheme)?.strip_prefix("://")?;
    let (computer, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, "/"),
    };
    let path = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    };
    let path = if path.is_empty() { "/" } else { path };
    is_id(computer).then_some((computer, path))
}

/// A path without `.` and `..`, or `None` if it isn't a full one
pub fn clean(path: &str) -> Option<String> {
    if !path.starts_with('/') || path.contains(['\0', '\n']) {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

/// The folder that something is in, and its name there. The first folder has neither.
pub fn above(path: &str) -> Option<(&str, &str)> {
    let (folder, name) = path.trim_end_matches('/').rsplit_once('/')?;
    let folder = if folder.is_empty() { "/" } else { folder };
    (!name.is_empty()).then_some((folder, name))
}

pub fn join(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

/// Whether a name from another computer can be one in a folder here. It could lead out of that otherwise.
pub fn is_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\0', '\n']) && name.len() < 256
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for path in ["/", "/home/ana/a b.txt"] {
            assert_eq!(split(&of("office", path)), Some(("office", path)));
        }
        assert_eq!(split("remote://office/a/"), Some(("office", "/a")));
        for wrong in [
            "/a",
            "archive:/a",
            "remote:office/a",
            "remote:///a",
            "remote://A/x",
        ] {
            assert_eq!(split(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn paths() {
        assert_eq!(clean("/a/./b//../c/").as_deref(), Some("/a/c"));
        assert_eq!(clean("/../..").as_deref(), Some("/"));
        assert_eq!(clean("a/b"), None);
        assert_eq!(above("/a/b"), Some(("/a", "b")));
        assert_eq!(above("/a"), Some(("/", "a")));
        assert_eq!(above("/"), None);
        assert_eq!(join("/", "a"), "/a");
        assert!(!is_name("..") && !is_name("a/b") && is_name("a b"));
    }
}
