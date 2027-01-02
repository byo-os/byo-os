//! Podcasts and audiobooks: what someone follows, what comes next, and playing it, also without a window.
//!
//! `online.rs` and `downloads.rs` are the only places that ask servers, and `play.rs` is about what plays. `PODCASTS.md` says
//! what is sent to whom.

mod books;
mod consent;
mod downloads;
mod draw;
mod feeds;
mod library;
mod menus;
mod notes;
mod online;
mod pages;
mod play;
mod settings;
mod tags;
mod widgets;
mod words;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_feeds::transcript::Line;
use byo_kit::alert::{Alert, Answer};
use byo_kit::objects::local;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, shorten};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::task::Task;
use byo_kit::{context, device, folders, form, routes, share};
use byo_kit::{formats, tr};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use books::Books;
use byo_kit::consent as question;
use consent::{Consent, Who};
use downloads::{Downloads, Loaded, State};
use library::{Id, Library};
use online::{Hit, News, Online, Workers};
use play::{Now, Part, SLEEPS, SPEEDS, Sleep, What};

const APP: &str = "org.byo.Podcasts";

/// How often to see whether feeds should be asked again
const LOOK_EVERY: Duration = Duration::from_secs(60);
/// How often to say how far downloads are
const MEASURE_EVERY: Duration = Duration::from_secs(1);

/// The files that can be books
const SOUND: &str = "*.m4b *.m4a *.mp3 *.opus *.ogg *.oga *.flac *.aac *.wav";

/// A page
#[derive(Debug, Clone, PartialEq)]
pub enum View {
    Latest,
    Queue,
    Shows,
    Books,
    Downloads,
    Show(u64),
    Episode(Id),
    Book(String),
    /// Find podcasts and follow them.
    Follow,
    FreeBooks,
}

/// Something in a list
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Show(u64),
    Episode(Id),
    Book(String),
    Download(u64),
}

/// What a page shows below its head
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Notes,
    Chapters,
    Transcript,
}

pub struct App {
    out: SharedOut,
    /// What widgets show, as it was when they heard of it
    told: String,
    settings: Settings,
    library: Library,
    books: Books,
    online: Box<dyn Online>,
    downloads: Downloads,
    /// The folder with pictures, which can be made again
    covers: PathBuf,
    zone: TimeZone,
    /// In seconds
    now_at: i64,

    is_open: bool,
    /// It only looks for new episodes, and ends after that, see `services/background`.
    in_background: bool,
    /// It has begun with that.
    has_asked: bool,
    /// What is at the icon
    badge: Option<usize>,
    is_over: bool,
    is_full: bool,
    width: f64,
    /// The place that is chosen at the side, and the pages that came from it
    root: View,
    stack: Vec<View>,
    /// The places are shown, if there isn't space for both.
    is_choosing: bool,
    tab: Tab,
    drawn: draw::Drawn,
    /// What plays has a window of its own, as there is little space.
    has_sheet: bool,
    /// What the menu that is open is about
    chosen: Option<Row>,
    /// The podcast that someone is asked about
    leaving: Option<u64>,

    now: Option<Now>,
    sleep: Option<Sleep>,
    /// Those that came from their own files. `None` is on its way.
    chapters: HashMap<Id, Option<Vec<Part>>>,
    transcripts: HashMap<Id, Option<Result<Vec<Line>, &'static str>>>,

    /// Podcasts that are asked for news, and those whose covers are on their way
    busy: HashSet<u64>,
    covers_asked: HashSet<u64>,
    is_scanning: bool,
    scans_again: bool,
    /// Its page comes once it was found.
    book_to_show: Option<String>,

    typed: String,
    /// What is in the field at first, from someone who has opened an address
    given: String,
    /// Counts the fields, as another one is empty
    field: u64,
    /// Counts what someone has looked for
    search: u64,
    is_searching: bool,
    hits: Vec<Hit>,
    note: String,
    consent: Option<Consent>,

    tasks: BTreeMap<u64, Task>,
    /// What opens websites
    opener: Option<String>,
    /// The number of the next request, and what the last one was about
    next: u64,
    asked: Option<(u64, u64)>,
    measured: Instant,
    looked: Instant,
}

