//! A picture from a folder, and another one every hour.

use byo_kit::tr;
use std::fs;
use std::path::{Path, PathBuf};

use byo::tree::ObjectTree;
use byo_kit::folders;
use byo_kit::form;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::widgets::{self, Answers, Ask, Draw, Timeline};

/// That many are enough to choose from.
const MOST: usize = 4000;
const KINDS: [&str; 7] = ["jpg", "jpeg", "png", "webp", "heic", "avif", "gif"];

#[derive(Default)]
pub struct Provider;

fn add(folder: &Path, depth: usize, all: &mut Vec<PathBuf>) {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = files.map(|f| f.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with('.') || all.len() >= MOST {
            continue;
        }
        let kind = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        if KINDS.contains(&&*kind) {
            all.push(path);
        } else if depth < 4 && path.is_dir() && !path.is_symlink() {
            add(&path, depth + 1, all);
        }
    }
}

fn draw(ask: &Ask, all: &[PathBuf]) -> Timeline {
    if all.is_empty() {
        return Timeline::new().at(ask.now, "", |page| {
            let class = "w-full h-full flex-col items-center justify-center gap-2";
            page.link("nothing", "app:byo-photos", class, |page| {
                page.symbol(
                    "nothing-icon",
                    "sf:photo.on.rectangle fd:image-x-generic",
                    28,
                    "text-fg-faint",
                );
                page.text("nothing-text", tr!("No Photos"), "text-xs text-fg-muted");
            });
        });
    }
    let hour = ask.now / 3600;
    let mut timeline = Timeline::new();
    for i in 0..12 {
        // Somewhere else each time, but the same for the same hour, so that it stays if this is drawn again
        let number = (hour + i)
            .unsigned_abs()
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            >> 20;
        let path = &all[(number % all.len() as u64) as usize];
        let at = if i == 0 { ask.now } else { (hour + i) * 3600 };
        timeline = timeline.at(at, "p-0", |page| {
            let path = path.to_string_lossy();
            page.link("photo", &path, "absolute inset-0", |page| {
                let props = [
                    val("path", &*path),
                    val("width", format!("{:.0}", ask.width)),
                    val("height", format!("{:.0}", ask.height)),
                    flag("fill"),
                    val("class", "absolute inset-0"),
                ];
                page.put("thumbnail", "picture", &props);
            });
        });
    }
    timeline.reload(ask.now + 12 * 3600)
}

fn folder(role: &str) -> Option<PathBuf> {
    folders::special()
        .into_iter()
        .find(|(_, r)| *r == role)
        .map(|(path, _)| path)
}

impl widgets::Provider for Provider {
    fn draw(&mut self, ask: &Ask, _: &ObjectTree, _: &Answers) -> Timeline {
        let mut all = Vec::new();
        if let Some(folder) = folder(ask.config.or("folder", "pictures")) {
            add(&folder, 0, &mut all);
        }
        draw(ask, &all)
    }

    fn settings(&mut self, ask: &Ask, _: &ObjectTree, page: &mut Page) {
        let all = folders::special().into_iter().filter_map(|(path, role)| {
            let name = byo_kit::plain::line(&path.file_name()?.to_string_lossy(), 60);
            Some(format!("{role}={name}"))
        });
        let all: Vec<String> = all.collect();
        form::card("card", "", page, |page| {
            form::row("folder-row", tr!("Folder"), "", page, |page| {
                form::select_as_wide(
                    "folder",
                    &all.join("\n"),
                    ask.config.or("folder", "pictures"),
                    "w-44",
                    page,
                );
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_one_each_hour() {
        let ask = Ask {
            width: 296.0,
            height: 140.0,
            now: 1_798_711_300,
            ..Ask::default()
        };
        let all: Vec<PathBuf> = (0..50).map(|i| format!("/p/{i}.jpg").into()).collect();
        let text = draw(&ask, &all).entries();
        byo_widgets::check(&text).unwrap();
        let later = draw(
            &Ask {
                now: ask.now + 1000,
                ..ask.clone()
            },
            &all,
        )
        .entries();
        let first = |text: &str| {
            text.split("path=")
                .nth(1)
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap()
                .to_owned()
        };
        assert_eq!(first(&text), first(&later));
        byo_widgets::check(&draw(&ask, &[]).entries()).unwrap();
    }
}
