//! Commands that are being written, and the icons in them.

use std::collections::HashMap;

use byo::Prop;
use byo::emitter::Emitter;
use byo_icons::icons;
use byo_icons::out::{Image, SharedOut, flag, val};
use byo_icons::types;

use crate::folder::Entry;

/// Icons of files, by the first of their names and by size.
pub struct Icons {
    out: SharedOut,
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

pub struct Page<'a> {
    pub commands: Vec<u8>,
    pub icons: &'a mut Icons,
}

impl<'a> Page<'a> {
    pub fn new(icons: &'a mut Icons) -> Self {
        let commands = Vec::new();
        Self { commands, icons }
    }

    pub fn send(self) {
        if !self.commands.is_empty() {
            self.icons.out.lock().send(&self.commands);
        }
    }

    /// Writing to memory doesn't fail.
    pub fn write(&mut self, f: impl FnOnce(&mut Emitter<&mut Vec<u8>>) -> std::io::Result<()>) {
        f(&mut Emitter::new(&mut self.commands)).expect("there is memory");
    }

    fn inside(&mut self, f: impl FnOnce(&mut Self)) {
        self.commands.extend(b" {");
        f(self);
        self.commands.extend(b"\n}");
    }

    pub fn put(&mut self, kind: &str, id: &str, props: &[Prop]) {
        self.write(|em| em.upsert(kind, id, props));
    }

    pub fn put_with(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        children: impl FnOnce(&mut Self),
    ) {
        self.put(kind, id, props);
        self.inside(children);
    }

    pub fn patch(&mut self, kind: &str, id: &str, props: &[Prop]) {
        self.write(|em| em.patch(kind, id, props));
    }

    pub fn patch_with(&mut self, kind: &str, id: &str, children: impl FnOnce(&mut Self)) {
        self.patch(kind, id, &[]);
        self.inside(children);
    }

    pub fn remove(&mut self, kind: &str, id: &str) {
        self.write(|em| em.destroy(kind, id));
    }

    pub fn message(&mut self, kind: &str, target: &str, props: &[Prop]) {
        self.write(|em| em.message(kind, target, props));
    }

    pub fn view(&mut self, id: &str, class: &str, children: impl FnOnce(&mut Self)) {
        self.put_with("view", id, &[val("class", class)], children);
    }

    /// Something that does something if it is pressed.
    pub fn press(&mut self, id: &str, class: &str, children: impl FnOnce(&mut Self)) {
        let props = [
            val("class", class),
            val("events", "pointerdown"),
            val("cursor", "pointer"),
        ];
        self.put_with("view", id, &props, children);
    }

    pub fn text(&mut self, id: &str, content: &str, class: &str) {
        // Names can have anything in them.
        let content: String = content
            .chars()
            .map(|c| if c.is_control() { '\u{fffd}' } else { c })
            .collect();
        self.put("text", id, &[val("content", content), val("class", class)]);
    }

    /// The icon of a file, or a picture of what is in it if it is large enough.
    pub fn icon(&mut self, id: &str, entry: &Entry, size: u32) {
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
    pub fn preview(&mut self, id: &str, entry: &Entry, class: &str) {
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
                page.text(&format!("{id}-name"), &entry.name, "text-sm text-zinc-200");
            });
        });
    }
}

/// For flags that depend on something.
pub fn flag_if(props: &mut Vec<Prop>, name: &str, is_set: bool) {
    if is_set {
        props.push(flag(name));
    }
}

/// Without the middle, if it is too long. The end often says more than what comes before.
pub fn shorten(name: &str, most: usize) -> String {
    let count = name.chars().count();
    if count <= most {
        return name.to_owned();
    }
    let end = most / 3;
    let start: String = name.chars().take(most - end - 1).collect();
    let end: String = name.chars().skip(count - end).collect();
    format!("{}…{end}", start.trim_end())
}
