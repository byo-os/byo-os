//! The windows of books: contents, bookmarks, highlights and a search at the side, and the text.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use byo::Prop;
use byo_kit::alert::{self, Alert};
use byo_kit::desk::Zoom;
use byo_kit::mirror::Writing;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut, flag_if};
use byo_kit::props::{get, has, number};
use byo_kit::{files, split};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later};

use super::{APP, App, Win, index_of};
use crate::content::{self, Block, Kind};
use crate::draw::{Entry, button, entries};
use crate::epub::{self, Book, Trouble};
use crate::library::{self, Bookmark, Highlight, Place, State};
use crate::paper::{self, Mark, Spot};
use crate::reading::Reading;
use crate::text::{self, Row};
use crate::work::Done;
use crate::{settings, words};

const LINE: Entry = ("-", "", "");
const MENUS: [(&str, &[Entry]); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("library", tr_later!("Show Library"), "Ctrl+Shift+L"),
            ("export", tr_later!("Export Highlights…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("copy", tr_later!("Copy"), "Ctrl+C"),
            ("select-all", tr_later!("Select All"), "Ctrl+A"),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
            LINE,
            // Translators: Marks the selected text with a color
            ("highlight-yellow", tr_later!("Highlight"), "Ctrl+Shift+H"),
            ("note", tr_later!("Add Note…"), "Ctrl+Shift+N"),
        ],
    ),
    (
        trc_later!("menu", "Go"),
        &[
            ("next", tr_later!("Next Page"), ""),
            ("previous", tr_later!("Previous Page"), ""),
            ("next-chapter", tr_later!("Next Chapter"), "Ctrl+Alt+Right"),
            (
                "previous-chapter",
                tr_later!("Previous Chapter"),
                "Ctrl+Alt+Left",
            ),
            LINE,
            ("back", tr_later!("Go Back"), "Ctrl+["),
            ("start", tr_later!("Beginning of Book"), ""),
            LINE,
            ("bookmark", tr_later!("Bookmark This Page"), "Ctrl+D"),
            ("speak", tr_later!("Speak Text"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("larger", tr_later!("Larger Text"), "Ctrl+="),
            ("smaller", tr_later!("Smaller Text"), "Ctrl+-"),
            LINE,
            ("zoom-in", tr_later!("Zoom In"), "Ctrl+Alt+="),
            ("zoom-out", tr_later!("Zoom Out"), "Ctrl+Alt+-"),
            ("zoom-actual", tr_later!("Actual Size"), "Ctrl+0"),
            ("zoom-fit", tr_later!("Zoom to Fit"), "Ctrl+9"),
            LINE,
            ("layout-pages", tr_later!("Single Page"), ""),
            ("layout-spread", tr_later!("Two Pages"), ""),
            ("layout-scroll", tr_later!("Continuous Scroll"), ""),
            LINE,
            ("fullscreen", tr_later!("Enter Full Screen"), "Ctrl+Alt+F"),
        ],
    ),
];

/// A book that was opened, and how one like it is usually written
pub type Opened = (Box<Book>, Option<Writing>);

const MOST_HITS: usize = 500;
/// How many letters are around what was found
const AROUND: usize = 40;
const NARROW: f64 = 672.0;
/// How far an arrow key moves pages that are larger than the window
const STEP: f64 = 60.0;

/// Where a text was found
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub place: Place,
    pub to: Spot,
    /// What is around it
    pub text: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Side {
    #[default]
    Contents,
    Bookmarks,
    Highlights,
    Search,
}

impl Side {
    const ALL: [(Self, &str, &str); 4] = [
        // Translators: The table of contents of a book
        (Self::Contents, "contents", tr_later!("Contents")),
        (Self::Bookmarks, "bookmarks", tr_later!("Bookmarks")),
        (
            Self::Highlights,
            "highlights",
            trc_later!("marked text", "Highlights"),
        ),
        (Self::Search, "search", tr_later!("noun", "Search")),
    ];
}

#[derive(Default)]
struct Drawn {
    props: Vec<(&'static str, Vec<Prop>)>,
    bar: Parts,
    top: Parts,
    rows: Parts,
    titles: Parts,
    doing: byo_kit::activity::Activity,
}

pub struct BookWindow {
    pub number: u64,
    pub reading: Reading,
    path: PathBuf,
    /// What its state is kept as
    pub key: String,
    title: String,
    author: String,
    language: String,
    book: Arc<Mutex<Book>>,
    /// How large each page file is, which says how far someone is
    sizes: Vec<u64>,
    contents: Vec<epub::Entry>,
    /// Pages go from right to left, as the book says. `reading` has how it is now.
    is_reversed: bool,
    /// How the page file that is shown is written, if it says so, and what someone has chosen
    own_writing: Option<Writing>,
    /// How a book in its language usually is
    usual_writing: Option<Writing>,
    writing: String,
    state: State,
    /// The page file that is shown, all that is in it, and the part of that which is laid out
    page: usize,
    blocks: Vec<Block>,
    parts: Vec<Range<usize>>,
    part: usize,
    side: Side,
    /// The side is there, if there is only space for one of the two.
    shows_side: bool,
    width: f64,
    is_full: bool,
    typed: String,
    found: Vec<Hit>,
    /// The number of the search that we wait for
    asked: Option<u64>,
    /// What was found last, which is marked
    marked: Option<(Place, Spot)>,
    /// Where someone was before they followed a link
    past: Vec<Place>,
    /// What a menu or an alert is about
    about: Option<usize>,
    drawn: Drawn,
}

/// The number of the window that an ID belongs to: 3 for `b3-side`
pub fn number_of(id: &str) -> Option<u64> {
    let id = id.strip_prefix('b')?;
    id.split('-').next()?.parse().ok()
}

fn lock(book: &Mutex<Book>) -> MutexGuard<'_, Book> {
    book.lock().unwrap_or_else(PoisonError::into_inner)
}

fn hits(book: &Mutex<Book>, count: usize, text: &str) -> Vec<Hit> {
    let mut all = Vec::new();
    for page in 0..count {
        // Someone may want to go on reading meanwhile.
        let blocks = lock(book).read_page(page);
        for (from, to) in paper::find(&blocks, text, MOST_HITS - all.len()) {
            let whole: Vec<char> = blocks[from.block].text().chars().collect();
            let start = from.at.saturating_sub(AROUND);
            let end = (to.at + AROUND).min(whole.len());
            let around: String = whole[start..end].iter().collect();
            let dots = if start > 0 { "…" } else { "" };
            all.push(Hit {
                place: Place { page, spot: from },
                to,
                text: format!(
                    "{dots}{}",
                    around.split_whitespace().collect::<Vec<_>>().join(" ")
                ),
            });
        }
        if all.len() >= MOST_HITS {
            break;
        }
    }
    all
}

impl BookWindow {
    fn id(&self, what: &str) -> String {
        format!("b{}-{what}", self.number)
    }

    fn window(&self) -> String {
        format!("b{}", self.number)
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < NARROW
    }

    /// The first block of the part that is laid out
    fn offset(&self) -> usize {
        self.parts.get(self.part).map_or(0, |p| p.start)
    }

    fn place(&self) -> Place {
        let spot = self.reading.spot;
        Place {
            page: self.page,
            spot: Spot::new(spot.block + self.offset(), spot.at),
        }
    }

    /// What one sees now, as places in the page file
    fn seen(&self) -> (Spot, Spot) {
        let (from, to) = self.reading.seen();
        let whole = |s: Spot| Spot::new(s.block + self.offset(), s.at);
        (whole(from), whole(to))
    }

    /// How far someone is in the book, from 0 to 1
    fn share(&self) -> f64 {
        let all: u64 = self.sizes.iter().sum();
        let before: u64 = self.sizes.iter().take(self.page).sum();
        let size = self.sizes.get(self.page).copied().unwrap_or(0) as f64;
        // All parts of a page are about equally long.
        let parts = self.parts.len().max(1) as f64;
        let inside = (self.part as f64 + self.reading.share()) / parts;
        ((before as f64 + size * inside) / (all.max(1)) as f64).clamp(0.0, 1.0)
    }

    /// Show another place. `None` is the end of the page file.
    fn go(&mut self, page: usize, spot: Option<Spot>, out: &mut Page) {
        let is_same = page == self.page && !self.blocks.is_empty();
        if !is_same {
            self.page = page;
            let mut book = lock(&self.book);
            self.blocks = book.read_page(page);
            self.own_writing = book.writing;
            drop(book);
            // Pictures of all books are in one place.
            for block in &mut self.blocks {
                if let Kind::Picture { key, .. } = &mut block.kind {
                    *key = format!("b{}:{key}", self.number);
                }
            }
            self.parts = content::parts(&self.blocks);
            // What was there before isn't shown any more.
            self.reading.set(Vec::new(), None);
            self.show_writing();
        }
        let part = match spot {
            Some(spot) => self
                .parts
                .iter()
                .position(|p| p.contains(&spot.block))
                .unwrap_or(0),
            None => self.parts.len().saturating_sub(1),
        };
        let is_same = is_same && part == self.part;
        self.part = part;
        let offset = self.offset();
        let spot = spot.map(|s| Spot::new(s.block.saturating_sub(offset), s.at));
        match (is_same, spot) {
            (true, Some(spot)) => self.reading.go(spot, out),
            _ => {
                self.show_part(spot);
            }
        }
    }

    /// Lay out what is at `part` of the page file.
    fn show_part(&mut self, spot: Option<Spot>) {
        // Some page files before it can have nothing in them that we show.
        let is_empty = |i| lock(&self.book).read_page(i).is_empty();
        self.reading.begins = self.part == 0 && (0..self.page).all(is_empty);
        let range = self.parts.get(self.part).cloned().unwrap_or(0..0);
        self.reading.set(self.blocks[range].to_vec(), spot);
    }

    /// Write it as the book says, or as someone wants it.
    fn show_writing(&mut self) {
        let writing = settings::writing(
            &self.writing,
            self.own_writing,
            self.usual_writing,
            &self.reading.paper.language,
        );
        self.reading.set_writing(writing);
        self.reading.is_reversed = match writing {
            Writing::VerticalRl => true,
            Writing::VerticalLr => false,
            // Its pages only go to the left because of its lines.
            Writing::Horizontal => {
                let was = self.own_writing.unwrap_or_default();
                self.is_reversed && !was.is_vertical()
            }
        };
    }

    /// The place of an `id` in a page file, which is its start if there is no such thing
    fn anchor(&mut self, page: usize, anchor: &str) -> Spot {
        let find = |blocks: &[Block]| {
            blocks
                .iter()
                .position(|b| b.anchors.iter().any(|a| a == anchor))
        };
        let block = match (anchor.is_empty(), page == self.page) {
            (true, _) => None,
            (false, true) => find(&self.blocks),
            (false, false) => find(&lock(&self.book).read_page(page)),
        };
        Spot::new(block.unwrap_or(0), 0)
    }

    /// The entry of the contents that someone is in
    fn chapter(&self) -> Option<usize> {
        let here = self.place();
        let is_before = |e: &epub::Entry| {
            if e.page != here.page || e.anchor.is_empty() {
                return e.page <= here.page;
            }
            let block = self
                .blocks
                .iter()
                .position(|b| b.anchors.contains(&e.anchor));
            block.is_none_or(|b| b <= here.spot.block)
        };
        self.contents.iter().rposition(is_before)
    }

    /// The bookmark of what one sees now
    fn bookmark(&self) -> Option<usize> {
        let (from, to) = self.seen();
        let is_here = |b: &Bookmark| {
            let spot = b.place.spot;
            b.place.page == self.page && (spot == from || from <= spot && spot < to)
        };
        self.state.bookmarks.iter().position(is_here)
    }

    /// The highlight at a place in the part that is shown
    fn highlight_at(&self, spot: Spot) -> Option<usize> {
        let spot = Spot::new(spot.block + self.offset(), spot.at);
        let is_there =
            |h: &Highlight| h.from.page == self.page && h.from.spot <= spot && spot < h.to;
        self.state.highlights.iter().position(is_there)
    }

    fn marks(&self) -> Vec<Mark> {
        let Some(range) = self.parts.get(self.part) else {
            return Vec::new();
        };
        let mark = |page: usize, from: Spot, to: Spot, class: &str| {
            let is_here = page == self.page && from.block < range.end && to.block >= range.start;
            let inside = |s: Spot| match s.block < range.start {
                true => Spot::default(),
                false => Spot::new(s.block - range.start, s.at),
            };
            is_here.then(|| Mark {
                from: inside(from),
                to: inside(to),
                class: class.to_owned(),
            })
        };
        let highlights = self.state.highlights.iter();
        let highlights = highlights.filter_map(|h| {
            let class = library::class_of(&h.color);
            // One with a note has a line below it.
            let line = if h.note.is_empty() {
                ""
            } else {
                " border-b-2 border-accent"
            };
            mark(h.from.page, h.from.spot, h.to, &format!("{class}{line}"))
        });
        let found = self
            .marked
            .and_then(|(from, to)| mark(from.page, from.spot, to, "bg-accent/35"));
        highlights.chain(found).collect()
    }

    /// How the text goes on from a place
    fn text_at(&self, spot: Spot) -> String {
        let blocks = self.blocks.iter().skip(spot.block);
        let mut text = String::new();
        for (i, block) in blocks.enumerate().take(5) {
            let skipped = if i == 0 { spot.at } else { 0 };
            text.extend(block.text().chars().skip(skipped));
            text.push(' ');
            if text.len() > 200 {
                break;
            }
        }
        cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), 120)
    }

    fn can(&self, name: &str) -> bool {
        match name {
            "copy" => self.reading.paper.selected().is_some(),
            "zoom-in" => self.reading.is_fixed() && self.reading.desk.next(true).is_some(),
            "zoom-out" => self.reading.is_fixed() && self.reading.desk.next(false).is_some(),
            "zoom-actual" | "zoom-fit" => self.reading.is_fixed(),
            "back" => !self.past.is_empty(),
            "export" => !self.state.highlights.is_empty(),
            "note" => self.reading.paper.selected().is_some(),
            "next-chapter" => self.chapter().map_or(0, |c| c + 1) < self.contents.len(),
            "previous-chapter" => self.chapter().is_some_and(|c| c > 0),
            _ if name.starts_with("highlight-") => self.reading.paper.selected().is_some(),
            _ => true,
        }
    }
}

