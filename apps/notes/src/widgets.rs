//! Widgets with notes. They are drawn by the same program, started with `--widgets`, which has no window then.

use byo_kit::tr;
use std::path::Path;

use byo::tree::ObjectTree;
use byo_kit::page::Page;
use byo_kit::widgets::{Answers, Ask, Draw, Provider, Size, Timeline};
use byo_kit::{form, routes};

use crate::SCHEME;
use crate::store::{Note, Store};

/// Which there are
pub const KINDS: [&str; 2] = ["notes.recent", "notes.note"];

const ICON: &str = "sf:note.text fd:accessories-text-editor";

#[derive(Default)]
pub struct Widgets {
    /// It is only read again for each that is drawn.
    store: Option<Store>,
}

/// Those that one sees: pinned ones, and then the newest
fn shown(store: &Store) -> Vec<&Note> {
    let mut all: Vec<&Note> = store
        .notes
        .iter()
        .filter(|n| !n.is_deleted() && !n.is_strange)
        .collect();
    all.sort_by_key(|n| (!n.is_pinned, std::cmp::Reverse(n.modified)));
    all
}

/// Something that is different if widgets look different
pub fn version(store: &Store) -> String {
    let all = store.notes.iter().filter(|n| !n.is_deleted());
    let all: Vec<String> = all
        .map(|n| format!("{:?}{:?}{}", n.path, n.modified, n.is_pinned))
        .collect();
    crate::store::hash(&all.concat())
}

fn address(store: &Store, path: &Path) -> String {
    let inside = path.strip_prefix(store.root()).ok().and_then(Path::to_str);
    let parts = std::iter::once("notes").chain(inside.unwrap_or_default().split('/'));
    format!("{SCHEME}:{}", routes::of(parts))
}

fn title(note: &Note) -> &str {
    if note.title.is_empty() {
        tr!("New Note")
    } else {
        &note.title
    }
}

impl Widgets {
    fn recent(ask: &Ask, store: &Store) -> Timeline {
        let all = shown(store);
        let count = match ask.size {
            Size::Large => 6,
            _ => 2,
        };
        Timeline::new().at(ask.now, "", |page| {
            page.view(
                "head",
                "w-full shrink-0 mb-1 flex-row items-center gap-1.5",
                |page| {
                    page.symbol("head-icon", ICON, 14, "text-[#e0a100]");
                    page.text(
                        "head-title",
                        tr!("Notes"),
                        "flex-1 text-xs font-bold text-[#e0a100]",
                    );
                },
            );
            for (i, note) in all.iter().take(count).enumerate() {
                let id = format!("note-{i}");
                let class = "w-full flex-1 min-h-0 flex-col justify-center border-t border-line";
                page.link(&id, &address(store, &note.path), class, |page| {
                    page.text(
                        &format!("{id}-title"),
                        title(note),
                        "w-full truncate text-xs font-semibold text-fg",
                    );
                    let class = "w-full truncate text-xs text-fg-muted";
                    page.text(
                        &format!("{id}-words"),
                        &byo_kit::plain::line(&note.words, 120),
                        class,
                    );
                });
            }
            if all.is_empty() {
                page.text("nothing", tr!("No Notes"), "m-auto text-sm text-fg-muted");
            }
        })
    }

    /// One note, as on paper
    fn note(ask: &Ask, store: &Store) -> Timeline {
        let all = shown(store);
        let inside = ask.config.or("note", "");
        let chosen = all
            .iter()
            .find(|n| !inside.is_empty() && n.path == store.root().join(inside));
        let class = "p-0 bg-linear-to-b from-[#fff3b8] to-[#ffe48a]";
        let (most, size) = match ask.size {
            Size::Large => (900, "text-sm"),
            _ => (240, "text-xs"),
        };
        Timeline::new().at(ask.now, class, |page| {
            let Some(note) = chosen.or(all.first()) else {
                return page.text("nothing", tr!("No Notes"), "m-auto text-sm text-[#8a6d10]");
            };
            page.link(
                "note",
                &address(store, &note.path),
                "w-full h-full flex-col",
                |page| {
                    page.view("band", "w-full h-5 shrink-0 bg-[#f6cf4f]", |_| ());
                    page.view(
                        "paper",
                        "w-full flex-1 min-h-0 px-3 py-2 flex-col gap-0.5 overflow-clip",
                        |page| {
                            page.text(
                                "title",
                                title(note),
                                &format!("w-full truncate {size} font-bold text-[#4b3a05]"),
                            );
                            let words = byo_kit::plain::lines(&note.words, most);
                            page.text("words", &words, &format!("w-full {size} text-[#6b5510]"));
                        },
                    );
                },
            );
        })
    }
}

impl Provider for Widgets {
    fn draw(&mut self, ask: &Ask, _: &ObjectTree, _: &Answers) -> Timeline {
        let store = self
            .store
            .get_or_insert_with(|| Store::new(Store::folder()));
        store.refresh();
        match &*ask.kind {
            "note" => Self::note(ask, store),
            _ => Self::recent(ask, store),
        }
    }

    fn settings(&mut self, ask: &Ask, _: &ObjectTree, page: &mut Page) {
        let store = self
            .store
            .get_or_insert_with(|| Store::new(Store::folder()));
        let mut all = vec![format!("={}", tr!("Newest Note"))];
        all.extend(shown(store).into_iter().filter_map(|note| {
            let inside = note.path.strip_prefix(store.root()).ok()?.to_str()?;
            // That is how choices are written.
            let is_fine = !inside.contains(['=', '\n']);
            is_fine.then(|| format!("{inside}={}", byo_kit::plain::line(title(note), 60)))
        }));
        form::card("card", "", page, |page| {
            form::row("note-row", tr!("Note"), "", page, |page| {
                form::select_as_wide(
                    "note",
                    &all.join("\n"),
                    ask.config.or("note", ""),
                    "w-56",
                    page,
                );
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::widgets::Config;

    #[test]
    fn notes_as_widgets() {
        let folder = std::env::temp_dir().join(format!("byo-notes-widgets-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("Work")).unwrap();
        std::fs::write(folder.join("Work/a b.md"), "Plans\nBuy milk").unwrap();
        let mut store = Store::new(folder.clone());
        store.refresh();
        let old = version(&store);
        let mut ask = Ask {
            size: Size::Medium,
            ..Ask::default()
        };
        let text = Widgets::recent(&ask, &store).entries();
        assert!(
            text.contains("open=\"byo-notes:/notes/Work/a%20b.md\"")
                || text.contains("open=byo-notes:/notes/Work/a%20b.md"),
            "{text}"
        );
        ask.config = Config::read("note=Work/a b.md");
        let text = Widgets::note(&ask, &store).entries();
        assert!(text.contains("Buy milk"), "{text}");
        std::fs::write(folder.join("c.md"), "More").unwrap();
        store.refresh();
        assert_ne!(version(&store), old);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
