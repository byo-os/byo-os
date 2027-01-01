//! Pictures that people send instead of words. They are files in a folder, which anyone can put there.

use std::path::{Path, PathBuf};

use byo_kit::out::val;
use byo_kit::page::Part;

/// How large one is, and how many of them there are at most
const SIZE: usize = 76;
const MOST: usize = 300;

pub fn folder() -> PathBuf {
    byo_kit::folders::data().join("byo-os/stickers")
}

pub fn type_of(path: &str) -> &'static str {
    let end = Path::new(path).extension().and_then(|e| e.to_str());
    match end.map(str::to_lowercase).as_deref() {
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        _ => "",
    }
}

/// All that there are, sorted by name
pub fn all(folder: &Path) -> Vec<String> {
    let files = folder.read_dir().into_iter().flatten().flatten();
    let paths = files.filter_map(|f| f.path().into_os_string().into_string().ok());
    let mut all: Vec<String> = paths.filter(|p| !type_of(p).is_empty()).collect();
    all.sort();
    all.truncate(MOST);
    all
}

pub fn grid(place: &str, all: &[String]) -> Part {
    Part::new("view", "sticker-grid", |id, page| {
        let class = format!("{place} overflow-y-scroll flex-row flex-wrap gap-2 p-2 content-start");
        page.view(id, &class, |page| {
            for (i, path) in all.iter().enumerate() {
                let class = format!("w-[{SIZE}px] h-[{SIZE}px]");
                let props = [val("class", class), val("events", "click")];
                page.put_with("view", &format!("sticker-{i}"), &props, |page| {
                    let props = [
                        val("class", "pointer-events-none"),
                        val("path", path.as_str()),
                        val("size", SIZE.to_string()),
                    ];
                    page.put("thumbnail", &format!("sticker-{i}-picture"), &props);
                });
            }
        });
    })
}