impl App {
    fn new(
        out: SharedOut,
        (library, books, covers): (Library, Books, PathBuf),
        online: Box<dyn Online>,
        downloads: Downloads,
        (zone, now_at): (TimeZone, i64),
    ) -> Self {
        out.batch(|em| {
            em.observe_many(&["opener"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        formats::observe(&out);
        let mut settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Podcasts"),
            &settings::CARDS,
        );
        settings.start(&out);
        for who in [Who::Directory, Who::Librivox] {
            settings.offer(who.setting(), [(who.host(), tr!("Allowed"))], &out);
        }
        Self {
            out,
            told: String::new(),
            settings,
            library,
            books,
            online,
            downloads,
            covers,
            zone,
            now_at,
            is_open: false,
            in_background: false,
            has_asked: false,
            badge: None,
            is_over: false,
            is_full: false,
            width: 0.0,
            root: View::Latest,
            stack: Vec::new(),
            is_choosing: false,
            tab: Tab::Notes,
            drawn: draw::Drawn::default(),
            has_sheet: false,
            chosen: None,
            leaving: None,
            now: None,
            sleep: None,
            chapters: HashMap::new(),
            transcripts: HashMap::new(),
            busy: HashSet::new(),
            covers_asked: HashSet::new(),
            is_scanning: false,
            scans_again: false,
            book_to_show: None,
            typed: String::new(),
            given: String::new(),
            field: 0,
            search: 0,
            is_searching: false,
            hits: Vec::new(),
            note: String::new(),
            consent: None,
            tasks: BTreeMap::new(),
            opener: None,
            next: 0,
            asked: None,
            measured: Instant::now(),
            looked: Instant::now(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    // -- The window ---------------------------------------------------------------

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.draw();
    }

    /// What plays goes on without a window.
    fn close(&mut self) {
        self.answer_consent(false);
        self.settings.close(&self.out);
        self.close_now();
        self.is_open = false;
        self.drawn = draw::Drawn::default();
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        if !self.now.as_ref().is_some_and(Now::is_playing) {
            self.stop();
        }
    }

    /// How many episodes are new, at the icon. It is still true once the app is closed.
    fn show_count(&mut self) {
        let count = self.library.all_new();
        if self.badge.replace(count) != Some(count) {
            let props = [val("badge", count.to_string()), flag("badge-stays")];
            self.out.batch(|em| em.patch("app", "main", &props));
        }
    }

    fn draw(&mut self) {
        self.show_count();
        if !self.is_open && !self.in_background {
            return;
        }
        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut self.drawn);
        if self.is_open {
            drawn.update(self, &mut page);
        }
        let version = widgets::version(&self.library);
        if version != self.told {
            widgets::tell(&mut page, &version);
            self.told = version;
        }
        page.send(&self.out);
        self.drawn = drawn;
        self.show_position();
    }

    /// Say how far it is, without drawing everything.
    fn show_position(&self) {
        if let Some(now) = self.now.as_ref().filter(|n| !n.is_seeking && self.is_open) {
            self.page(|page| draw::position(self, now, now.position, page));
        }
    }

    /// Whether there is only space for one page, and little for what plays
    fn is_compact(&self) -> bool {
        device::is_phone("w") || self.width > 0.0 && self.width < draw::NARROW
    }

    fn close_now(&mut self) {
        if std::mem::take(&mut self.has_sheet) {
            self.drawn.sheet.clear();
            self.page(|page| page.remove("app-window", draw::SHEET));
        }
    }

    /// Something went wrong that someone has just asked for.
    fn trouble(&self, title: &str, text: &str) {
        if !self.is_open {
            return self.tell_people(title, text);
        }
        self.page(|page| {
            Alert::new(title)
                .text(text)
                .button("ok", tr!("OK"))
                .parent("w")
                .put("alert-trouble", page);
        });
    }

    fn tell_people(&self, title: &str, text: &str) {
        let note = [
            val("app", tr!("Podcasts")),
            val("app-id", APP),
            val("summary", title),
            val("body", text),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "note", &note));
    }

    fn not_saved(&self, e: &io::Error) {
        tracing::error!("can't save: {e}");
        self.tell_people(
            tr!("Your changes couldn’t be saved"),
            tr!("There may not be enough space on the disk."),
        );
    }

    fn save(&self) {
        let result = self.library.save().and_then(|()| self.books.save());
        if let Err(e) = result {
            self.not_saved(&e);
        }
    }

    // -- Pages ----------------------------------------------------------------------

    fn view(&self) -> &View {
        self.stack.last().unwrap_or(&self.root)
    }

    /// The page that is shown, but not how someone got to it. Of an audiobook, there is only a path here, which is nothing for
    /// addresses.
    fn route(&self) -> String {
        match self.view() {
            View::Latest => "/".to_owned(),
            View::Queue => routes::of(["up-next"]),
            View::Shows => routes::of(["podcasts"]),
            View::Books | View::Book(_) => routes::of(["audiobooks"]),
            View::Downloads => routes::of(["downloads"]),
            View::Show(number) => routes::of(["podcasts", &number.to_string()]),
            View::Episode(id) => match id.split_once('/') {
                Some((show, item)) => routes::of(["podcasts", show, item]),
                None => routes::of(["podcasts"]),
            },
            View::Follow => routes::of(["follow"]),
            View::FreeBooks => routes::of(["free-books"]),
        }
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn navigate(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let show = |number: &str| {
            let show = self.library.show(number.parse().ok()?)?;
            Some(show.number)
        };
        // Where it is at the side, and a page that comes from there
        let (root, page) = match parts.as_slice() {
            [] => (View::Latest, None),
            ["up-next"] => (View::Queue, None),
            ["podcasts"] => (View::Shows, None),
            ["audiobooks"] => (View::Books, None),
            ["downloads"] => (View::Downloads, None),
            ["follow"] => (View::Shows, Some(View::Follow)),
            ["free-books"] => (View::Books, Some(View::FreeBooks)),
            ["podcasts", number, item @ ..] if item.len() < 2 => {
                let Some(number) = show(number) else {
                    return false;
                };
                let id = item.first().map(|item| library::id_of(number, item));
                if (id.as_ref()).is_some_and(|id| self.library.find(id).is_none()) {
                    return false;
                }
                (View::Show(number), id.map(View::Episode))
            }
            _ => return false,
        };
        self.go(root);
        page.into_iter().for_each(|page| self.push(page));
        true
    }

    /// One of the places at the side
    fn go(&mut self, view: View) {
        self.clear_search();
        self.root = view;
        self.stack.clear();
        self.is_choosing = false;
        self.arrived();
    }

    /// A page that comes from the one before
    fn push(&mut self, view: View) {
        if !self.is_open {
            self.show();
        }
        self.is_choosing = false;
        if *self.view() != view {
            self.clear_search();
            self.stack.push(view);
        }
        self.arrived();
    }

    fn replace(&mut self, view: View) {
        self.stack.pop();
        self.push(view);
    }

    fn back(&mut self) {
        if self.stack.pop().is_none() {
            self.is_choosing = true;
        }
        self.clear_search();
        self.arrived();
    }

    fn arrived(&mut self) {
        self.tab = Tab::Notes;
        if let View::Episode(id) = self.view().clone() {
            self.get_chapters(&id);
        }
        self.draw();
    }

    fn clear_search(&mut self) {
        self.search += 1;
        self.is_searching = false;
        self.typed.clear();
        self.given.clear();
        self.hits.clear();
        self.note.clear();
        self.field += 1;
    }

    /// Leave pages about something that isn't there any more.
    fn look_again(&mut self) {
        let (library, books) = (&self.library, &self.books);
        let is_there = |view: &View| match view {
            View::Show(number) => library.show(*number).is_some(),
            View::Episode(id) => library.find(id).is_some(),
            View::Book(path) => books.find(path).is_some(),
            _ => true,
        };
        self.stack.retain(is_there);
        if !is_there(&self.root) {
            self.root = View::Shows;
        }
    }

    // -- What people do -----------------------------------------------------------------

    /// What something from a menu is about, or else the page
    fn subject(&self) -> Option<Row> {
        match self.view() {
            View::Show(number) => Some(Row::Show(*number)),
            View::Episode(id) => Some(Row::Episode(id.clone())),
            View::Book(path) => Some(Row::Book(path.clone())),
            _ => None,
        }
    }

    /// Something from a menu, the toolbar or a key. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !menus::can(self, name) {
            return false;
        }
        if let Some(index) = name.strip_prefix("speed-") {
            let speed = index
                .parse()
                .ok()
                .and_then(|i: usize| SPEEDS.get(i).copied());
            return speed.map(|s| self.set_speed(s)).is_some();
        }
        if let Some(when) = name.strip_prefix("sleep-") {
            return self.sleep_at(when);
        }
        match name {
            "play" => match &self.now {
                Some(_) => self.toggle(),
                None => {
                    if let Some(what) = self.last() {
                        self.play(&what);
                    }
                }
            },
            "back" => self.skip(false),
            "forward" => self.skip(true),
            "next" => self.next(),
            "previous" => self.previous(),
            "faster" => self.change_speed(true),
            "slower" => self.change_speed(false),
            "bookmark" => self.add_bookmark(),
            "hide" => self.close_now(),
            "now" => {
                self.close_now();
                self.show_now();
            }
            "follow" => {
                self.push(View::Follow);
                self.focus_field(seat);
            }
            "free-books" => {
                self.push(View::FreeBooks);
                self.focus_field(seat);
            }
            "import" => self.ask_file("import", tr!("Import Podcasts"), seat),
            "export" => self.ask_file("export", tr!("Export Podcasts"), seat),
            "open" => self.ask_file("book", tr!("Open Audiobook"), seat),
            "refresh" => {
                self.refresh(true);
                self.scan();
                self.draw();
            }
            "share" => {
                if let Some(row) = self.subject() {
                    self.share(&row, seat);
                }
            }
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.close(),
            "latest" => self.go(View::Latest),
            "queue" => self.go(View::Queue),
            "shows" => self.go(View::Shows),
            "books" => self.go(View::Books),
            "downloads" => self.go(View::Downloads),
            "hide-played" => {
                let is_hidden = !self.settings.is(name);
                self.settings
                    .set("hide-played", &is_hidden.to_string(), &self.out);
                self.draw();
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]));
            }
            "full" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            _ => return false,
        }
        true
    }

    /// What was played last, if it is still there
    fn last(&self) -> Option<What> {
        let last = self.library.last();
        if self.library.find(last).is_some() {
            return Some(What::Episode(last.to_owned()));
        }
        self.books.find(last).map(|b| What::Book(b.path.clone()))
    }

    fn sleep_at(&mut self, when: &str) -> bool {
        let sleep = match when {
            "off" => None,
            "end" => Some(Sleep::End),
            "part" => self.now.as_ref().and_then(Now::part).map(Sleep::Part),
            minutes => {
                let minutes = minutes.parse().ok().filter(|m| SLEEPS.contains(m));
                let Some(minutes) = minutes else {
                    return false;
                };
                let at = Instant::now() + Duration::from_secs(minutes * 60);
                Some(Sleep::At(at, minutes))
            }
        };
        self.set_sleep(sleep);
        true
    }

    fn focus_field(&self, seat: &str) {
        if let Some(serial) = self.drawn.top() {
            let field = format!("p{serial}-field-{}", self.field);
            self.page(|page| page.focus(&field, seat));
        }
    }

    fn ask_file(&self, name: &str, title: &str, seat: &str) {
        let mut props = vec![val("title", title), val("parent", "w")];
        match name {
            "export" => props.extend([val("mode", "save"), val("name", "Podcasts.opml")]),
            "import" => props.extend([
                val("mode", "open"),
                val("filters", "Podcast lists:*.opml *.xml;All files:*"),
            ]),
            _ => props.extend([
                val("mode", "open"),
                flag("multiple"),
                val(
                    "filters",
                    format!("{}:{SOUND};{}:*", tr!("Audiobooks"), tr!("All files")),
                ),
            ]),
        }
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.put("file-dialog", &format!("ask-{name}"), &props));
    }

    fn files_chosen(&mut self, id: &str, props: &[Prop]) {
        self.page(|page| page.remove("file-dialog", id));
        let paths = get(props, "paths").unwrap_or_default();
        let Some(first) = paths.lines().next() else {
            return;
        };
        match id {
            "ask-import" => self.import(first),
            "ask-export" => self.export(first),
            _ => paths.lines().for_each(|p| self.open_book(p)),
        }
    }

    /// A book from somewhere else than the folder for them
    fn open_book(&mut self, path: &str) {
        if self.books.find(path).is_none() {
            self.books.add(PathBuf::from(path));
            self.save();
            self.book_to_show = Some(path.to_owned());
            self.scan();
        } else {
            self.push(View::Book(path.to_owned()));
        }
    }

    /// Files and addresses that others give us
    fn open(&mut self, what: &str) {
        self.show();
        let path = std::path::Path::new(what);
        if what.contains("://") || !path.is_absolute() {
            // `podcast://example.org/feed` is also written `podcast:https://example.org/feed`.
            let address = ["podcast:", "itpc:"]
                .iter()
                .find_map(|s| what.strip_prefix(s));
            let address = address.unwrap_or(what).trim_start_matches("//");
            self.push(View::Follow);
            address.clone_into(&mut self.typed);
            address.clone_into(&mut self.given);
            // It is shown in the field, and only asked if someone wants that, as any website can open such an address.
            self.field += 1;
            self.draw();
        } else if books::is_sound(path) || path.is_dir() {
            self.open_book(what);
        } else {
            self.import(what);
        }
    }

    fn open_website(&mut self, address: &str) {
        let is_web = matches!(
            byo_feeds::address::scheme(address).as_deref(),
            Some("http" | "https")
        );
        if let Some(opener) = self.opener.clone().filter(|_| is_web) {
            self.next += 1;
            let seq = self.next;
            let props = [val("url", address)];
            self.out
                .batch(|em| em.request("open", seq, &opener, &props));
        }
    }

    /// The address of something for others, with its title
    fn link_of(&self, row: &Row) -> Option<(String, String)> {
        let (url, title) = match row {
            Row::Show(number) => {
                let show = self.library.show(*number)?;
                let url = if show.home.is_empty() {
                    &show.url
                } else {
                    &show.home
                };
                (url, &show.title)
            }
            Row::Episode(id) => {
                let (show, item) = self.library.find(id)?;
                let url = if item.url.is_empty() {
                    &show.home
                } else {
                    &item.url
                };
                (url, &item.title)
            }
            _ => return None,
        };
        (!url.is_empty()).then(|| (url.clone(), title.clone()))
    }

    fn share(&self, row: &Row, seat: &str) {
        if let Some((url, title)) = self.link_of(row) {
            let what = vec![val("url", url), val("title", title)];
            self.page(|page| share::ask("share", "w", what, seat, page));
        }
    }

    /// Do something with one of those in a list, or with what a page is about.
    fn act_on(&mut self, row: &Row, name: &str, seat: &str) -> bool {
        match (row, name) {
            (Row::Episode(id), "play") => self.play(&What::Episode(id.clone())),
            (Row::Book(path), "play") => self.play(&What::Book(path.clone())),
            (Row::Episode(id), "show") => {
                if let Some((show, _)) = self.library.find(id) {
                    let number = show.number;
                    self.push(View::Show(number));
                }
            }
            (Row::Episode(id), "play-next" | "add-queue") => {
                self.library.enqueue(id, name == "play-next");
                self.save();
            }
            (Row::Episode(id), "remove-queue") => {
                self.library.dequeue(id);
                self.save();
            }
            (Row::Episode(id), "download") => {
                self.download(id, false);
                self.show_tasks();
            }
            (Row::Episode(id), "remove-download") => {
                let number = self.downloads.of(id).map(|d| d.number);
                match number {
                    Some(number) => self.cancel(number),
                    None => self.remove_download(id),
                }
            }
            (Row::Episode(id), "played") => {
                let is_played = self.library.mark(id).is_played;
                self.set_played(id, !is_played);
            }
            (Row::Book(path), "played") => {
                let mark = self.books.mark_mut(path);
                mark.is_finished = !mark.is_finished;
                (mark.file, mark.position) = (0, 0.0);
                self.save();
            }
            (Row::Book(path), "remove-book") => {
                self.books.remove(path);
                self.look_again();
                self.save();
            }
            (Row::Show(number), "refresh") => self.ask_feed(*number),
            (Row::Show(number), "all-played") => {
                let show = self.library.show(*number);
                let items = show.map(|s| &s.items[..]).unwrap_or_default();
                let ids: Vec<_> = items
                    .iter()
                    .map(|i| library::id_of(*number, &i.id))
                    .collect();
                for id in ids {
                    self.library.set_played(&id, true);
                }
                self.save();
            }
            (Row::Show(number), "unfollow") => self.ask_unfollow(*number),
            (Row::Download(number), "pause" | "resume" | "cancel") => {
                return self.task_event(*number, name);
            }
            (_, "website") => {
                if let Some((url, _)) = self.link_of(row) {
                    self.open_website(&url);
                }
            }
            (_, "share") => self.share(row, seat),
            _ => return false,
        }
        self.draw();
        true
    }

    fn ask_unfollow(&mut self, number: u64) {
        let Some(show) = self.library.show(number) else {
            return;
        };
        let title = tr!("Unfollow “{podcast}”?", podcast = shorten(&show.title, 60));
        self.page(|page| {
            Alert::new(&title)
                .text(tr!(
                    "Its downloads and your place in its episodes are removed."
                ))
                .danger("unfollow", tr!("Unfollow"))
                .cancel()
                .parent("w")
                .put("alert-unfollow", page);
        });
        self.leaving = Some(number);
    }

    fn unfollow(&mut self, number: u64) {
        let start = format!("{number}/");
        let is_of = |id: &Id| id.starts_with(&start);
        if matches!(self.now.as_ref().map(|n| &n.what), Some(What::Episode(id)) if is_of(id)) {
            self.stop();
        }
        let coming = self.downloads.all.iter();
        let coming =
            coming.filter(|d| matches!(&d.what, downloads::What::Episode(id) if is_of(id)));
        let coming: Vec<_> = coming.map(|d| d.number).collect();
        coming.into_iter().for_each(|n| self.cancel(n));
        for file in self.library.unfollow(number) {
            self.delete_file(&file);
        }
        let _ = std::fs::remove_file(self.cover_file(number));
        self.look_again();
        self.save();
        self.draw();
    }

    // -- Events ---------------------------------------------------------------------------

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                match key {
                    "books" if !self.in_background => self.scan(),
                    "check" => self.refresh(false),
                    _ => {}
                }
                self.draw();
                return true;
            }
        }
        if id.starts_with("consent") {
            return self.consent_event(kind, id, props);
        }
        match (id, kind) {
            ("media", _) => self.media_event(kind, props),
            ("player", _) => return self.player_event(kind, props),
            ("main", "activate") => self.show(),
            ("main", "open") => {
                self.show();
                let paths = get(props, "paths").unwrap_or_default().lines();
                for what in paths.chain(get(props, "url")) {
                    self.open(what);
                }
            }
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.show();
                return self.act("settings", seat);
            }
            ("main", "quit") => {
                self.stop();
                if self.is_open {
                    self.close();
                }
                self.is_over = true;
            }
            ("w", "close") => self.close(),
            ("w", "configure") => {
                device::configured("w", props);
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.configure("w", props);
                self.draw();
            }
            ("w", "activate") => self.page(|page| page.focus("body", seat)),
            ("body" | "now-body", "keydown") => return self.key(props, seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                if !self.is_compact() {
                    self.close_now();
                }
                self.draw();
            }
            (draw::SHEET, "close") => self.close_now(),
            (draw::SHEET, "configure") => self.configure(draw::SHEET, props),
            ("nav", "navigate") => {
                return self.navigate(get(props, "route").unwrap_or_default());
            }
            ("nav", "back") => {
                self.is_choosing = true;
                self.draw();
            }
            (_, "back") if id.starts_with("steps") => self.back(),
            ("places", "select") => {
                let at = get(props, "selected").and_then(|s| s.parse().ok());
                match at.and_then(|at| draw::place(self, at)) {
                    Some(view) if view == self.root && self.stack.is_empty() => {
                        self.is_choosing = false;
                        self.draw();
                    }
                    Some(view) => self.go(view),
                    None => return false,
                }
            }
            ("places", _) => {}
            ("bar-seek" | "now-seek", "input" | "change") => {
                let to = number(props, "value").unwrap_or(0.0);
                let is_over = kind == "change";
                if let Some(now) = &mut self.now {
                    now.is_seeking = !is_over;
                }
                match (is_over, &self.now) {
                    (true, _) => self.seek(to),
                    (false, Some(now)) => self.page(|page| draw::position(self, now, to, page)),
                    _ => {}
                }
            }
            ("bar-title", "click") => match self.is_compact() {
                true => {
                    self.has_sheet = true;
                    self.page(draw::sheet);
                    self.draw();
                }
                false => self.show_now(),
            },
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("note", "close") => self.page(|page| page.remove("notification", "note")),
            (_, "press" | "close") if id.starts_with("alert-") => {
                self.page(|page| page.remove("alert", id));
                let leaving = self.leaving.take();
                if Answer::of(props).button == "unfollow"
                    && let Some(number) = leaving
                {
                    self.unfollow(number);
                }
            }
            (_, "select" | "close") if id.starts_with("ask-") => self.files_chosen(id, props),
            _ => return self.other_event(kind, id, props, seat),
        }
        true
    }

    fn other_event(&mut self, kind: &str, id: &str, props: &[Prop], seat: &str) -> bool {
        if let Some((serial, name)) = draw::in_page(id) {
            return self.page_event(kind, serial, name, props, seat);
        }
        match (id.split_once('-'), kind) {
            (Some(("bar" | "now", name @ ("speed" | "sleep"))), "press") => {
                self.page(|page| menus::choices(self, name, id, seat, page));
                true
            }
            (Some(("bar" | "now", name)), "click" | "press") => self.act(name, seat),
            (Some(("do" | "menu", name)), "press" | "activate") => self.act(name, seat),
            (Some(("pop", name)), "activate") => {
                if self.act(name, seat) {
                    return true;
                }
                let chosen = name.strip_prefix("on-").zip(self.chosen.clone());
                chosen.is_some_and(|(name, row)| self.act_on(&row, name, seat))
            }
            (Some(("task", number)), _) => number
                .parse()
                .is_ok_and(|number| self.task_event(number, kind)),
            _ => false,
        }
    }

    /// Something in one of the two pages that there are at a time
    fn page_event(
        &mut self,
        kind: &str,
        serial: u64,
        name: &str,
        props: &[Prop],
        seat: &str,
    ) -> bool {
        // It may be about one that is gone.
        let Some(pane) = self.drawn.pane(serial) else {
            return false;
        };
        let row = |index: Option<usize>| pane.list.get(index?).cloned();
        let of_name = |start: &str| -> Option<usize> {
            name.strip_prefix(start)?.split('-').next()?.parse().ok()
        };
        let index = number(props, "index").map(|i| i as usize);
        match (name, kind) {
            ("list", "range") => {
                let side = |name| number(props, name).unwrap_or(0.0) as usize;
                let range = (side("first"), side("last") + 1);
                self.drawn.set_range(serial, range);
                self.draw();
            }
            ("list", "open") => {
                let Some(row) = row(index) else { return false };
                self.open_row(&row);
            }
            ("list", "select") => {
                let at = get(props, "selected").and_then(|s| s.parse().ok());
                let row = row(at);
                self.drawn.set_selected(serial, row);
                self.draw();
            }
            // A button of a row that was swiped
            ("list", "press") => {
                let action = get(props, "action").unwrap_or_default().to_owned();
                return row(index).is_some_and(|row| self.act_on(&row, &action, seat));
            }
            ("list", "refresh") => return self.act("refresh", seat),
            ("around", "pointerdown") => {
                let start = format!("p{serial}-i-");
                let target = get(props, "target").unwrap_or_default();
                let target = local(target);
                let at = target
                    .strip_prefix(&start)
                    .and_then(|t| t.split('-').next()?.parse().ok());
                let Some(row) = row(at).filter(|_| context::is_wanted(props, &start)) else {
                    return false;
                };
                self.page(|page| menus::context(self, &row, props, page));
                self.chosen = Some(row);
            }
            (_, "click") if name.starts_with("i-") => {
                let Some(row) = row(of_name("i-")) else {
                    return false;
                };
                let name = match &row {
                    Row::Download(number) => match self.downloads.find(*number).map(|d| &d.state) {
                        Some(State::Paused | State::Failed(_)) => "resume",
                        _ => "pause",
                    },
                    _ => "play",
                };
                return self.act_on(&row, name, seat);
            }
            ("queue", "reorder") => {
                let (order, _) = form::reordered(props);
                let numbers = order
                    .iter()
                    .filter_map(|id| draw::in_page(id)?.1.strip_prefix("q-")?.parse().ok());
                let order: Vec<Id> = numbers.filter_map(|n| self.drawn.id_of(n)).collect();
                self.library.reorder(&order);
                self.save();
                self.draw();
            }
            ("do-clear", "press") => {
                self.library.clear_queue();
                self.save();
                self.draw();
            }
            (_, "press") if name.starts_with("q-") => {
                let id = of_name("q-").and_then(|n| self.drawn.id_of(n as u64));
                let Some(id) = id else { return false };
                let name = match name.ends_with("-remove") {
                    true => "remove-queue",
                    false => "play",
                };
                return self.act_on(&Row::Episode(id), name, seat);
            }
            ("tab", "change") => {
                self.tab = match get(props, "value") {
                    Some("chapters") => Tab::Chapters,
                    Some("transcript") => Tab::Transcript,
                    _ => Tab::Notes,
                };
                if let (Tab::Transcript, View::Episode(id)) = (self.tab, self.view().clone()) {
                    self.get_transcript(&id);
                }
                self.draw();
            }
            ("notes", "click") => {
                self.next += 1;
                self.asked = Some((self.next, serial));
                let point = ["client-x", "client-y"].map(|n| val(n, get(props, n).unwrap_or("0")));
                let id = format!("p{serial}-notes");
                let seq = self.next;
                self.out
                    .batch(|em| em.request("text-hit", seq, &id, &point));
            }
            (_, "click") if name.starts_with("part-") => {
                return of_name("part-").is_some_and(|i| self.play_part(i));
            }
            (_, "click") if name.starts_with("line-") => {
                let id = match self.view() {
                    View::Episode(id) => id.clone(),
                    _ => return false,
                };
                let lines = pages::transcript(self, &id);
                let start = of_name("line-").and_then(|i| lines.get(i)?.start);
                let Some(start) = start else { return false };
                self.go_to(&What::Episode(id), 0, start);
            }
            (_, "click" | "press") if name.starts_with("mark-") => {
                let View::Book(path) = self.view().clone() else {
                    return false;
                };
                let Some(at) = of_name("mark-") else {
                    return false;
                };
                if name.ends_with("-remove") {
                    let marks = &mut self.books.mark_mut(&path).bookmarks;
                    if at < marks.len() {
                        marks.remove(at);
                    }
                    self.save();
                    self.draw();
                } else {
                    self.go_to_bookmark(&path, at);
                }
            }
            (_, "input" | "change") if name.starts_with("field-") => {
                if of_name("field-") != usize::try_from(self.field).ok() {
                    return false;
                }
                get(props, "value")
                    .unwrap_or_default()
                    .clone_into(&mut self.typed);
                if kind == "change" && has(props, "entered") {
                    self.find();
                }
            }
            ("do-find", "press") => self.find(),
            (_, "press") if name.starts_with("hit-") => {
                of_name("hit-").into_iter().for_each(|i| self.take_hit(i));
            }
            (_, "press" | "click") if name.starts_with("do-") => {
                let name = &name[3..];
                if self.act(name, seat) {
                    return true;
                }
                return match name.strip_prefix("on-").zip(self.subject()) {
                    Some((name, row)) => self.act_on(&row, name, seat),
                    None => false,
                };
            }
            _ => return false,
        }
        true
    }

    fn open_row(&mut self, row: &Row) {
        match row {
            Row::Show(number) => self.push(View::Show(*number)),
            Row::Episode(id) => self.push(View::Episode(id.clone())),
            Row::Book(path) => self.push(View::Book(path.clone())),
            Row::Download(number) => {
                let what = self.downloads.find(*number).map(|d| d.what.clone());
                if let Some(downloads::What::Episode(id)) = what {
                    self.push(View::Episode(id));
                }
            }
        }
    }

    /// Someone wants to hear a chapter of what the page is about.
    fn play_part(&mut self, index: usize) -> bool {
        let what = match self.view() {
            View::Episode(id) => What::Episode(id.clone()),
            View::Book(path) => What::Book(path.clone()),
            _ => return false,
        };
        let part = pages::parts(self, &what).get(index).cloned();
        let Some(part) = part else { return false };
        self.go_to(&what, part.file, part.start);
        true
    }

    fn consent_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if (id, kind) == (question::SHEET, "configure") {
            self.page(|page| page.resize(id, props));
            return true;
        }
        match question::answer(kind, id, props) {
            Some(question::Answer::Yes) => self.answer_consent(true),
            Some(question::Answer::No) => self.answer_consent(false),
            Some(question::Answer::More) => {
                if let Some(mut consent) = self.consent.take() {
                    consent.shows_more = !consent.shows_more;
                    self.page(|page| consent.ask(page, false));
                    self.consent = Some(consent);
                }
            }
            None => return false,
        }
        true
    }

    fn configure(&self, window: &str, props: &[Prop]) {
        self.page(|page| page.resize(window, props));
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let target = get(props, "target").unwrap_or_default();
        let target = local(target);
        let is_typing = draw::in_page(target).is_some_and(|(_, name)| name.starts_with("field-"));
        let found = byo_kit::menus::pressed(&menus::MENUS, props);
        if let Some(name) = found {
            // In a field, these move the caret.
            let is_about_text = is_typing && matches!(name, "play" | "back" | "forward");
            return !is_about_text && self.act(name, seat);
        }
        match get(props, "key") {
            Some("Escape") if self.has_sheet => self.close_now(),
            Some("Escape") if !self.stack.is_empty() => self.back(),
            _ => return false,
        }
        true
    }

    /// Where someone has pressed the notes: a link, or a time that the episode can go to
    fn text_hit(&mut self, serial: u64, props: &[Prop]) {
        let target = get(props, "target").unwrap_or_default();
        let target = local(target);
        let paragraph = draw::in_page(target).filter(|(s, _)| *s == serial);
        let paragraph =
            paragraph.and_then(|(_, name)| name.strip_prefix("note-")?.parse::<usize>().ok());
        let Some((at, View::Episode(id))) =
            paragraph.zip(self.drawn.pane(serial).map(|p| p.view.clone()))
        else {
            return;
        };
        let index = number(props, "index").unwrap_or(0.0) as usize;
        let Some((_, item)) = self.library.find(&id) else {
            return;
        };
        let link = notes::read(item.html())
            .get(at)
            .and_then(|p| p.link_at(index).map(str::to_owned));
        if let Some(link) = link {
            self.open_website(&link);
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string())
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Request { kind, seq, .. } => {
                let answer = [val("error", "unhandled")];
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "text-hit" => {
                if let Some((_, serial)) = self.asked.take_if(|(asked, _)| *asked == seq) {
                    self.text_hit(serial, &props);
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let answer = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            _ => {}
        }
    }

    // -- Time -----------------------------------------------------------------------------

    /// Whether to go on. Without a window, that is as long as there is something to hear, or on its way.
    fn goes_on(&self) -> bool {
        if self.in_background {
            let is_busy = !self.has_asked || !self.busy.is_empty();
            return !self.is_over && (is_busy || self.downloads.is_running());
        }
        !self.is_over && (self.is_open || self.now.is_some() || self.downloads.is_running())
    }

    /// Do what is due.
    fn tick(&mut self, now: Instant) {
        // What people have chosen about it has to be known first.
        if self.in_background && !self.has_asked && self.settings.is_known() {
            self.has_asked = true;
            self.refresh(false);
        }
        self.sleep_now(now);
        if self.downloads.is_running() && now - self.measured >= MEASURE_EVERY {
            self.measured = now;
            self.downloads.measure();
            self.show_tasks();
            self.draw();
        }
        if now - self.looked >= LOOK_EVERY {
            self.looked = now;
            self.refresh(false);
        }
    }

    /// How long to wait if nothing happens
    fn patience(&self, now: Instant) -> Duration {
        let rest = |since: Instant, every: Duration| every.saturating_sub(now - since);
        let look = rest(self.looked, LOOK_EVERY);
        let measure = self.downloads.is_running();
        let measure = measure.then(|| rest(self.measured, MEASURE_EVERY));
        let all = [Some(look), measure, self.until_sleep(now)];
        all.into_iter().flatten().min().unwrap_or(LOOK_EVERY)
    }
}

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    News(News),
    Loaded(Loaded),
    End,
}

