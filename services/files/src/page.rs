//! Commands that are being written, and the icons in them.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::icons;
use byo_kit::out::{Image, SharedOut, val};
use byo_kit::types;

use crate::folder::Entry;

/// Icons of files, by the first of their names and by size.
pub struct Icons {
    pub out: SharedOut,
    known: HashMap<(String, u32), Image>,
    /// Folders with a meaning.
    special: HashMap<std::path::PathBuf, &'static str>,
}

/// What is worth a look at small size.
fn has_thumbnail(kind: &str) -> bool {
    kind.starts_with("image/") || kind.starts_with("video/") || kind == "application/pdf"
}

impl Icons {
    pub fn new(out: SharedOut) -> Self {
        let special = crate::folder::special_folders().into_iter().collect();
        Self {
            out,
            known: HashMap::new(),
            special,
        }
    }

    /// Load all of them again. Returns the old ones, which aren't needed after that.
    pub fn forget(&mut self) -> Vec<Image> {
        self.known.drain().map(|(_, image)| image).collect()
    }

    /// A picture with one of these names, for a view of a size.
    pub fn named(&mut self, names: &[String], size: u32) -> Prop {
        let key = (names.first().cloned().unwrap_or_default(), size);
        if !self.known.contains_key(&key) {
            // Twice as large, for screens with a higher resolution
            let picture = icons::of_file(names, size * 2);
            let image = self.out.lock().upload(&picture);
            self.known.insert(key.clone(), image);
        }
        self.known[&key].prop("background-image")
    }

    pub fn of(&mut self, entry: &Entry, size: u32) -> Prop {
        let mut names = types::icons_of(entry.kind);
        if entry.is_folder
            && let Some(name) = self.special.get(&entry.path)
        {
            names.insert(0, (*name).to_owned());
        }
        self.named(&names, size)
    }
}

pub type Page<'a> = byo_kit::page::Page<&'a mut Icons>;

/// What only pages with files have.
pub trait Files {
    fn icon(&mut self, id: &str, entry: &Entry, size: u32);
    fn preview(&mut self, id: &str, entry: &Entry, class: &str);
}

impl Files for Page<'_> {
    /// The icon of a file, or a picture of what is in it if it is large enough.
    fn icon(&mut self, id: &str, entry: &Entry, size: u32) {
        let icon = self.icons.of(entry, size);
        let size_of = |mut props: Vec<Prop>| {
            props.push(val("width", size.to_string()));
            props.push(val("height", size.to_string()));
            props
        };
        let path = entry.path.to_str().filter(|_| has_thumbnail(entry.kind));
        let Some(path) = path.filter(|_| size >= 32) else {
            let props = size_of(vec![val("class", "shrink-0"), icon]);
            return self.put("view", id, &props);
        };
        let props = [
            val("path", path),
            val("type", entry.kind),
            val("size", size.to_string()),
            val("modified", entry.time().to_string()),
        ];
        // Whoever makes thumbnails shows this until there is one. Without anybody, it stays.
        self.put_with("thumbnail", id, &props, |page| {
            let props = size_of(vec![val("class", "shrink-0"), icon]);
            page.put("view", &format!("{id}-icon"), &props);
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
                let icon = page.icons.of(entry, 64);
                let size = [val("width", "64"), val("height", "64"), icon];
                page.put("view", &format!("{id}-icon"), &size);
                page.text(&format!("{id}-name"), &entry.name, "text-sm text-fg");
            });
        });
    }
}
