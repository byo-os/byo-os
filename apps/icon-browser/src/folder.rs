//! Pictures in a folder that someone has opened, such as one with the icons of an app.

use std::path::{Path, PathBuf};

use crate::catalog::Icon;

/// What `byo-preview` can show, and icons are usually made as
const ENDS: [&str; 7] = ["svg", "svgz", "png", "ico", "webp", "gif", "bmp"];

pub const FILTERS: &str = "Pictures:*.svg *.svgz *.png *.ico *.webp *.gif *.bmp";

/// Themes have two folders inside of each other, and there can be others around.
const DEEPEST: usize = 5;

/// A folder with more in it probably isn't one with icons.
const MOST: usize = 20_000;

#[derive(Debug)]
pub struct Found {
    pub folder: PathBuf,
    pub icons: Vec<Icon>,
    /// The file that was opened, if it wasn't a folder
    pub chosen: Option<String>,
    /// There are even more.
    pub is_cut: bool,
}

fn is_picture(path: &Path) -> bool {
    let end = path.extension().and_then(|e| e.to_str());
    end.is_some_and(|end| ENDS.iter().any(|e| end.eq_ignore_ascii_case(e)))
}

/// All pictures in a folder, or next to a file
pub fn read(path: &Path) -> std::io::Result<Found> {
    let is_folder = std::fs::metadata(path)?.is_dir();
    let folder = match path.parent() {
        Some(parent) if !is_folder => parent,
        _ => path,
    };
    let mut found = Found {
        folder: folder.to_owned(),
        icons: Vec::new(),
        chosen: (!is_folder).then(|| path.to_string_lossy().into_owned()),
        is_cut: false,
    };
    // For a single file, only what is next to it
    let deepest = if is_folder { DEEPEST } else { 0 };
    let mut left = vec![(folder.to_owned(), 0)];
    while let Some((inside, depth)) = left.pop() {
        let entries = match std::fs::read_dir(&inside) {
            Ok(entries) => entries,
            Err(e) if depth == 0 => return Err(e),
            Err(_) => continue,
        };
        let group = inside.strip_prefix(folder).unwrap_or(Path::new(""));
        let group = group.to_string_lossy().into_owned();
        for entry in entries.flatten() {
            if entry.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let path = entry.path();
            // Links to folders could go in circles.
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if depth < deepest {
                    left.push((path, depth + 1));
                }
                continue;
            }
            if found.icons.len() >= MOST {
                found.is_cut = true;
                return Ok(found);
            }
            // Others couldn't be told which file is meant.
            let name = path.to_str().filter(|n| !n.contains('\n'));
            if let Some(name) = name.filter(|_| is_picture(&path)) {
                found.icons.push(Icon::file(name.to_owned(), group.clone()));
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_in_folders() {
        let root = std::env::temp_dir().join(format!("byo-icon-browser-{}", std::process::id()));
        for name in ["a.svg", "b.PNG", "notes.txt", ".c.png", "16/apps/d.png"] {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        std::os::unix::fs::symlink(&root, root.join("16/again")).unwrap();
        let names = |found: &Found| {
            let mut names: Vec<_> = found.icons.iter().map(|i| i.label().to_owned()).collect();
            names.sort();
            names
        };
        let all = read(&root).unwrap();
        assert_eq!(names(&all), ["a.svg", "b.PNG", "d.png"]);
        assert!(all.chosen.is_none() && !all.is_cut);
        let one = read(&root.join("a.svg")).unwrap();
        assert_eq!(names(&one), ["a.svg", "b.PNG"]);
        assert_eq!((one.folder, one.chosen.is_some()), (root.clone(), true));
        assert!(read(&root.join("none")).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
