//! Commands that are being written, and the icons in them.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::out::val;
use byo_kit::types::{self, FOLDER};

use crate::devices::{Devices, device_in};
use crate::folder::Entry;
use crate::origin::Question;
use crate::place;
use crate::sources::Sources;
use crate::versions::Versions;

/// Files of sources that are larger than that aren't copied only to show a picture of them.
const MAX_SMALL: u64 = 16 << 20;
const MAX_LARGE: u64 = 64 << 20;

/// Which icons files have. `byo-icons` draws them.
pub struct Icons {
    /// Folders with a meaning
    special: HashMap<std::path::PathBuf, &'static str>,
    /// Those know about places, and have copies of files for whoever shows what is in them.
    pub sources: Sources,
    /// Icons that something waits for the places of
    pub questions: Vec<Question>,
    /// Which files are different from the last commit
    pub versions: Versions,
    /// Linked devices, whose files one can open, and where files can be sent to
    pub devices: Devices,
}

/// What is worth a look at small size.
fn has_thumbnail(kind: &str) -> bool {
    kind.starts_with("image/") || kind.starts_with("video/") || kind == "application/pdf"
}

impl Icons {
    pub fn new(sources: Sources) -> Self {
        let special = crate::folder::special_folders().into_iter().collect();
        Self {
            special,
            sources,
            questions: Vec::new(),
            versions: Versions::default(),
            devices: Devices::default(),
        }
    }

    /// The icon of an archive that is shown like a folder, of a server and so on
    pub fn of_mount(&self, place: &std::path::Path) -> String {
        if let Some(id) = device_in(place) {
            return self.devices.icon(id).to_owned();
        }
        let own = self.sources.mount(place).filter(|m| m.place == place);
        if let Some(mount) = own.filter(|m| !m.icon.is_empty()) {
            return format!("mime:{}", mount.icon);
        }
        format!(
            "mime:{}",
            types::by_name(&place::name_of(place)).unwrap_or(FOLDER)
        )
    }

    /// Where whoever shows what is in a file can read it, if it is there
    fn path_for(&self, entry: &Entry, limit: u64) -> Option<String> {
        let path = match place::is_local(&entry.path) {
            true => entry.path.clone(),
            false => self.sources.copy_of(entry, limit)?,
        };
        Some(path.to_string_lossy().into_owned())
    }

    /// The names of the icon of a file, the best first
    pub fn of(&self, entry: &Entry) -> String {
        match self.special.get(&entry.path).filter(|_| entry.is_folder) {
            Some(role) => format!("mime:{}", types::folder_for(role)),
            None => format!("mime:{}", entry.kind),
        }
    }
}

pub type Page<'a> = byo_kit::page::Page<&'a mut Icons>;

/// What only pages with files have.
pub trait Files {
    /// An icon by its names, as `byo-icons` knows them.
    fn named(&mut self, id: &str, names: &str, size: u32, class: &str);
    fn icon(&mut self, id: &str, entry: &Entry, size: u32);
    /// `more` is what else the preview should know, such as that it should play.
    fn preview(&mut self, id: &str, entry: &Entry, class: &str, more: &[Prop]);
}

impl Files for Page<'_> {
    fn named(&mut self, id: &str, names: &str, size: u32, class: &str) {
        let size = size.to_string();
        let props = [val("name", names), val("size", size), val("class", class)];
        self.put("icon", id, &props);
    }

    /// The icon of a file, or a picture of what is in it if it is large enough.
    fn icon(&mut self, id: &str, entry: &Entry, size: u32) {
        let names = self.icons.of(entry);
        let is_wanted = has_thumbnail(entry.kind) && size >= 32 && entry.path.to_str().is_some();
        let path = is_wanted.then(|| self.icons.path_for(entry, MAX_SMALL));
        let Some(path) = path.flatten() else {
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
    fn preview(&mut self, id: &str, entry: &Entry, class: &str, more: &[Prop]) {
        let plain = |page: &mut Self| {
            let class = format!("flex-col items-center justify-center gap-3 {class}");
            page.view(&format!("{id}-plain"), &class, |page| {
                let names = page.icons.of(entry);
                page.named(&format!("{id}-icon"), &names, 64, "");
                page.text(&format!("{id}-name"), &entry.name, "text-sm text-fg");
            });
        };
        // It may come later, or never if that takes long.
        let Some(path) = self.icons.path_for(entry, MAX_LARGE) else {
            return self.view(id, class, plain);
        };
        let mut props = vec![
            val("path", path),
            val("type", entry.kind),
            val("modified", entry.time().to_string()),
            val("class", class),
        ];
        props.extend_from_slice(more);
        self.put_with("file-preview", id, &props, plain);
    }
}