fn now() -> i64 {
    Timestamp::now().as_second()
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    if std::env::args().nth(1).is_some_and(|a| a == "--widgets") {
        let io = byo::pipes::Io::of_process("podcasts");
        std::process::exit(byo_kit::widgets::run(io, "podcasts", widgets::Widgets));
    }
    let (sender, inputs) = mpsc::channel();
    let news = sender.clone();
    let online = Workers::new(move |n| drop(news.send(Input::News(n))));
    let loaded = sender.clone();
    let loader = downloads::Curl(move |l| drop(loaded.send(Input::Loaded(l))));
    let data = folders::data().join("byo-os/podcasts");
    let covers = folders::cache().join("byo-os/podcasts/covers");
    let kept = (
        Library::load(data.clone()),
        Books::load(data.join("books.json")),
        covers,
    );
    let mut app = App::new(
        SharedOut::new(io::stdout()),
        kept,
        Box::new(online),
        Downloads::new(Box::new(loader)),
        (TimeZone::system(), now()),
    );
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        drop(sender.send(Input::End));
    });
    app.in_background = std::env::args().skip(1).any(|a| a == "--background");
    app.tidy();
    if !app.in_background {
        app.check_covers();
        app.show();
        app.scan();
    }
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--background" => {}
            "--settings" => drop(app.act("settings", "")),
            address if address.contains("://") || address.starts_with("podcast:") => {
                app.open(address)
            }
            path => {
                let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
                app.open(&path.to_string_lossy());
            }
        }
    }
    while app.goes_on() {
        let input = inputs.recv_timeout(app.patience(Instant::now()));
        app.now_at = now();
        match input {
            Ok(Input::Commands(commands)) => {
                if formats::is_new(&commands) {
                    app.draw();
                }
                commands.into_iter().for_each(|c| app.command(c));
            }
            Ok(Input::News(news)) => app.hear(news),
            Ok(Input::Loaded(loaded)) => app.loaded(loaded),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        app.tick(Instant::now());
    }
    app.keep_position();
    for download in app.downloads.cancel_all() {
        feeds::forget(&download);
    }
}

#[cfg(test)]
mod tests;
