//! A document with pages that are turned, instead of one below the other: how they are next to each other, and which one someone sees.

use byo_kit::desk::{Desk, Zoom};
use byo_kit::out::val;
use byo_kit::page::{Page, Part};
use byo_kit::turning::{Binding, Place, Spreads, Turner};

use crate::Window;
use crate::drawing::picture;
use crate::layout::{self, Document};

/// How the pages of documents are shown
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// One below the other
    #[default]
    Scroll,
    Single,
    /// As in a book that is open, where the first page is alone at the right
    Double,
}

impl Layout {
    /// As in the settings
    pub fn named(name: &str) -> Self {
        match name {
            "pages" => Self::Single,
            "spread" => Self::Double,
            _ => Self::Scroll,
        }
    }
}

#[derive(Default)]
pub struct Book {
    pub layout: Layout,
    /// One of the pages that someone sees, or has seen last
    pub page: usize,
    pub desk: Desk,
    pub turner: Turner,
    /// Its view is there.
    is_there: bool,
    /// The pages that come next, as they wait for that. So nobody sees how they are made.
    waiting: Vec<Part>,
    /// How many pixels they have. It stays while fingers change the size.
    detail: u32,
}

impl Book {
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            ..Self::default()
        }
    }

    fn is_double(&self) -> bool {
        self.layout == Layout::Double
    }

    fn spreads(&self) -> Spreads {
        Spreads {
            is_double: self.is_double(),
            is_first_alone: true,
        }
    }

    /// Where one is after so many steps
    pub fn step(&self, by: isize, count: usize) -> Option<usize> {
        self.spreads().step(self.page, by, count)
    }

    /// The pages that are there together with one
    fn spread(&self, page: usize, count: usize) -> Vec<Option<usize>> {
        let places = self.spreads().places(page).into_iter();
        places.map(|p| p.filter(|p| *p < count)).collect()
    }

    /// Show another page. The ones before or after this one are turned to. Returns whether it is another one.
    pub fn go(&mut self, to: usize, count: usize) -> bool {
        let to = self.spreads().start(to.min(count.saturating_sub(1)));
        if to == self.spreads().start(self.page) {
            return false;
        }
        if [-1, 1].iter().any(|by| self.step(*by, count) == Some(to)) {
            self.turner.turn_in(to > self.page);
        } else {
            self.turner.leap();
        }
        self.desk.begin(to < self.page, false);
        self.page = to;
        true
    }

    fn binding(&self) -> Binding {
        Binding {
            is_double: self.is_double(),
            is_reversed: false,
        }
    }

    pub fn place(&self, count: usize) -> Place {
        let can = |by| self.step(by, count).is_some();
        Place {
            binding: self.binding(),
            width: self.desk.width(),
            can_go: (can(-1), can(1)),
        }
    }

    /// The space for the pages below the bars has changed, or they have another size.
    pub fn arrange(&mut self, document: &Document, space: (f64, f64)) {
        let (width, height) = document.usual();
        let width = if self.is_double() { 2.0 * width } else { width };
        self.desk
            .arrange((width, height), (space.0, document.free(space)));
    }

    /// Something else is in the window, in its own size or in one that fits.
    pub fn reset(&mut self, zoom: Zoom) {
        self.page = 0;
        self.desk = Desk::default();
        self.desk.zoom = zoom;
        self.turner.lay_down();
    }
}