impl App {
    fn book(&mut self, number: u64) -> Option<&mut BookWindow> {
        self.books.iter_mut().find(|b| b.number == number)
    }

    pub fn language(&self, number: u64) -> String {
        let book = self.books.iter().find(|b| b.number == number);
        book.map_or(String::new(), |b| b.language.clone())
    }

    /// Open the file of a book, or bring its window to the front.
    pub fn open_book(&mut self, path: PathBuf) {
        if let Some(book) = self.books.iter().find(|b| b.path == path) {
            let window = book.window();
            return self.page(|page| page.message("activate", &window, &[]));
        }
        if self.opening.values().any(|p| *p == path) {
            return;
        }
        let number = self.number();
        self.opening.insert(number, path.clone());
        let cache = self.folders.cache.clone();
        self.workers.add(Box::new(move || {
            let mut book = Book::open(&path);
            // One from elsewhere has no picture yet.
            if let (Ok(book), Some(cache)) = (&mut book, cache) {
                library::make_cover(book, &cache);
            }
            let book = book.map(|mut book| {
                let usual = book.usual_writing();
                (Box::new(book), usual)
            });
            Done::Book(number, book)
        }));
    }

    pub fn book_opened(&mut self, number: u64, result: Result<Opened, Trouble>) {
        let Some(path) = self.opening.remove(&number) else {
            return;
        };
        let (book, usual_writing) = match result {
            Ok((book, usual)) => (*book, usual),
            Err(trouble) => {
                let (title, text) = trouble.text();
                // It is a window of its own, so the library should be there after it.
                self.show();
                return self.alert("alert-info", "w", title, text);
            }
        };
        let key = library::key(&book.about);
        if let Some(open) = self.books.iter().find(|b| b.key == key) {
            // A copy of one that is open. Both would write the same notes.
            return self.open_book(open.path.clone());
        }
        let mut state = self.states.get(&key).cloned().unwrap_or_default();
        state.opened = self.now;
        let title = match book.about.title.as_str() {
            "" => library::name_of(&path),
            title => byo_kit::out::clean(title, 300),
        };
        let mut reading = Reading::new(&format!("b{number}"));
        // Some have several, or a whole sentence.
        let language = book.about.language.split([' ', ',', ';']).next();
        let is_code = |l: &&str| {
            (2..=20).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        reading.paper.language = language.filter(is_code).unwrap_or_default().to_owned();
        let mut window = BookWindow {
            number,
            reading,
            path,
            key,
            title,
            author: book.about.authors.join(", "),
            language: book.about.language.clone(),
            sizes: book.pages.iter().map(|(_, size)| *size).collect(),
            contents: book.contents.clone(),
            is_reversed: book.is_reversed,
            own_writing: None,
            usual_writing,
            writing: self.settings.get("writing").to_owned(),
            book: Arc::new(Mutex::new(book)),
            page: usize::MAX,
            blocks: Vec::new(),
            parts: Vec::new(),
            part: 0,
            side: Side::Contents,
            shows_side: false,
            width: 0.0,
            is_full: false,
            typed: String::new(),
            found: Vec::new(),
            asked: None,
            marked: None,
            past: Vec::new(),
            about: None,
            state,
            drawn: Drawn::default(),
        };
        let mut place = window.state.place;
        // Another edition can have fewer.
        if place.page >= window.sizes.len() {
            place = Place::default();
        }
        window.reading.set_paged(self.is_paged(), self.wants_two());
        window.reading.set_sheet(settings::paper(&self.settings));
        window.reading.desk.zoom = Zoom::named(self.settings.get("zoom"));
        window.reading.turner.look = self.turning();
        self.page(|page| {
            draw_window(&window, page);
            window.go(place.page, Some(place.spot), page);
            page.focus(&window.id("body"), "");
        });
        self.books.push(window);
        self.is_dirty = true;
    }

    /// Where the file is that a picture of a book is in
    pub fn book_picture(&self, key: &str) -> Option<(Arc<Mutex<Book>>, String)> {
        let (start, path) = key.split_once(':')?;
        let number = number_of(start)?;
        let book = self.books.iter().find(|b| b.number == number)?;
        Some((book.book.clone(), path.to_owned()))
    }

    /// Someone is somewhere else in a book now.
    pub fn remember(&mut self, number: u64) {
        if let Some(book) = self.book(number) {
            book.state.place = book.place();
            book.state.share = book.share();
            book.state.is_finished |= book.state.share >= 0.999;
        }
    }

    fn save_book(&mut self, number: u64) {
        self.remember(number);
        let Some(book) = self.books.iter().find(|b| b.number == number) else {
            return;
        };
        if let Err(e) = self.states.put(&book.key, book.state.clone()) {
            tracing::error!("can't save the state of a book: {e}");
            self.tell(tr!("Your place in the book couldn’t be saved to the disk."));
        }
    }

    pub fn save_books(&mut self) {
        let numbers: Vec<_> = self.books.iter().map(|b| b.number).collect();
        numbers.into_iter().for_each(|n| self.save_book(n));
    }

    fn close_book(&mut self, number: u64) {
        self.save_book(number);
        if self
            .speaking
            .as_ref()
            .is_some_and(|s| s.win == Win::Book(number))
        {
            self.stop_speaking();
        }
        let book = self.books.iter_mut().find(|b| b.number == number);
        let doing = book.map(|b| std::mem::take(&mut b.drawn.doing));
        self.books.retain(|b| b.number != number);
        byo_kit::device::forget(&format!("b{number}"));
        self.page(|page| {
            doing.unwrap_or_default().end(page);
            page.remove("menu", &format!("b{number}-bar"));
            page.remove("app-window", &format!("b{number}"));
        });
        self.is_dirty = true;
    }

    pub fn close_books(&mut self) {
        let numbers: Vec<_> = self.books.iter().map(|b| b.number).collect();
        numbers.into_iter().for_each(|n| self.close_book(n));
    }

    pub fn show_layout(&mut self) {
        let (is_paged, wants_two) = (self.is_paged(), self.wants_two());
        let sheet = settings::paper(&self.settings);
        let look = self.turning();
        let writing = self.settings.get("writing");
        let zoom = Zoom::named(self.settings.get("zoom"));
        for book in &mut self.books {
            book.reading.set_paged(is_paged, wants_two);
            book.reading.set_sheet(sheet);
            if book.reading.desk.zoom.name() != zoom.name() {
                book.reading.zoom(zoom);
            }
            book.reading.turner.look = look;
            if book.writing != writing {
                writing.clone_into(&mut book.writing);
                book.show_writing();
            }
        }
    }

    // -- Going somewhere ------------------------------------------------------------------

    fn go_in_book(&mut self, number: u64, place: Place) {
        let out = self.out.clone();
        if let Some(book) = self.book(number) {
            let mut page = Page::new(());
            book.shows_side = false;
            book.go(
                place.page.min(book.sizes.len() - 1),
                Some(place.spot),
                &mut page,
            );
            page.send(&out);
        }
        self.save_book(number);
        self.is_dirty = true;
    }

    /// The same, so that someone can go back
    fn leap(&mut self, number: u64, place: Place) {
        if let Some(book) = self.book(number) {
            let here = book.place();
            book.past.push(here);
        }
        self.go_in_book(number, place);
    }

    pub fn has_next(&self, number: u64) -> bool {
        let book = self.books.iter().find(|b| b.number == number);
        book.is_some_and(|b| b.part + 1 < b.parts.len() || b.page + 1 < b.sizes.len())
    }

    /// What comes after the last page of what is laid out, or before its first one
    pub fn step_part(&mut self, number: u64, by: isize) {
        let out = self.out.clone();
        let Some(book) = self.book(number) else {
            return;
        };
        let mut page = Page::new(());
        // Some page files have nothing in them that we show.
        let is_empty = |b: &BookWindow, i: usize| lock(&b.book).read_page(i).is_empty();
        if by > 0 {
            let later = (book.page + 1..book.sizes.len()).find(|i| !is_empty(book, *i));
            if let Some(next) = book.parts.get(book.part + 1).map(|p| p.start) {
                book.go(book.page, Some(Spot::new(next, 0)), &mut page);
                book.reading.turn_in(true);
            } else if let Some(later) = later {
                book.go(later, Some(Spot::default()), &mut page);
                book.reading.turn_in(true);
            } else {
                book.state.is_finished = true;
            }
        } else if book.part > 0 {
            // The last page of the part before
            book.part -= 1;
            book.show_part(None);
            book.reading.turn_in(false);
        } else if let Some(earlier) = (0..book.page).rev().find(|i| !is_empty(book, *i)) {
            book.go(earlier, None, &mut page);
            book.reading.turn_in(false);
        }
        page.send(&out);
        self.save_book(number);
        self.is_dirty = true;
    }

    /// A link was pressed: to somewhere in the book, or to a website.
    pub fn follow(&mut self, number: u64, link: &str, event: &[Prop]) {
        let Some((page, anchor)) = epub::place(link) else {
            return self.open_link(link, event);
        };
        let Some(book) = self.book(number) else {
            return;
        };
        let spot = book.anchor(page, anchor);
        self.leap(number, Place { page, spot });
    }

    fn step_chapter(&mut self, number: u64, by: isize) {
        let Some(book) = self.book(number) else {
            return;
        };
        let to = match book.chapter() {
            Some(chapter) => chapter.checked_add_signed(by),
            None => Some(0),
        };
        if let Some(to) = to {
            self.open_entry(number, to, false);
        }
    }

    fn open_entry(&mut self, number: u64, at: usize, can_go_back: bool) {
        let Some(book) = self.book(number) else {
            return;
        };
        let Some(entry) = book.contents.get(at).cloned() else {
            return;
        };
        let spot = book.anchor(entry.page, &entry.anchor);
        let place = Place {
            page: entry.page,
            spot,
        };
        match can_go_back {
            true => self.leap(number, place),
            false => self.go_in_book(number, place),
        }
    }

    // -- What people do -------------------------------------------------------------------

    /// Something was pressed that is no link: a highlight, or the edge of a page.
    pub fn pressed_in_book(&mut self, number: u64, spot: Spot, event: &[Prop]) {
        let is_finger = byo_kit::device::is_finger(&format!("b{number}"), event);
        let Some(book) = self.book(number) else {
            return;
        };
        if let Some(at) = book.highlight_at(spot) {
            let highlight = &book.state.highlights[at];
            let colors = library::COLORS.iter();
            let mut rows: Vec<_> = colors
                .map(|(name, label, _)| {
                    Row::check(
                        &format!("color-{name}"),
                        label,
                        "radio",
                        highlight.color == *name,
                    )
                })
                .collect();
            let note = if highlight.note.is_empty() {
                tr!("Add Note…")
            } else {
                tr!("Edit Note…")
            };
            rows.extend([Row::Line, Row::new("edit-note", note)]);
            rows.extend(
                (!highlight.note.is_empty()).then(|| Row::new("delete-note", tr!("Delete Note"))),
            );
            rows.extend([
                Row::new("copy-highlight", tr!("Copy")),
                Row::new("remove-highlight", tr!("Remove Highlight")),
            ]);
            self.open_popup(Win::Book(number), rows, event);
            if let Some(popup) = &mut self.popup {
                popup.highlight = Some(at);
            }
            return;
        }
        // With a finger, the edges turn pages. With a mouse, it is easier to miss a word than a button.
        if is_finger && book.reading.is_paged {
            let (Some(x), Some(width)) = (number_in(event, "x"), number_in(event, "width")) else {
                return;
            };
            let is_left = x < width * 0.3;
            if is_left || x > width * 0.7 {
                let by = if is_left == book.reading.is_reversed {
                    1
                } else {
                    -1
                };
                self.turn(Win::Book(number), by);
            }
        }
    }

    fn highlight(&mut self, number: u64, color: &str) -> Option<usize> {
        let now = self.now;
        let book = self.book(number)?;
        let (from, to) = book.reading.paper.selected()?;
        let offset = book.offset();
        let mut new = Highlight {
            from: Place {
                page: book.page,
                spot: Spot::new(from.block + offset, from.at),
            },
            to: Spot::new(to.block + offset, to.at),
            color: color.to_owned(),
            text: book.reading.paper.selected_text(),
            note: String::new(),
            made: now,
        };
        book.reading.paper.selection = None;
        // One in the same place is another color for it, and keeps the note.
        let all = &mut book.state.highlights;
        if let Some(old) = all
            .iter_mut()
            .find(|h| (h.from, h.to) == (new.from, new.to))
        {
            new.note = std::mem::take(&mut old.note);
        }
        book.state
            .highlights
            .retain(|h| (h.from, h.to) != (new.from, new.to));
        let at = book
            .state
            .highlights
            .partition_point(|h| h.from <= new.from);
        book.state.highlights.insert(at, new);
        self.save_book(number);
        Some(at)
    }

    fn ask_note(&mut self, number: u64, at: usize) {
        let Some(book) = self.book(number) else {
            return;
        };
        let Some(note) = book.state.highlights.get(at).map(|h| h.note.clone()) else {
            return;
        };
        book.about = Some(at);
        let window = book.window();
        self.page(|page| {
            Alert::new(trc!("book", "Note"))
                .field(&note, trc!("book", "Note"))
                .button("ok", tr!("Save"))
                .cancel()
                .parent(&window)
                .put(&format!("{window}-alert-note"), page);
        });
    }

    fn toggle_bookmark(&mut self, number: u64) {
        let now = self.now;
        let Some(book) = self.book(number) else {
            return;
        };
        match book.bookmark() {
            Some(at) => drop(book.state.bookmarks.remove(at)),
            None => {
                let place = book.place();
                let text = book.text_at(place.spot);
                let at = book.state.bookmarks.partition_point(|b| b.place <= place);
                book.state.bookmarks.insert(
                    at,
                    Bookmark {
                        place,
                        text,
                        made: now,
                    },
                );
            }
        }
        self.save_book(number);
    }

    fn search_book(&mut self, number: u64) {
        let search = self.number();
        let Some(book) = self.book(number) else {
            return;
        };
        book.found.clear();
        book.marked = None;
        let text = book.typed.trim().to_owned();
        if text.is_empty() {
            book.asked = None;
            return;
        }
        book.asked = Some(search);
        let (file, count) = (book.book.clone(), book.sizes.len());
        self.workers.add(Box::new(move || {
            Done::Search(search, hits(&file, count, &text))
        }));
    }

    pub fn book_searched(&mut self, search: u64, found: Vec<Hit>) {
        if let Some(book) = self.books.iter_mut().find(|b| b.asked == Some(search)) {
            book.asked = None;
            book.found = found;
        }
    }

    /// Something from a menu, the toolbar or a key of a book. Returns whether there was something to do.
    pub fn act_in_book(&mut self, number: u64, name: &str, event: &[Prop]) -> bool {
        let seat = get(event, "seat").unwrap_or_default().to_owned();
        let picked = self.popup.as_ref().and_then(|p| p.highlight);
        if !self.book(number).is_some_and(|b| b.can(name)) {
            return false;
        }
        let win = Win::Book(number);
        if let Some(done) = self.act_on_text(win, name, event) {
            return done;
        }
        let Some(book) = self.book(number) else {
            return false;
        };
        let window = book.window();
        match name {
            "library" => {
                self.show();
                self.choose(crate::feeds::Choice::Books);
                self.step = super::Step::List;
            }
            "close" => self.close_book(number),
            "next" | "previous" => self.turn(win, if name == "next" { 1 } else { -1 }),
            "next-chapter" => self.step_chapter(number, 1),
            "previous-chapter" => self.step_chapter(number, -1),
            "start" => self.leap(number, Place::default()),
            "back" => {
                if let Some(place) = book.past.pop() {
                    self.go_in_book(number, place);
                }
            }
            "bookmark" => self.toggle_bookmark(number),
            "contents" => book.shows_side = true,
            "find" => {
                (book.side, book.shows_side) = (Side::Search, true);
                let field = book.id("find");
                self.draw();
                self.page(|page| page.focus(&field, &seat));
            }
            "note" => {
                if let Some(at) = self.highlight(number, "yellow") {
                    self.ask_note(number, at);
                }
            }
            "export" => {
                let props = [
                    val("mode", "save"),
                    val("title", tr!("Export Highlights")),
                    val(
                        "name",
                        format!("{}.md", book.title.replace(['/', '\n'], " ")),
                    ),
                    val("parent", &*window),
                ];
                self.page(|page| page.put("file-dialog", &format!("{window}-export"), &props));
            }
            "fullscreen" => {
                let is_full = book.is_full;
                self.page(|page| page.toggle_full(&window, is_full));
            }
            _ => {
                if let Some(color) = name.strip_prefix("highlight-") {
                    return self.highlight(number, color).is_some();
                }
                return picked.is_some_and(|at| self.act_on_highlight(number, at, name, &seat));
            }
        }
        true
    }

    fn act_on_highlight(&mut self, number: u64, at: usize, name: &str, seat: &str) -> bool {
        let Some(book) = self.book(number) else {
            return false;
        };
        let Some(highlight) = book.state.highlights.get_mut(at) else {
            return false;
        };
        match name {
            "edit-note" => self.ask_note(number, at),
            "delete-note" => highlight.note.clear(),
            "copy-highlight" => {
                let text = highlight.text.clone();
                self.copy(text, seat);
            }
            "remove-highlight" => drop(book.state.highlights.remove(at)),
            _ => match name.strip_prefix("color-") {
                Some(color) => color.clone_into(&mut highlight.color),
                None => return false,
            },
        }
        self.save_book(number);
        true
    }

    pub fn book_event(&mut self, number: u64, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let now = self.now;
        let Some(book) = self.book(number) else {
            return false;
        };
        let window = book.window();
        let part = id
            .strip_prefix(&*window)
            .unwrap_or_default()
            .trim_start_matches('-');
        match (part, kind) {
            ("", "close") => self.close_book(number),
            ("", "configure") => {
                byo_kit::device::configured(&window, props);
                book.is_full = get(props, "mode") == Some("fullscreen");
                self.configure(&window, props);
            }
            ("", "activate") => self.page(|page| page.focus(&format!("{window}-body"), &seat)),
            ("body", "resize") => {}
            ("size", "resize") => book.width = number_in(props, "width").unwrap_or(0.0),
            ("body", "keydown") => return self.book_key(number, props),
            ("nav", "back") => book.shows_side = false,
            ("side", "change") => {
                let value = get(props, "value").unwrap_or_default();
                let side = Side::ALL.iter().find(|(_, name, _)| *name == value);
                book.side = side.map_or(Side::Contents, |s| s.0);
            }
            ("find", "input" | "change") => {
                get(props, "value")
                    .unwrap_or_default()
                    .clone_into(&mut book.typed);
                if kind == "change" {
                    self.search_book(number);
                }
            }
            ("list", "select") => {
                let Some(at) = get(props, "selected").and_then(|s| s.parse::<usize>().ok()) else {
                    return true;
                };
                let place = match book.side {
                    Side::Contents => {
                        self.open_entry(number, at, true);
                        return true;
                    }
                    Side::Bookmarks => book.state.bookmarks.get(at).map(|b| b.place),
                    Side::Highlights => book.state.highlights.get(at).map(|h| h.from),
                    Side::Search => {
                        let hit = book.found.get(at);
                        book.marked = hit.map(|h| (h.place, h.to));
                        hit.map(|h| h.place)
                    }
                };
                if let Some(place) = place {
                    self.leap(number, place);
                }
            }
            (_, "press") if part.starts_with("row-") => {
                // The button of a row takes it away.
                let at = index_of(part, "row-").unwrap_or(usize::MAX);
                match book.side {
                    Side::Bookmarks if at < book.state.bookmarks.len() => {
                        drop(book.state.bookmarks.remove(at))
                    }
                    Side::Highlights if at < book.state.highlights.len() => {
                        drop(book.state.highlights.remove(at))
                    }
                    _ => return false,
                }
                self.save_book(number);
            }
            ("alert-note", "press" | "close") => {
                self.page(|page| page.remove("alert", id));
                let answer = alert::Answer::of(props);
                let Some(book) = self.book(number) else {
                    return true;
                };
                let highlight = book
                    .about
                    .take()
                    .and_then(|at| book.state.highlights.get_mut(at));
                if let (Some(highlight), "ok") = (highlight, answer.button) {
                    answer.text.trim().clone_into(&mut highlight.note);
                    highlight.made = now;
                    self.save_book(number);
                }
            }
            ("export", "select" | "close") => {
                let text = library::export(&book.title, &book.author, &book.state.highlights);
                self.page(|page| page.remove("file-dialog", id));
                let path = get(props, "paths").and_then(|p| p.lines().next());
                if let Some(Err(e)) = path.map(|p| files::write(p.as_ref(), text)) {
                    tracing::error!("can't export: {e}");
                    let id = format!("{window}-alert-info");
                    self.alert(
                        &id,
                        &window,
                        tr!("The highlights couldn’t be exported"),
                        tr!("The file couldn’t be written."),
                    );
                }
            }
            ("alert-info", _) => self.page(|page| page.remove("alert", id)),
            (_, "press" | "activate") => {
                let name = part
                    .split_once('-')
                    .filter(|(start, _)| matches!(*start, "do" | "menu"));
                return name.is_some_and(|(_, name)| self.act_in_book(number, name, props));
            }
            _ => return false,
        }
        self.is_dirty = true;
        true
    }

    fn book_key(&mut self, number: u64, props: &[Prop]) -> bool {
        let target = get(props, "target").unwrap_or_default();
        let target = target.rsplit(':').next().unwrap_or_default();
        let is_finding = target.ends_with("-find");
        let is_in_list = target.ends_with("-list") || target.contains("-row-");
        let found = byo_kit::menus::pressed(&MENUS, props);
        if let Some(name) = found {
            let is_about_text = is_finding && matches!(name, "copy" | "select-all");
            return !is_about_text && self.act_in_book(number, name, props);
        }
        if is_finding
            || ["mod-ctrl", "mod-meta", "mod-alt"]
                .iter()
                .any(|m| has(props, m))
        {
            return false;
        }
        let Some(book) = self.book(number) else {
            return false;
        };
        let forward = if book.reading.is_reversed { -1 } else { 1 };
        let is_paged = book.reading.is_paged;
        let key = get(props, "key").unwrap_or_default();
        // Where pages are larger than the window, there is more to see first.
        let has_moved = !is_in_list
            && match key {
                " " | "Space" => {
                    let by = if has(props, "mod-shift") { -1 } else { 1 };
                    book.reading.move_by_screen(by)
                }
                "PageDown" => book.reading.move_by_screen(1),
                "PageUp" => book.reading.move_by_screen(-1),
                "ArrowDown" | "Down" => book.reading.move_by((0.0, -STEP)),
                "ArrowUp" | "Up" => book.reading.move_by((0.0, STEP)),
                _ => false,
            };
        if has_moved {
            self.is_dirty = true;
            return true;
        }
        let by = match key {
            "Escape" if book.reading.paper.selection.is_some() => {
                book.reading.paper.selection = None;
                0
            }
            "Escape" if book.shows_side && book.is_narrow() => {
                book.shows_side = false;
                0
            }
            _ if is_in_list => return false,
            " " | "Space" => match has(props, "mod-shift") {
                true => -1,
                false => 1,
            },
            "PageDown" => 1,
            "PageUp" => -1,
            "ArrowRight" | "Right" => forward,
            "ArrowLeft" | "Left" => -forward,
            "ArrowDown" | "Down" if is_paged => 1,
            "ArrowUp" | "Up" if is_paged => -1,
            _ => return false,
        };
        if by != 0 {
            self.turn(Win::Book(number), by);
        }
        self.is_dirty = true;
        true
    }

    // -- Drawing ------------------------------------------------------------------------------

    pub fn draw_books(&mut self, page: &mut Page) {
        let style = settings::style(&self.settings);
        for i in 0..self.books.len() {
            let spoken = self.spoken_mark(Win::Book(self.books[i].number));
            let (can_grow, can_shrink) = (
                settings::resized(&self.settings, true).is_some(),
                settings::resized(&self.settings, false).is_some(),
            );
            let book = &mut self.books[i];
            let mut drawn = std::mem::take(&mut book.drawn);
            drawn.update(book, (can_grow, can_shrink), page);
            book.drawn = drawn;
            let mut marks = book.marks();
            marks.extend(spoken);
            let foot = foot(book, style.colors.faint);
            let place = book.id("content");
            book.reading.draw(
                &place,
                &style,
                &marks,
                &mut self.pictures,
                (None, Some(foot)),
                page,
            );
        }
    }
}

fn number_in(props: &[Prop], name: &str) -> Option<f64> {
    number(props, name)
}

/// Below the page, or after the end of what is scrolled
fn foot(book: &BookWindow, class: &str) -> Part {
    let share = words::share(book.share());
    let text = match book.reading.page() {
        Some((page, last, count)) if last > page => tr!(
            // Translators: Two pages that are shown next to each other, such as 3 and 4 of 12
            "Pages {page}–{last} of {count} in this section · {share}",
            page,
            last,
            count,
            share
        ),
        Some((page, _, count)) => tr!(
            "Page {page} of {count} in this section · {share}",
            page,
            count,
            share
        ),
        None => share,
    };
    let has_next = book.part + 1 < book.parts.len() || book.page + 1 < book.sizes.len();
    let is_paged = book.reading.is_paged;
    let (left, right) = if book.reading.is_reversed {
        ("next", "previous")
    } else {
        ("previous", "next")
    };
    Part::new("view", book.id("end"), |id, page| {
        let sign = |name: &str, icon: &str, label: &str, page: &mut Page| {
            let props = [
                val("icon", icon),
                val("aria-label", label),
                val("variant", "ghost"),
                val("size", "sm"),
                val("class", "shrink-0"),
            ];
            page.put("button", &book.id(&format!("do-{name}")), &props);
        };
        if !is_paged {
            return page.view(
                id,
                "inline-full flex-col items-center gap-3 pbs-10",
                |page| {
                    if has_next {
                        button(&book.id("do-next"), tr!("Next Section"), "", page);
                    }
                    page.text(&format!("{id}-text"), &text, &format!("text-xs {class}"));
                },
            );
        }
        let label = |name: &str| {
            if name == "next" {
                tr!("Next Page")
            } else {
                tr!("Previous Page")
            }
        };
        page.view(
            id,
            "w-full max-w-3xl flex-row items-center justify-between",
            |page| {
                sign(left, "sf:chevron.left fd:go-previous", label(left), page);
                page.text(
                    &format!("{id}-text"),
                    &text,
                    &format!("text-xs truncate {class}"),
                );
                sign(right, "sf:chevron.right fd:go-next", label(right), page);
            },
        );
    })
}

fn navigation(book: &BookWindow) -> Vec<Prop> {
    vec![
        val("toolbar", book.id("bar-top")),
        val("title", &*book.title),
        // Translators: The table of contents of a book
        val("sidebar-title", tr!("Contents")),
        val("class", "w-full h-full"),
        val(
            "showing",
            if book.shows_side {
                "sidebar"
            } else {
                "content"
            },
        ),
        // The text comes first, and what is at the side is about it.
        val("first", "content"),
        val("name", "org.byo.Reader.Book"),
        // A book is a file on this computer, whose path is nothing for addresses.
        flag("private"),
        val("sidebar-width", "280"),
        flag("collapsible"),
    ]
}

fn draw_window(book: &BookWindow, page: &mut Page) {
    let id = |what: &str| book.id(what);
    let window = [
        val("title", &*book.title),
        val("app-id", APP),
        val("path", book.path.to_string_lossy()),
        val("width", "980"),
        val("height", "760"),
        val("min-width", "340"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [
        val("class", byo_kit::page::WINDOW),
        val("events", "keydown"),
        flag("focusable"),
    ];
    let rest = byo_kit::page::below_toolbar();
    page.put_with("app-window", &book.window(), &window, |page| {
        page.put_with("view", &id("body"), &body, |page| {
            let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [
                val("name", "org.byo.Reader.Book"),
                val("window", book.window()),
                val("class", class),
            ];
            page.put("toolbar", &id("bar-top"), &bar);
            // This only says how much space there is.
            page.put("view", &id("size"), &[val("class", "absolute top-0 start-0 w-full h-px pointer-events-none"), val("events", "resize")]);
            page.put_with("view", &id("rest"), &rest, |page| {
                page.put_with("navigation-view", &id("nav"), &navigation(book), |page| {
                    page.slot("sidebar", |page| {
                        page.view(&id("left"), split::SIDE_AREA, |page| {
                            page.view(&id("top"), split::ABOVE_LIST, |_| ());
                            let list = [val("class", "w-full flex-1 min-h-0"), val("count", "0")];
                            page.put("source-list", &id("list"), &list);
                        });
                    });
                    page.view(&id("content"), "w-full h-full flex-col", |_| ());
                });
            });
        });
    });
    page.put("menu", &id("bar"), &[val("window", book.window())]);
}

impl Drawn {
    fn patch(
        &mut self,
        kind: &str,
        name: &'static str,
        id: &str,
        props: Vec<Prop>,
        page: &mut Page,
    ) {
        match self.props.iter_mut().find(|(n, _)| *n == name) {
            Some((_, old)) if *old == props => return,
            Some((_, old)) => old.clone_from(&props),
            None => self.props.push((name, props.clone())),
        }
        page.patch(kind, id, &props);
    }

    fn update(&mut self, book: &BookWindow, (can_grow, can_shrink): (bool, bool), page: &mut Page) {
        self.patch(
            "navigation-view",
            "nav",
            &book.id("nav"),
            navigation(book),
            page,
        );
        self.bar
            .update_in("toolbar", &book.id("bar-top"), toolbar(book), page);
        self.top.update(&book.id("top"), top(book), page);
        let doing = byo_kit::activity::document(&book.path);
        self.doing.show(&book.window(), doing, page);
        let (rows, selected) = rows(book);
        let list = vec![
            val("count", rows.len().to_string()),
            val(
                "selected",
                selected.map_or(String::new(), |i| i.to_string()),
            ),
        ];
        self.patch("source-list", "list", &book.id("list"), list, page);
        self.rows
            .update_in("source-list", &book.id("list"), rows, page);
        let titles = MENUS.iter().map(|(title, all)| {
            Part::new(
                "menu-item",
                book.id(&format!("title-{title}")),
                |id, page| {
                    page.put_with(
                        "menu-item",
                        id,
                        &byo_kit::bar::title(byo_kit::here!(), title),
                        |page| {
                            let look = |name: &str| {
                                let can = match name {
                                    "larger" => can_grow,
                                    "smaller" => can_shrink,
                                    _ => book.can(name),
                                };
                                (label(book, name), can)
                            };
                            entries(&book.id("menu"), title, all, &look, page);
                        },
                    );
                },
            )
        });
        self.titles
            .update_in("menu", &book.id("bar"), titles.collect(), page);
    }
}

fn label(book: &BookWindow, name: &str) -> String {
    let label = match name {
        "bookmark" if book.bookmark().is_some() => tr!("Remove Bookmark"),
        "fullscreen" if book.is_full => tr!("Exit Full Screen"),
        _ => {
            let mut all = MENUS.iter().flat_map(|(_, entries)| entries.iter());
            all.find(|(n, ..)| *n == name).map_or("", |e| tr_now!(e.1))
        }
    };
    label.to_owned()
}

fn toolbar(book: &BookWindow) -> Vec<Part> {
    let button = |name: &str, label: &str, icon: &str, is_on: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "selected", is_on);
        flag_if(&mut props, "disabled", !book.can(name));
        Part::new("button", book.id(&format!("do-{name}")), |id, page| {
            page.put("button", id, &props)
        })
    };
    let side = match book.is_narrow() {
        // There is only the text or the side, so this shows it.
        true if book.shows_side => None,
        true => Some(button(
            "contents",
            // Translators: The table of contents of a book
            tr!("Contents"),
            "sf:list.bullet fd:view-list",
            false,
        )),
        false => {
            let props = [
                val("name", "sidebar"),
                // Translators: The table of contents of a book
                val("label", tr!("Contents")),
                val("icon", "sf:sidebar.left fd:sidebar-show"),
                val("toggles", book.id("nav")),
                flag("always"),
            ];
            Some(Part::new("button", book.id("toggle"), |id, page| {
                page.put("button", id, &props)
            }))
        }
    };
    let title = Part::new("toolbar-item", book.id("name"), |id, page| {
        let props = [
            val("label", tr!("Title")),
            val("min-width", "80"),
            val("class", "flex-col items-start px-1"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            page.text(
                &format!("{id}-title"),
                &book.title,
                "w-full text-sm font-semibold text-fg truncate",
            );
            page.text(
                &format!("{id}-author"),
                &book.author,
                "w-full text-xs text-fg-muted truncate",
            );
        });
    });
    let look = Part::new("button", book.id("do-look"), |id, page| {
        page.put("button", id, &text::look_button())
    });
    let is_marked = book.bookmark().is_some();
    let icon = if is_marked {
        "sf:bookmark.fill fd:user-bookmarks"
    } else {
        "sf:bookmark fd:bookmark-new"
    };
    let mut all: Vec<Part> = side.into_iter().collect();
    // With only one page, the button to go back and the title are there already.
    match book.is_narrow() {
        true => all.push(Part::new("toolbar-space", book.id("space"), |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        })),
        false => all.push(title),
    }
    all.push(button(
        "back",
        tr!("Go Back"),
        "sf:arrow.uturn.backward fd:edit-undo",
        false,
    ));
    all.push(look);
    all.push(button(
        "find",
        tr!("Find"),
        "sf:magnifyingglass fd:edit-find",
        false,
    ));
    all.push(button(
        "bookmark",
        if is_marked {
            tr!("Remove Bookmark")
        } else {
            tr!("Bookmark This Page")
        },
        icon,
        is_marked,
    ));
    all
}

