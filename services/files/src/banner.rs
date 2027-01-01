//! What a view says about archives: a line above the files, so that one sees where one is, and what
//! is in one that someone only takes a look at.

use std::rc::Rc;

use byo_kit::formats;
use byo_kit::out::val;
use byo_kit::page::shorten;
use byo_kit::{tr, trc, trn};

use crate::devices::device_in;
use crate::folder::{Content, Entry, Sort, compare};
use crate::page::{Files as _, Page};
use crate::place;
use crate::sources::{Mount, Sources};
use crate::view::{Mode, View};

/// So many files are shown at most when someone looks into an archive.
const MOST: usize = 100;

#[derive(Debug, Clone, PartialEq)]
pub struct Banner {
    mount: Mount,
    /// `None` until its source has said something about it
    changes: Option<bool>,
}

impl Banner {
    fn text(&self) -> String {
        let facts = [
            Some(self.mount.note.clone()).filter(|n| !n.is_empty()),
            self.mount.size.map(formats::bytes),
            self.mount
                .free
                // Translators: Free space on a disk, such as “20 GB free”
                .map(|f| tr!("{size} free", size = formats::bytes(f))),
            // Translators: About the disk or folder that is shown
            (self.changes == Some(false)).then(|| tr!("read-only").to_owned()),
        ];
        let facts: Vec<String> = facts.into_iter().flatten().collect();
        facts.join(" · ")
    }
}

impl View {
    fn banner_at(&self, sources: &Sources) -> Option<Banner> {
        let here = self.here();
        // The folder itself says how it is with that.
        if device_in(here).is_some() {
            return None;
        }
        let known = sources.mount(here);
        let changes = known.is_some().then(|| sources.can(here, "write"));
        let mut mount = match known {
            Some(mount) => mount,
            None => Mount::plain(place::root_of(here)?),
        };
        // The path says already that this is on another computer, and there is nothing to extract.
        if self.settings.is_browser && place::local_of(&mount.place).is_none() {
            mount.note.clear();
        }
        let banner = Banner { mount, changes };
        let is_needed = place::local_of(&banner.mount.place).is_some()
            || !self.settings.is_browser
            || !banner.text().is_empty();
        is_needed.then_some(banner)
    }

    pub(crate) fn banner_now(&self, page: &Page) -> Option<Banner> {
        self.banner_at(&page.icons.sources)
    }

    /// Another place is shown, or its source says something else about it.
    pub fn update_banner(&mut self, page: &mut Page) {
        let new = self.banner_now(page);
        if new == self.banner {
            return;
        }
        if self.banner.is_some() {
            page.remove("view", &format!("{}-banner", self.prefix));
        }
        self.banner = new;
        if self.banner.is_some() {
            page.patch_with("view", &format!("{}-main", self.prefix), |page| {
                self.draw_banner(page);
                let kind = match self.mode {
                    Mode::Columns => "scroll-view",
                    _ => "view",
                };
                page.patch(kind, &self.body_id(), &[]);
            });
        }
    }

    pub(crate) fn draw_banner(&self, page: &mut Page) {
        let Some(banner) = &self.banner else {
            return;
        };
        let id = |part: &str| format!("{}-banner{part}", self.prefix);
        let mount = &banner.mount;
        let class = "flex-row items-center gap-2 mx-1.5 mt-1.5 ps-3 pe-1.5 h-9 shrink-0 \
                     rounded-lg bg-fg/5";
        page.view(&id(""), class, |page| {
            let icon = page.icons.of_mount(&mount.place);
            page.named(&id("-icon"), &icon, 18, "");
            // It is in the path as well, if there is one.
            if !self.settings.is_browser {
                let class = "text-sm font-medium text-fg whitespace-nowrap";
                page.text(&id("-name"), &shorten(&mount.name, 40), class);
            }
            page.view(&id("-space"), "flex-1 min-w-0 overflow-clip", |page| {
                let class = "text-sm text-fg-muted whitespace-nowrap";
                page.text(&id("-text"), &banner.text(), class);
            });
            // What isn't in a file on this computer has nothing to do with extracting.
            if place::local_of(&mount.place).is_some() {
                let props = [val("label", tr!("Extract…")), val("size", "sm")];
                page.put("button", &format!("{}-extract-all", self.prefix), &props);
            }
        });
    }

    /// What is in an archive, for a look
    pub(crate) fn draw_inside(&self, entry: &Entry, content: Option<&Content>, page: &mut Page) {
        let id = |part: &str| format!("{}-peek-{part}", self.prefix);
        let mut files: Vec<Rc<Entry>> = match content {
            Some(Ok(files)) => files.clone(),
            _ => Vec::new(),
        };
        files.sort_by(|a, b| compare(a, b, Sort::Name, false));
        let text = match (content, files.len()) {
            (None, _) => "…".to_owned(),
            (Some(Err(e)), _) => e.clone(),
            (_, 0) => trc!("state", "Empty").to_owned(),
            (_, count) => trn!(
                "{count} item, {size}",
                "{count} items, {size}",
                count,
                size = formats::bytes(entry.size)
            ),
        };
        page.view(&id("in"), "w-full h-full flex-col gap-3 p-4", |page| {
            page.view(
                &id("head"),
                "flex-row items-center gap-3 shrink-0",
                |page| {
                    let icon = page.icons.of(entry);
                    page.named(&id("icon"), &icon, 48, "");
                    page.view(&id("title"), "flex-col flex-1 min-w-0", |page| {
                        let class = "text-base font-semibold text-fg whitespace-nowrap";
                        page.text(&id("name"), &shorten(&entry.name, 60), class);
                        page.text(&id("text"), &text, "text-sm text-fg-muted");
                    });
                },
            );
            // It goes over the padding around it, so that its bar is at the edge.
            let list = [val("class", "flex-1 min-h-0 -mx-4 -mb-4")];
            page.put_with("scroll-view", &id("list"), &list, |page| {
                page.view(&id("rows"), "flex-col w-full px-4 pb-4", |page| {
                    for (i, file) in files.iter().take(MOST).enumerate() {
                        self.draw_file_inside(&id(&format!("r{i}")), file, page);
                    }
                    if let Some(more) = files.len().checked_sub(MOST).filter(|m| *m > 0) {
                        // Translators: below the first items of a list
                        let text = trn!("and {count} more", "and {count} more", more);
                        page.text(&id("more"), &text, "text-sm text-fg-faint px-1 py-1");
                    }
                });
            });
        });
    }

    fn draw_file_inside(&self, id: &str, file: &Entry, page: &mut Page) {
        let class = "w-full flex-row items-center gap-2 h-6 shrink-0 px-1";
        page.view(id, class, |page| {
            let icon = page.icons.of(file);
            page.named(&format!("{id}-i"), &icon, 18, "");
            page.view(&format!("{id}-m"), "flex-1 min-w-0 overflow-clip", |page| {
                let class = "text-sm text-fg whitespace-nowrap";
                page.text(&format!("{id}-n"), &shorten(&file.name, 80), class);
            });
            if !file.is_folder {
                let class = "text-xs text-fg-muted whitespace-nowrap";
                page.text(&format!("{id}-s"), &formats::bytes(file.size), class);
            }
        });
    }
}