/// The view `book{n}` with the pages, in front of where they would scroll, or nothing if they do
pub(super) fn draw(n: u64, window: &mut Window, page: &mut Page) {
    let id = format!("book{n}");
    let store = format!("{id}-next");
    let mut book = std::mem::take(&mut window.book);
    if !window.document.is_paged(book.layout) {
        if std::mem::take(&mut book.is_there) {
            page.remove("view", &id);
            book.turner.forget();
            book.waiting.clear();
        }
        window.book = book;
        return;
    }
    book.arrange(&window.document, window.space);
    let (count, top) = (window.document.pages.len(), window.document.top);
    let box_size = window.document.usual();
    if !book.desk.is_held() || book.detail == 0 {
        let scale = book.desk.scale();
        let shown = layout::Page {
            index: 0,
            y: 0.0,
            width: box_size.0 * scale,
            height: box_size.1 * scale,
        };
        book.detail = layout::detail(&shown, 6400);
    }
    page.patch_with("view", &format!("hold{n}"), |page| {
        let cursor = if book.desk.is_larger() {
            "grab"
        } else {
            "default"
        };
        let all = [
            val("class", "absolute inset-0 overflow-clip skin-canvas"),
            val(
                "events",
                "scroll,pointerdown,pointermove,pointerup,pointercancel,dblclick",
            ),
            val("cursor", cursor),
        ];
        page.put_with("view", &id, &all, |page| {
            page.view(&store, "hidden", |_| ());
            let class = format!("absolute inset-x-0 bottom-0 top-[{top}px]");
            page.view(&format!("{id}-desk"), &class, |page| {
                // There is nothing next to the first page.
                let pages = book.spread(book.page, count);
                let class = match pages.contains(&None) {
                    true => "absolute top-0 left-0",
                    false => "absolute top-0 left-0 shadow-md",
                };
                let mut props = vec![val("class", class)];
                props.extend(book.desk.props());
                page.put("view", &format!("{id}-sheets"), &props);
            });
        });
    });
    book.is_there = true;
    let mut turner = std::mem::take(&mut book.turner);

    let round = window.round;
    let sheet = |index: usize| {
        Part::new("view", format!("leaf{n}-{round}-{index}"), |id, page| {
            page.view(id, "absolute inset-0 bg-white", |page| {
                let (width, height) = window.document.fitted(index);
                let props = [
                    val("class", "absolute"),
                    val("left", format!("{:.2}", (box_size.0 - width) / 2.0)),
                    val("top", format!("{:.2}", (box_size.1 - height) / 2.0)),
                    val("width", format!("{width:.2}")),
                    val("height", format!("{height:.2}")),
                ];
                page.put_with("view", &format!("{id}-in"), &props, |page| {
                    let more = [
                        val("page", (index + 1).to_string()),
                        val("detail", book.detail.to_string()),
                    ];
                    picture(n, window, index, &more, page);
                });
            });
        })
    };
    let spread = |at: usize| -> Vec<Part> {
        let pages = book.spread(at, count).into_iter().enumerate();
        pages
            .map(|(i, index)| match index {
                Some(index) => sheet(index),
                None => Part::new("view", format!("{id}-none{i}"), |id, page| {
                    page.view(id, "hidden", |_| ());
                }),
            })
            .collect()
    };
    let next: Vec<Part> = [0, 1, -1]
        .iter()
        .filter_map(|by| book.step(*by, count))
        .flat_map(|at| book.spread(at, count))
        .flatten()
        .map(sheet)
        .collect();
    let held: Vec<bool> = next.iter().map(|p| turner.holds(p.id())).collect();
    let mut sheets = Page::new(());
    let is_new = turner.draw(
        &id,
        "bg-white",
        book.binding(),
        spread(book.page),
        |by| book.step(by, count).map(spread),
        &mut sheets,
    );
    let put = |parts: Vec<&Part>, page: &mut Page| {
        if parts.is_empty() {
            return;
        }
        let mut all = Page::new(());
        all.patch_with("view", &store, |page| {
            parts.into_iter().for_each(|p| p.clone().draw(page));
        });
        page.then(all);
    };
    // Views go with what they are in. So all pages that are still needed leave that first, as they would be made again otherwise.
    if is_new {
        let old = next.iter().zip(held).filter_map(|(part, is_held)| {
            let is_there = is_held || book.waiting.contains(part);
            is_there.then_some(part)
        });
        put(old.collect(), page);
    }
    page.then(sheets);
    let waiting: Vec<Part> = next.into_iter().filter(|p| !turner.holds(p.id())).collect();
    for old in &book.waiting {
        let is_other = waiting.iter().all(|p| p != old);
        if is_other && !turner.holds(old.id()) {
            page.remove("view", old.id());
        }
    }
    let new = waiting.iter();
    let new = new.filter(|p| is_new || !book.waiting.contains(p));
    put(new.collect(), page);
    book.waiting = waiting;
    book.turner = turner;
    window.book = book;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_page_is_alone() {
        let mut book = Book::new(Layout::Double);
        assert_eq!(book.spread(0, 6), [None, Some(0)]);
        assert_eq!((book.step(-1, 6), book.step(1, 6)), (None, Some(1)));
        book.page = 1;
        assert_eq!((book.step(-1, 6), book.step(1, 6)), (Some(0), Some(3)));
        assert_eq!(book.spread(4, 6), [Some(3), Some(4)]);
        assert_eq!(book.spread(5, 6), [Some(5), None]);
        assert!(!book.go(2, 6) && book.go(4, 6));
        assert_eq!(book.page, 3);
        assert_eq!((book.step(1, 6), book.step(1, 5)), (Some(5), None));
        book.layout = Layout::Single;
        assert_eq!((book.step(-1, 6), book.step(1, 6)), (Some(2), Some(4)));
        assert_eq!(book.spread(3, 6), [Some(3)]);
    }
}
