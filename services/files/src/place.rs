//! Where files are: a path on this computer, or a place that a source shows, such as
//! `archive:/home/ana/a.zip/docs` or `sftp://host/folder`.
//!
//! Both are a `PathBuf`. What a source shows of a file on this computer has the path of that file
//! after the scheme, so one can always find the way out of it.

use std::path::{Component, MAIN_SEPARATOR, Path, PathBuf};

use byo_kit::files::split_once;

use crate::folder::home;

/// The scheme of a place, and what comes after it. `None` for paths on this computer.
pub fn split(place: &Path) -> Option<(&str, &Path)> {
    let (scheme, rest) = split_once(place.as_os_str(), b':')?;
    let (scheme, path) = (scheme.to_str()?, Path::new(rest));
    // On Windows, one letter is a drive, and paths begin with one.
    let is_drive = cfg!(windows) && scheme.len() == 1;
    let is_path = rest.as_encoded_bytes().starts_with(b"/") || path.is_absolute();
    (is_scheme(scheme) && !is_drive && is_path).then_some((scheme, path))
}

/// Whether a source can have it. `file` is what is on this computer.
pub fn is_scheme(name: &str) -> bool {
    let is_right = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c);
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(is_right)
        && name != "file"
}

pub fn is_local(place: &Path) -> bool {
    split(place).is_none()
}

/// The path of this computer in it, if it belongs to a file there
pub fn local_of(place: &Path) -> Option<&Path> {
    let (_, rest) = split(place)?;
    (!rest.as_os_str().as_encoded_bytes().starts_with(b"//")).then_some(rest)
}

/// A place as others hear of it. Those on other computers only have slashes, also if Windows has put something else between the
/// parts.
pub fn text(place: &Path) -> String {
    let text = place.to_string_lossy().into_owned();
    match cfg!(windows) && !is_local(place) && local_of(place).is_none() {
        true => text.replace('\\', "/"),
        false => text,
    }
}

/// Whether something from elsewhere can have this name here, so that it is in the folder that it is put into, and nowhere else
pub fn is_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    let is_one = matches!(parts.next(), Some(Component::Normal(part)) if part == name);
    is_one && parts.next().is_none() && !name.contains(['/', '\0'])
}

/// A drive of Windows, such as `C:`, if a path begins with one
fn drive_of(path: &Path) -> Option<String> {
    match path.components().next()? {
        Component::Prefix(drive) => Some(drive.as_os_str().to_string_lossy().into_owned()),
        _ => None,
    }
}

/// What a source shows of a file on this computer
pub fn of_file(scheme: &str, file: &Path) -> PathBuf {
    let mut place = std::ffi::OsString::from(format!("{scheme}:"));
    place.push(file);
    place.into()
}

/// The folder that it is in, and which file it is there. That can lead out of what a source shows.
pub fn above(place: &Path) -> Option<(PathBuf, PathBuf)> {
    let parent = place.parent()?;
    let own = || Some((parent.to_owned(), place.to_owned()));
    if is_local(place) {
        return own();
    }
    match local_of(place) {
        Some(file) => match file.parent()? {
            folder if folder.is_dir() => Some((folder.to_owned(), file.to_owned())),
            _ => own(),
        },
        // There is nothing above a computer or an account.
        None => split(parent).and_then(|_| own()),
    }
}

/// It, and all folders that it is in, from the inside to the outside
pub fn trail(place: &Path) -> Vec<PathBuf> {
    let next = |p: &PathBuf| above(p).map(|(folder, _)| folder);
    std::iter::successors(Some(place.to_owned()), next).collect()
}

/// The first of what a source shows, such as the archive itself
pub fn root_of(place: &Path) -> Option<PathBuf> {
    split(place)?;
    let mut all = trail(place);
    all.retain(|p| !is_local(p));
    all.pop()
}

/// Whether something is in another, or the same. What is in an archive is also in the folder that
/// the archive is in.
pub fn is_inside(inner: &Path, outer: &Path) -> bool {
    inner.starts_with(outer) || local_of(inner).is_some_and(|p| p.starts_with(outer))
}

pub fn name_of(place: &Path) -> String {
    let name = match place.components().next_back() {
        Some(Component::Normal(name)) => name.to_string_lossy().into_owned(),
        // The folder of a drive is called like that.
        _ => return drive_of(place).unwrap_or_default(),
    };
    name.trim_end_matches(':').to_owned()
}

/// As people would write it
pub fn describe(place: &Path) -> String {
    let path = local_of(place).unwrap_or(place);
    match path.strip_prefix(home()) {
        // Translators: The folder with all files of a person
        Ok(rest) if rest.as_os_str().is_empty() => byo_kit::tr!("Home").to_owned(),
        Ok(rest) => format!("~{MAIN_SEPARATOR}{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// `name`, and then others that are like it: `a.txt`, `a 2.txt`, `a 3.txt`
pub fn names(name: &str, is_folder: bool) -> impl Iterator<Item = String> {
    // They are as valid as the one that they come from.
    byo_kit::files::names(name, is_folder).filter_map(|n| n.into_string().ok())
}

/// The name of an archive without what says that it is one
pub fn stem(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    let end = match lower.rfind('.') {
        Some(dot) if dot > 0 && lower.len() - dot <= 6 => dot,
        _ => return name,
    };
    let end = match lower[..end].strip_suffix(".tar") {
        Some(rest) if !rest.is_empty() => rest.len(),
        _ => end,
    };
    &name[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_a_place() {
        let split = |p| split(Path::new(p)).map(|(s, r)| (s.to_owned(), r.to_owned()));
        assert_eq!(
            split("archive:/a.zip/b"),
            Some(("archive".into(), "/a.zip/b".into()))
        );
        assert_eq!(
            split("s3://bucket/x"),
            Some(("s3".into(), "//bucket/x".into()))
        );
        for path in ["/a:/b", "/a", "a:b", "file:/x", "C:/x", "\0?a:/\0/x"] {
            assert_eq!(split(path), None, "{path}");
        }
    }

    #[test]
    fn names_from_elsewhere() {
        for name in ["a", "a b.txt", ".a", "a:b"] {
            assert!(is_name(name), "{name}");
        }
        for name in ["", ".", "..", "/", "a/b", "/a", "a/", "a\0"] {
            assert!(!is_name(name), "{name}");
        }
    }

    #[test]
    fn the_way_out() {
        let root = std::env::temp_dir().join(format!("byo-place-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("a.zip");
        let place = of_file("archive", &file);
        let inside = place.join("docs/x");
        let trail = trail(&inside);
        assert_eq!(
            trail[..4],
            [
                inside.clone(),
                place.join("docs"),
                place.clone(),
                root.clone()
            ]
        );
        assert_eq!(above(&place), Some((root.clone(), file.clone())));
        assert_eq!(root_of(&inside), Some(place.clone()));
        assert!(is_inside(&inside, &root) && !is_inside(&root, &inside));
        assert_eq!(above(Path::new("s3://bucket")), None);
        let bucket = Path::new("s3://bucket/a");
        assert_eq!(root_of(bucket), Some("s3://bucket".into()));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_without_their_end() {
        for (name, wanted) in [
            ("a.zip", "a"),
            ("a.tar.gz", "a"),
            ("a.TGZ", "a"),
            ("photos v1.2.7z", "photos v1.2"),
            ("a", "a"),
            (".zip", ".zip"),
            ("a. b c d e f", "a. b c d e f"),
        ] {
            assert_eq!(stem(name), wanted);
        }
    }
}
