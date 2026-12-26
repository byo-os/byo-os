//! Commands that are being written, and the icons in them.

use std::collections::HashMap;

use byo_kit::out::{flag, val};
use byo_kit::types::FOLDER;

use crate::folder::Entry;

/// Which icons files have. `byo-icons` draws them.
pub struct Icons {
    /// Folders with a meaning
    special: HashMap<std::path::PathBuf, &'static str>,
}

/// What is worth a look at small size.
fn has_thumbnail(kind: &str) -> bool {
    kind.starts_with("image/") || kind.starts_with("video/") || kind == "application/pdf"
}

impl Icons {
    pub fn new() -> Self {
        let special = crate::folder::special_folders().into_iter().collect();
        Self { special }
    }

    /// The names of the icon of a file, the best first
    pub fn of(&self, entry: &Entry) -> String {
        match self.special.get(&entry.path).filter(|_| entry.is_folder) {
            Some(name) => format!("mime:{name} mime:{FOLDER}"),
            None => format!("mime:{}", entry.kind),
        }
    }
}

pub type Page<'a> = byo_kit::page::Page<&'a mut Icons>;

/// What only pages with files have.
pub trait Files {
    /// An icon by its names, as `byo-icons` knows them.
    fn named(&mut self, id: &str, names: &str, size: u32, class: &str);
    /// The same in the accent color, for buttons
    fn button_icon(&mut self, id: &str, names: &str, size: u32, class: &str);
    fn icon(&mut self, id: &str, entry: &Entry, size: u32);
    fn preview(&mut self, id: &str, entry: &Entry, class: &str);
}

impl Files for Page<'_> {
    fn named(&mut self, id: &str, names: &str, size: u32, class: &str) {
        let size = size.to_string();
        let props = [val("name", names), val("size", size), val("class", class)];
        self.put("icon", id, &props);
    }

    fn button_icon(&mut self, id: &str, names: &str, size: u32, class: &str) {
        let size = size.to_string();
        let props = [
            val("name", names),
            val("size", size),
            val("class", class),
            flag("accent"),
        ];
        self.put("icon", id, &props);
    }

    /// The icon of a file, or a picture of what is in it if it is large enough.
    fn icon(&mut self, id: &str, entry: &Entry, size: u32) {
        let names = self.icons.of(entry);
        let path = entry.path.to_str().filter(|_| has_thumbnail(entry.kind));
        let Some(path) = path.filter(|_| size >= 32) else {
            return self.named(id, &names, size, "");
        };
        let props = [
            val("path", path),
            val("type", entry.kind),
            val("size", size.to_string()),
            val("modified", entry.time().to_string()),
        ];
        // Whoever makes thumbnails shows this until there is one. Without anybody, it stays.
        self.put_with("thumbnail", id, &props, |page| {
            page.named(&format!("{id}-icon"), &names, size, "");
        });
    }

    /// Everything that there is to say about a file.
    fn preview(&mut self, id: &str, entry: &Entry, class: &str) {
        let props = [
            val("path", entry.path.to_string_lossy()),
            val("type", entry.kind),
            val("modified", entry.time().to_string()),
            val("class", class),
        ];
        self.put_with("file-preview", id, &props, |page| {
            let class = format!("flex-col items-center justify-center gap-3 {class}");
            page.view(&format!("{id}-plain"), &class, |page| {
                let names = page.icons.of(entry);
                page.named(&format!("{id}-icon"), &names, 64, "");
                page.text(&format!("{id}-name"), &entry.name, "text-sm text-fg");
            });
        });
    }
}
