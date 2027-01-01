//! The pictures for a slide show: those in a folder, and in the folders in it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use byo_kit::wallpaper::{self, Fit};
use byo_scenes::savers::Pictures;

const ENDS: [&str; 7] = ["jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff"];
/// Someone may have chosen all of a disk.
const DEEP: usize = 4;
const MOST: usize = 3000;

fn find(folder: &Path, deep: usize, all: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut entries: Vec<_> = entries.map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if all.len() >= MOST {
            return;
        }
        let name = path.file_name().and_then(|n| n.to_str());
        if name.is_none_or(|n| n.starts_with('.')) {
            continue;
        }
        if path.is_dir() {
            // Links could lead around in circles.
            if deep > 0 && !path.is_symlink() {
                find(&path, deep - 1, all);
            }
            continue;
        }
        let end = path.extension().and_then(|e| e.to_str());
        if end.is_some_and(|e| ENDS.iter().any(|known| e.eq_ignore_ascii_case(known))) {
            all.push(path);
        }
    }
}

/// `None` if there are none, so that our wallpapers are shown instead
pub fn of_folder(folder: &Path, seed: u64) -> Option<Pictures> {
    let mut all = Vec::new();
    find(folder, DEEP, &mut all);
    if all.is_empty() {
        return None;
    }
    // Each time in another order
    let mut state = seed | 1;
    for i in (1..all.len()).rev() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        all.swap(i, ((state >> 33) % (i as u64 + 1)) as usize);
    }
    Some(Arc::new(move |n, size| {
        // Some files can't be read.
        let some = (0..5).map(|i| &all[(n + i * 7) % all.len()]);
        let mut pictures = some.map(|path| {
            let read = || wallpaper::of_file(path, size, Fit::Cover, [0; 3]);
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).ok()?
        });
        pictures.find_map(|p| p).map(|p| p.rgba)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_of_a_folder() {
        let folder = std::env::temp_dir().join(format!("byo-slides-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("a/.b")).unwrap();
        assert!(of_folder(&folder, 1).is_none());
        for name in ["a/x.PNG", "a/.b/y.png", "a/z.txt", "broken.jpg"] {
            std::fs::write(folder.join(name), b"no picture").unwrap();
        }
        let mut all = Vec::new();
        find(&folder, 2, &mut all);
        assert_eq!(all, [folder.join("a/x.PNG"), folder.join("broken.jpg")]);
        // None of them can be shown.
        assert_eq!(of_folder(&folder, 5).unwrap()(0, (4, 4)), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
