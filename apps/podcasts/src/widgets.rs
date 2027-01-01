//! A widget with the newest episodes. It is drawn by the same program, started with `--widgets`.

use byo_kit::tr;
use std::path::PathBuf;

use byo::tree::ObjectTree;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::widgets::{Answers, Ask, Draw, Provider, Size, Timeline};
use byo_kit::{dates, folders, plain};

use crate::library::{Library, id_of};

const ICON: &str = "sf:antenna.radiowaves.left.and.right fd:podcast";

pub struct Widgets;

fn draw(ask: &Ask, library: &Library, covers: &std::path::Path) -> Timeline {
    let mut all: Vec<_> = library
        .latest()
        .iter()
        .filter_map(|id| library.find(id))
        .collect();
    // What someone has begun comes first, and what was heard isn't there.
    let mark = |(show, item): &(&crate::library::Show, &byo_feeds::Item)| {
        library.mark(&id_of(show.number, &item.id))
    };
    all.retain(|e| !mark(e).is_played);
    all.sort_by_key(|e| mark(e).position == 0.0);
    let (count, side) = match ask.size {
        Size::Large => (5, 46),
        Size::Medium => (2, 46),
        _ => (1, 60),
    };
    Timeline::new().at(ask.now, "", |page| {
        page.link("all", "app:byo-podcasts", "w-full h-full flex-col justify-between", |page| {
            for (i, (show, item)) in all.iter().take(count).enumerate() {
                let id = format!("item-{i}");
                let class = match ask.size {
                    Size::Small | Size::Mini => "w-full h-full flex-col justify-between",
                    _ => "w-full flex-row items-center gap-2.5",
                };
                page.view(&id, class, |page| {
                    let class = format!("w-[{side}px] h-[{side}px] shrink-0 rounded-lg overflow-clip flex-row items-center justify-center bg-linear-to-b from-[#c58bff] to-[#7a3ff0]");
                    page.view(&format!("{id}-cover"), &class, |page| {
                        page.symbol(&format!("{id}-icon"), ICON, 26, "text-white");
                        let cover = covers.join(format!("{}.png", show.number));
                        if cover.exists() {
                            let props = [
                                val("path", cover.to_string_lossy()),
                                val("width", side.to_string()),
                                val("height", side.to_string()),
                                flag("fill"),
                                val("class", "absolute inset-0"),
                            ];
                            page.put("thumbnail", &format!("{id}-picture"), &props);
                        }
                    });
                    page.view(&format!("{id}-words"), "flex-1 min-w-0 flex-col justify-end", |page| {
                        let mut above = plain::line(&show.title, 80);
                        if let Some(time) = item.published {
                            above = format!("{} · {above}", dates::moment(time.as_second(), &ask.time()));
                        }
                        page.text(&format!("{id}-show"), &above, "w-full truncate text-[10px] font-semibold text-fg-muted");
                        page.text(&format!("{id}-title"), &plain::line(&item.title, 56), "w-full leading-tight text-xs font-semibold text-fg");
                    });
                });
            }
            if all.is_empty() {
                page.view("nothing", "m-auto flex-col items-center gap-2", |page| {
                    page.symbol("nothing-icon", ICON, 28, "text-fg-faint");
                    page.text("nothing-text", tr!("No New Episodes"), "text-xs text-fg-muted");
                });
            }
        });
    })
}

impl Provider for Widgets {
    fn draw(&mut self, ask: &Ask, _: &ObjectTree, _: &Answers) -> Timeline {
        let library = Library::load(folders::data().join("byo-os/podcasts"));
        let covers: PathBuf = folders::cache().join("byo-os/podcasts/covers");
        draw(ask, &library, &covers)
    }
}

/// It doesn't have to be drawn again if this is the same.
pub fn version(library: &Library) -> String {
    let latest = library.latest().iter().take(20);
    latest
        .map(|id| format!("{id}{}", library.mark(id).is_played))
        .collect()
}

/// For [`byo_kit::widgets::changed`]
pub fn tell(page: &mut Page, version: &str) {
    byo_kit::widgets::changed(page, "podcasts.episodes", version);
}
