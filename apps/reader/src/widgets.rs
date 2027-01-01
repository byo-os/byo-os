//! A widget with the book that someone reads. It is drawn by the same program, started with `--widgets`.

use byo::tree::ObjectTree;
use byo_kit::out::{flag, val};
use byo_kit::tr;
use byo_kit::widgets::{Answers, Ask, Draw, Provider, Size, Timeline};
use byo_kit::{folders, plain};

use crate::library::{self, Entry, State, States};

pub struct Widgets;

/// What was open last, and isn't read to the end
fn current(books: Vec<Entry>, states: &States) -> Vec<(Entry, State)> {
    let all = books.into_iter().filter_map(|b| {
        let state = states.get(&b.key)?.clone();
        (state.opened > 0 && !state.is_finished).then_some((b, state))
    });
    let mut all: Vec<_> = all.collect();
    all.sort_by_key(|(_, s)| std::cmp::Reverse(s.opened));
    all
}

fn draw(ask: &Ask, books: &[(Entry, State)], cache: &std::path::Path) -> Timeline {
    let Some((book, state)) = books.first() else {
        return Timeline::new().at(ask.now, "", |page| {
            let class = "w-full h-full flex-col items-center justify-center gap-2";
            page.link("nothing", "app:byo-reader", class, |page| {
                page.symbol(
                    "nothing-icon",
                    "sf:books.vertical.fill fd:accessories-dictionary",
                    28,
                    "text-fg-faint",
                );
                page.text(
                    "nothing-text",
                    tr!("Open a book in Reader"),
                    "text-xs text-center text-fg-muted",
                );
            });
        });
    };
    let is_small = !ask.is(Size::Medium);
    let (width, height) = if is_small { (50, 74) } else { (80, 118) };
    let class = "bg-linear-to-br from-[#8a5a3b] to-[#4a2c1c]";
    Timeline::new().at(ask.now, class, |page| {
        let open = book.path.to_string_lossy().into_owned();
        let class = match is_small {
            true => "w-full h-full flex-col justify-between",
            false => "w-full h-full flex-row items-center gap-3.5",
        };
        page.link("book", &open, class, |page| {
            let class = format!("w-[{width}px] h-[{height}px] shrink-0 rounded-sm overflow-clip shadow-md flex-row items-center justify-center bg-linear-to-b from-[#e9dcc5] to-[#cdb894]");
            page.view("cover", &class, |page| {
                page.symbol("cover-icon", "sf:book.fill fd:accessories-dictionary", 24, "text-[#8a5a3b]");
                if book.has_cover {
                    let props = [
                        val("path", library::cover(cache, &book.key).to_string_lossy()),
                        val("width", width.to_string()),
                        val("height", height.to_string()),
                        flag("fill"),
                        val("class", "absolute inset-0"),
                    ];
                    page.put("thumbnail", "cover-picture", &props);
                }
            });
            page.view("words", if is_small { "w-full flex-col" } else { "flex-1 min-w-0 flex-col" }, |page| {
                let title = plain::line(&book.title, if is_small { 160 } else { 70 });
                let class = if is_small { "truncate text-xs" } else { "leading-tight text-base" };
                page.text("title", &title, &format!("w-full {class} font-semibold text-white"));
                if !is_small {
                    page.text("author", &plain::line(&book.author, 80), "w-full truncate text-xs text-white/75");
                }
                page.view("bar", "w-full h-1.5 mt-2 rounded-full bg-white/25 overflow-hidden", |page| {
                    let class = format!("h-full w-[{:.1}%] rounded-full bg-[#ffd48a]", state.share * 100.0);
                    page.view("bar-full", &class, |_| ());
                });
                page.text("share", &format!("{:.0}%", state.share * 100.0), "mt-1 text-[10px] font-medium text-white/80");
            });
        });
    })
}

impl Provider for Widgets {
    fn draw(&mut self, ask: &Ask, _: &ObjectTree, _: &Answers) -> Timeline {
        let cache = folders::cache().join("byo-os/reader");
        let states = States::load(Some(folders::data().join("byo-os/reader/books")));
        draw(ask, &current(library::remembered(&cache), &states), &cache)
    }
}