/// What chooses between contents, bookmarks and so on, and the field to search in
fn top(book: &BookWindow) -> Vec<Part> {
    let options: Vec<_> = Side::ALL
        .iter()
        .map(|(_, name, label)| format!("{name}={}", tr_now!(label)))
        .collect();
    let now = Side::ALL
        .iter()
        .find(|(side, ..)| *side == book.side)
        .map_or("", |s| s.1);
    let mut all = vec![Part::new("view", book.id("choice"), |id, page| {
        page.view(
            id,
            "w-full shrink-0 min-h-toolbar flex-row items-center",
            |page| {
                let props = [
                    val("options", options.join("\n")),
                    val("value", now),
                    // Translators: A label for what the sidebar shows, such as the contents
                    val("aria-label", trc!("label", "Show")),
                    val("events", "change"),
                    val("class", "w-full"),
                ];
                page.put("select", &book.id("side"), &props);
            },
        );
    })];
    if book.side == Side::Search {
        all.push(Part::new("text-field", book.id("find"), |id, page| {
            let props = [
                val("placeholder", tr!("Search in Book")),
                val("aria-label", tr!("Search in book")),
                val("purpose", "search"),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            page.put("text-field", id, &props);
        }));
    }
    let note = match book.side {
        Side::Contents if book.contents.is_empty() => tr!("This book has no table of contents."),
        Side::Bookmarks if book.state.bookmarks.is_empty() => tr!("No Bookmarks"),
        Side::Highlights if book.state.highlights.is_empty() => tr!("No Highlights"),
        Side::Search if book.asked.is_some() => tr!("Searching…"),
        Side::Search if book.found.is_empty() && !book.typed.trim().is_empty() => {
            tr!("Press Enter to search.")
        }
        _ => "",
    };
    if !note.is_empty() {
        all.push(Part::new("text", book.id("no-rows"), |id, page| {
            page.text(id, note, "w-full text-xs text-fg-muted px-2");
        }));
    }
    all
}

/// The rows at the side, and which one is where someone is
fn rows(book: &BookWindow) -> (Vec<Part>, Option<usize>) {
    let chapter_of = |place: &Place| {
        let found = book.contents.iter().rfind(|e| e.page <= place.page);
        found.map_or(String::new(), |e| e.label.clone())
    };
    let row = |i: usize, label: &str, detail: &str, more: Vec<Prop>| {
        // Those of one kind don't become those of another.
        let kind = Side::ALL
            .iter()
            .find(|(side, ..)| *side == book.side)
            .map_or("", |s| s.1);
        Part::new(
            "source-item",
            book.id(&format!("row-{i}-{kind}")),
            |id, page| {
                let mut props = vec![val("index", i.to_string()), val("label", label)];
                props.extend((!detail.is_empty()).then(|| val("detail", detail)));
                props.extend(more);
                page.put("source-item", id, &props);
            },
        )
    };
    let remove = |label: &str| {
        vec![
            val("action", label),
            val("action-icon", "sf:trash fd:user-trash"),
        ]
    };
    match book.side {
        Side::Contents => {
            let rows = book.contents.iter().enumerate();
            let rows = rows.map(|(i, e)| {
                let level = (e.level > 0).then(|| val("level", e.level.to_string()));
                row(i, &e.label, "", level.into_iter().collect())
            });
            (rows.collect(), book.chapter())
        }
        Side::Bookmarks => {
            let rows = book.state.bookmarks.iter().enumerate();
            let rows = rows.map(|(i, b)| {
                row(
                    i,
                    &b.text,
                    &chapter_of(&b.place),
                    remove(tr!("Remove Bookmark")),
                )
            });
            (rows.collect(), book.bookmark())
        }
        Side::Highlights => {
            let rows = book.state.highlights.iter().enumerate();
            let rows = rows.map(|(i, h)| {
                let text = cut(&h.text.replace('\n', " "), 200);
                let detail = if h.note.is_empty() {
                    chapter_of(&h.from)
                } else {
                    cut(&h.note, 200)
                };
                row(i, &text, &detail, remove(tr!("Remove Highlight")))
            });
            (rows.collect(), None)
        }
        Side::Search => {
            let rows = book.found.iter().enumerate();
            let rows = rows.map(|(i, h)| row(i, &h.text, &chapter_of(&h.place), Vec::new()));
            let marked = book.marked;
            let at = book
                .found
                .iter()
                .position(|h| Some((h.place, h.to)) == marked);
            (rows.collect(), at)
        }
    }
}
