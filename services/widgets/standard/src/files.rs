//! The newest files in a folder.

use byo_kit::tr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use byo::tree::ObjectTree;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::widgets::{Answers, Ask, Draw, Provider, Size, Timeline};
use byo_kit::{dates, folders, form, plain};

use crate::look;

/// Folders with more than that are only looked at so far.
const MOST: usize = 5000;
const EVERY: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Files {
    next: Option<Instant>,
    /// When the folders that are shown have changed the last time
    seen: Vec<(PathBuf, u64)>,
}

fn folder(role: &str) -> Option<PathBuf> {
    let role = if role.is_empty() { "downloads" } else { role };
    let all = folders::special().into_iter();
    all.into_iter()
        .find(|(_, r)| *r == role)
        .map(|(path, _)| path)
}

fn changed(path: &Path) -> u64 {
    let time = fs::metadata(path).and_then(|m| m.modified());
    let time = time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    time.map_or(0, |t| t.as_secs())
}

/// The newest files, with when they have changed
fn newest(folder: &Path, count: usize) -> Vec<(PathBuf, i64)> {
    let all = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .take(MOST);
    let mut files: Vec<(PathBuf, i64)> = all
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| (e.path(), changed(&e.path()) as i64))
        .collect();
    files.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
    files.truncate(count);
    files
}

impl Provider for Files {
    fn start(&mut self, out: &SharedOut) {
        out.page(|page| page.put("widget-watcher", "watcher", &[]));
    }

    fn next(&self) -> Option<Instant> {
        self.next
    }

    fn wake(&mut self, _: &SharedOut) -> bool {
        let now = Instant::now();
        if self.next.is_none_or(|n| n > now) {
            return false;
        }
        self.next = Some(now + EVERY);
        let mut is_new = false;
        for (path, then) in &mut self.seen {
            let time = changed(path);
            is_new |= time != *then;
            *then = time;
        }
        is_new
    }

    fn draw(&mut self, ask: &Ask, _: &ObjectTree, _: &Answers) -> Timeline {
        const ICON: &str = "sf:folder.fill fd:folder";
        let Some(folder) = folder(ask.config.or("folder", "downloads")) else {
            return look::nothing(
                ask.now,
                ICON,
                tr!("The folder doesn’t exist"),
                "app:byo-explorer",
            );
        };
        if !self.seen.iter().any(|(path, _)| *path == folder) {
            self.seen.push((folder.clone(), changed(&folder)));
            self.next = Some(Instant::now() + EVERY);
        }
        let (count, columns) = match ask.size {
            Size::Large => (12, 4),
            _ => (4, 4),
        };
        let all = newest(&folder, count);
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        let open = |path: &Path| path.to_string_lossy().into_owned();
        if all.is_empty() {
            let words = tr!("{name} is empty", name = plain::line(&name, 60));
            return look::nothing(ask.now, ICON, &words, &open(&folder));
        }
        Timeline::new().at(ask.now, "p-3", |page| {
            page.link("head", &open(&folder), "w-full mb-2", |page| {
                look::title(page, ICON, &plain::line(&name, 60), "text-accent");
            });
            for (row, files) in all.chunks(columns).enumerate() {
                page.view(&format!("row-{row}"), "w-full flex-1 min-h-0 flex-row", |page| {
                    for (i, (path, time)) in files.iter().enumerate() {
                        let id = format!("file-{}", row * columns + i);
                        let class = "w-[25%] shrink-0 flex-col items-center gap-1 px-1";
                        page.link(&id, &open(path), class, |page| {
                            let props = [
                                val("path", path.to_string_lossy()),
                                val("width", "52"),
                                val("height", "48"),
                                flag("fill"),
                                val("class", "rounded-md"),
                            ];
                            page.put("thumbnail", &format!("{id}-picture"), &props);
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            let class = "max-w-full truncate text-center text-[10px] font-medium text-fg";
                            page.text(&format!("{id}-name"), &plain::line(&name, 80), class);
                            if ask.is(Size::Large) {
                                let when = dates::moment(*time, &ask.time());
                                page.text(&format!("{id}-when"), &when, "max-w-full truncate text-[9px] text-fg-muted");
                            }
                        });
                    }
                });
            }
        })
    }

    fn settings(&mut self, ask: &Ask, _: &ObjectTree, page: &mut Page) {
        let all = folders::special().into_iter().filter_map(|(path, role)| {
            let name = plain::line(&path.file_name()?.to_string_lossy(), 60);
            Some(format!("{role}={name}"))
        });
        let all: Vec<String> = all.collect();
        form::card("card", "", page, |page| {
            form::row("folder-row", tr!("Folder"), "", page, |page| {
                let chosen = ask.config.or("folder", "downloads");
                form::select_as_wide("folder", &all.join("\n"), chosen, "w-44", page);
            });
        });
    }
}
