//! Reader: articles from websites that someone follows, and books.
//!
//! Feeds are in `feeds.rs`, and books in `library.rs` and `epub.rs`. Both are read in the same way (`content.rs`, `paper.rs`
//! and `reading.rs`), with our own views, so nothing of a page or a book is ever run. Only `work.rs` asks servers. See
//! `READER.md`.

mod add;
mod book;
mod catalog;
mod content;
mod draw;
mod epub;
mod extract;
mod feeds;
mod free;
mod library;
mod paper;
mod pictures;
mod reading;
mod settings;
mod text;
mod widgets;
mod words;
mod work;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

use byo::{Command, Prop};
use byo_feeds::{Answer, Ask, Outline, address, markup};
use byo_kit::alert::{self, Alert};
use byo_kit::copied::Copied;
use byo_kit::mirror::Writing;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, shorten};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::text_tools::{self, TextTools};
use byo_kit::web::{Curl, Fetch};
use byo_kit::{context, files, folders, formats, opening, routes, share};
use byo_kit::{tr, trn};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use add::Adding;
use book::BookWindow;
use content::{Block, Kind, Places, Sheet};
use feeds::{Article, Choice, Key, Store};
use library::{Entry, States};
use pictures::Pictures;
use reading::Reading;
use text::{Popup, Speaking};
use work::{Done, Threads, Workers};

/// Opens a feed that is there already, from a notification
const FEED: &str = "byo-reader:feed/";

const APP: &str = "org.byo.Reader";

/// What others can go on with here: an article, by its address. Also in our `.desktop` file
const ARTICLE: &str = "org.byo.Reader.article";
/// Who we are for those who run the servers
const AGENT: &str = "byo-reader/1";

/// Images of websites aren't larger than that as a file.
const LARGEST_IMAGE: u64 = 16 << 20;
const LARGEST_PAGE: u64 = 8 << 20;
/// How long images are kept after they were loaded
const KEPT_IMAGES: Duration = Duration::from_secs(60 * 86_400);

/// Servers of these only count who reads something.
const COUNTERS: [&str; 7] = [
    "feedburner.com/~",
    "feeds.feedblitz.com/~",
    "pixel.wp.com",
    "stats.wordpress.com",
    "doubleclick.net",
    "google-analytics.com",
    "feedsportal.com",
];

type Web = Arc<dyn Fetch + Send + Sync>;

/// One of our windows
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Win {
    Main,
    Book(u64),
}

/// How far in someone is, if there is only space for one page
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Side,
    List,
    Article,
}

/// Whether the full text of the page is shown, instead of what the feed has
#[derive(Debug, Clone, PartialEq)]
enum Full {
    Off,
    On,
    Loading,
    Failed(&'static str),
}

/// Where everything is
#[derive(Default)]
struct Folders {
    /// Nothing is saved without one, such as in tests.
    data: Option<PathBuf>,
    cache: Option<PathBuf>,
}

struct App {
    out: SharedOut,
    client: String,
    web: Web,
    workers: Box<dyn Workers>,
    zone: TimeZone,
    /// In seconds
    now: i64,
    folders: Folders,
    settings: Settings,
    pictures: Pictures,
    /// Something has to be drawn once all events are handled.
    is_dirty: bool,

    is_open: bool,
    /// It only gets new articles, and ends after that, see `services/background`.
    in_background: bool,
    /// It has begun with that.
    has_asked: bool,
    /// What is at the icon
    badge: Option<usize>,
    is_full: bool,
    width: f64,
    step: Step,
    store: Store,
    choice: Choice,
    /// The articles in the list, and which part of it has to be there
    list: Vec<Key>,
    range: (usize, usize),
    /// Those that were read while they were in the list, so they stay in it
    kept: HashSet<Key>,
    only_unread: bool,
    typed: String,
    /// Counts the fields, as another one is empty
    field: u64,
    shown: Option<Key>,
    full: Full,
    article: Reading,
    /// The feeds that are asked now
    busy: HashSet<String>,
    /// Someone wanted to have new articles, and not all answers are there yet.
    is_refreshing: bool,
    adding: Option<Adding>,
    /// What to add if someone agrees
    outlines: Vec<Outline>,
    /// What an alert or a menu is about
    about: Option<Choice>,

    shelf: Vec<Entry>,
    free: free::Free,
    shelf_range: (usize, usize),
    is_scanning: bool,
    states: States,
    books: Vec<BookWindow>,
    /// Files that are opened now, by a number
    opening: HashMap<u64, PathBuf>,

    /// The article that all images were wanted for
    all_images_for: Option<Key>,
    /// The next answer to an event says that we want the pointer until it is released.
    captures: bool,
    is_quitting: bool,
    popup: Option<Popup>,
    speaking: Option<Speaking>,
    /// How many texts were stopped that we haven't heard the end of
    ends_due: u32,
    copied: Copied,
    tools: TextTools,
    /// What opens websites
    opener: Option<String>,
    next: u64,
    drawn: draw::Drawn,
}

fn index_of(id: &str, start: &str) -> Option<usize> {
    let id = id.rsplit(':').next()?.strip_prefix(start)?;
    id.split('-').next()?.parse().ok()
}

fn hash(text: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Remove images that nobody has looked at for long.
fn prune(folder: &Path) {
    let Ok(all) = fs::read_dir(folder) else {
        return;
    };
    for entry in all.flatten() {
        let time = entry.metadata().and_then(|i| i.modified());
        let age = time
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok());
        if age.is_some_and(|age| age > KEPT_IMAGES) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// The blocks of an article. Images and links of it are relative to its page.
fn article_blocks(article: &Article, is_full: bool, has_images: bool) -> Vec<Block> {
    let html = match &article.full {
        Some(full) if is_full => full,
        _ => &article.html,
    };
    let link = |to: &str| address::join(&article.url, to);
    let picture = |to: &str| {
        let url = address::join(&article.url, to).filter(|_| has_images)?;
        let is_counter = COUNTERS.iter().any(|c| url.contains(c));
        (!is_counter).then(|| address::secure(&url))
    };
    let places = Places {
        link: &link,
        picture: &picture,
    };
    let mut blocks = content::read(&markup::html(html), &places, &Sheet::default());
    // Many repeat their title, which is above the text already.
    let is_title =
        |b: &Block| matches!(b.kind, Kind::Heading(_)) && b.text().trim() == article.title.trim();
    if blocks.first().is_some_and(is_title) {
        blocks.remove(0);
    }
    let has_picture = blocks
        .iter()
        .any(|b| matches!(b.kind, Kind::Picture { .. }));
    if let Some(key) = article
        .image
        .as_deref()
        .filter(|_| !has_picture)
        .and_then(picture)
    {
        blocks.insert(
            0,
            Block::new(
                Kind::Picture {
                    key,
                    alt: String::new(),
                },
                content::Rich::default(),
            ),
        );
    }
    blocks
}

impl App {
    fn new(
        out: SharedOut,
        client: String,
        (web, workers): (Web, Box<dyn Workers>),
        folders: Folders,
        (zone, now): (TimeZone, i64),
    ) -> Self {
        out.batch(|em| {
            em.observe_many(&["opener"])?;
            em.observe_many(&text_tools::OBSERVED)?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        formats::observe(&out);
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            // Translators: The name of the app for feeds and books, not a person
            byo_kit::tr_later!("Reader"),
            &settings::CARDS,
        );
        settings.start(&out);
        let books = folders.data.as_ref().map(|f| f.join("books"));
        let shelf = folders.cache.as_deref().map(library::remembered);
        Self {
            out,
            client,
            web,
            workers,
            zone,
            now,
            store: Store::load(folders.data.clone()),
            states: States::load(books),
            shelf: shelf.unwrap_or_default(),
            free: free::Free::default(),
            folders,
            settings,
            pictures: Pictures::default(),
            is_dirty: false,
            is_open: false,
            in_background: false,
            has_asked: false,
            badge: None,
            is_full: false,
            width: 0.0,
            step: Step::Side,
            choice: Choice::Unread,
            list: Vec::new(),
            range: (0, 0),
            kept: HashSet::new(),
            only_unread: false,
            typed: String::new(),
            field: 0,
            shown: None,
            full: Full::Off,
            article: Reading::new("a"),
            busy: HashSet::new(),
            is_refreshing: false,
            adding: None,
            outlines: Vec::new(),
            about: None,
            shelf_range: (0, 0),
            is_scanning: false,
            books: Vec::new(),
            opening: HashMap::new(),
            all_images_for: None,
            captures: false,
            is_quitting: false,
            popup: None,
            speaking: None,
            ends_due: 0,
            copied: Copied::default(),
            tools: TextTools::default(),
            opener: None,
            next: 0,
            drawn: draw::Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.refill();
        self.scan();
        self.fetch(false);
        self.is_dirty = true;
    }

    fn close(&mut self) {
        self.adding = None;
        self.settings.close(&self.out);
        self.is_open = false;
        let mut drawn = std::mem::take(&mut self.drawn);
        self.article = Reading::new("a");
        self.shown = None;
        self.step = Step::Side;
        if self.speaking.as_ref().is_some_and(|s| s.win == Win::Main) {
            self.stop_speaking();
        }
        self.page(|page| {
            drawn.doing.end(page);
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        self.is_dirty = true;
    }

    /// Whether there is something left to do
    fn goes_on(&self) -> bool {
        if self.in_background {
            return !self.has_asked || !self.busy.is_empty();
        }
        self.is_open
            || !self.books.is_empty()
            || !self.opening.is_empty()
            || self.store.subs().iter().any(|s| s.notifies)
    }

    /// How many articles are unread, at the icon. It is still true once the app is closed.
    fn show_count(&mut self) {
        let count = self.store.all_unread();
        if self.badge.replace(count) != Some(count) {
            let props = [val("badge", count.to_string()), flag("badge-stays")];
            self.out.batch(|em| em.patch("app", "main", &props));
        }
    }

    /// Draw everything that has changed since the last time.
    fn draw(&mut self) {
        self.show_count();
        // What isn't allowed is only found out while something is drawn.
        for _ in 0..2 {
            self.is_dirty = false;
            let mut page = Page::new(());
            if self.is_open {
                // It is only away while someone looks at the rest.
                let mut drawn = std::mem::take(&mut self.drawn);
                drawn.update(self, &mut page);
                self.drawn = drawn;
            }
            self.draw_books(&mut page);
            page.send(&self.out);
            self.read_pictures();
            if !self.is_dirty {
                break;
            }
        }
        self.pictures.sweep(&self.out);
        if let Err(e) = self.store.save() {
            tracing::error!("can't save the articles: {e}");
            self.tell(tr!("Your changes couldn’t be saved to the disk."));
        }
    }

    fn tell(&self, body: &str) {
        let note = [
            val("app", tr!("Reader")),
            val("app-id", APP),
            val("summary", tr!("The action couldn’t be completed")),
            val("body", body),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "trouble", &note));
    }

    fn alert(&self, id: &str, parent: &str, title: &str, text: &str) {
        let is_there = parent != "w" || self.is_open;
        self.page(|page| {
            let alert = Alert::new(title).text(text);
            let alert = if is_there {
                alert.parent(parent)
            } else {
                alert
            };
            alert.put(id, page);
        });
    }

    // -- Pictures ---------------------------------------------------------------------

    fn read_pictures(&mut self) {
        for key in self.pictures.take_wanted() {
            self.read_picture(key);
        }
    }

    fn read_picture(&mut self, key: String) {
        let cache = self.folders.cache.clone();
        let of_file = |path: PathBuf, most: u32| {
            fs::read(path)
                .ok()
                .and_then(|data| work::decode(&data, most))
        };
        if let Some(id) = key.strip_prefix("icon:") {
            let path = cache.map(|c| c.join("icons").join(id));
            return self.workers.add(Box::new(move || {
                let picture = path.and_then(|p| of_file(p, 64));
                Done::Picture(key, picture)
            }));
        }
        if let Some(of) = key.strip_prefix("cover:") {
            let path = cache.map(|c| library::cover(&c, of));
            return self.workers.add(Box::new(move || {
                let picture = path.and_then(|p| of_file(p, 480));
                Done::Picture(key, picture)
            }));
        }
        if let Some((book, path)) = self.book_picture(&key) {
            return self.workers.add(Box::new(move || {
                let data = book.lock().unwrap_or_else(|e| e.into_inner()).file(&path);
                Done::Picture(key, data.and_then(|d| work::decode(&d, u32::MAX)))
            }));
        }
        let shown = self.shown.as_ref();
        let article = shown.and_then(|k| Some((self.store.sub(&k.feed)?, self.store.get(k)?)));
        let is_trusted = article.is_some_and(|(sub, article)| sub.trusts(&article.url, &key));
        if !is_trusted && !self.article_has_all_images() {
            self.pictures.block(&key);
            self.is_dirty = true;
            return;
        }
        let web = self.web.clone();
        self.workers.add(Box::new(move || {
            let path = cache.map(|c| c.join("images").join(hash(&key)));
            let known = path.as_ref().and_then(|p| fs::read(p).ok());
            let data = known.or_else(|| {
                let ask = Ask {
                    largest: LARGEST_IMAGE,
                    ..Ask::new(AGENT)
                };
                let (data, _) = byo_feeds::fetch::file(&*web, &key, &ask).ok()?;
                if let Some(Err(e)) = path.map(|p| files::store(&p, &data)) {
                    tracing::warn!("can't keep an image: {e}");
                }
                Some(data)
            });
            Done::Picture(key, data.and_then(|d| work::decode(&d, u32::MAX)))
        }));
    }

    fn article_has_all_images(&self) -> bool {
        self.shown.is_some() && self.all_images_for == self.shown
    }

    /// Whether there are images in the article that aren't loaded
    fn has_blocked(&mut self) -> bool {
        let mut has_some = false;
        for block in &self.article.paper.blocks {
            if let Kind::Picture { key, .. } = &block.kind {
                has_some |= self.pictures.get(key) == pictures::State::Blocked;
            }
        }
        has_some
    }

    // -- Feeds --------------------------------------------------------------------------

    /// Ask for new articles of all feeds that it is time for.
    fn fetch(&mut self, is_wanted: bool) {
        let every = self.settings.number("refresh") as i64;
        for id in self.store.due(every, is_wanted, self.now) {
            self.fetch_one(&id);
        }
    }

    fn fetch_one(&mut self, id: &str) {
        let Some(sub) = self.store.sub(id) else {
            return;
        };
        if !self.busy.insert(id.to_owned()) {
            return;
        }
        let (id, url, known) = (id.to_owned(), sub.url.clone(), sub.known.clone());
        let web = self.web.clone();
        self.workers.add(Box::new(move || {
            let answer = byo_feeds::fetch::get(&*web, &url, &known, &Ask::new(AGENT));
            Done::Feed(id, answer)
        }));
    }

    /// Get the icon of a website, unless that was tried before.
    fn fetch_icon(&mut self, id: &str) {
        let (Some(sub), Some(cache)) = (self.store.sub(id), &self.folders.cache) else {
            return;
        };
        if cache.join("icons").join(id).exists() {
            return;
        }
        let home = if sub.home.is_empty() {
            sub.url.clone()
        } else {
            sub.home.clone()
        };
        let (id, icon, web) = (id.to_owned(), sub.icon.clone(), self.web.clone());
        self.workers.add(Box::new(move || {
            let ask = Ask {
                largest: LARGEST_PAGE,
                ..Ask::new(AGENT)
            };
            let file = |url: &str| byo_feeds::fetch::file(&*web, url, &ask).ok();
            let picture = |url: &str| {
                file(url)
                    .map(|(data, _)| data)
                    .filter(|d| work::decode(d, 64).is_some())
            };
            let from_page = || {
                let (data, kind) = file(&home)?;
                picture(&byo_feeds::find::icon(
                    &markup::text_of(&data, &kind),
                    &home,
                )?)
            };
            let own = Some(icon)
                .filter(|i| !i.is_empty())
                .and_then(|i| picture(&i));
            let found = own.or_else(from_page);
            let found = found.or_else(|| picture(&address::join(&home, "/favicon.ico")?));
            Done::Icon(id, found)
        }));
    }

    fn add_feed(&mut self, outline: &Outline) -> String {
        let id = self.store.add(outline);
        self.fetch_one(&id);
        id
    }

    /// An article has its feed in it, wherever someone has found it.
    fn route(&self) -> String {
        if let Some(key) = &self.shown {
            return routes::of(["feeds", &key.feed, &key.id]);
        }
        match &self.choice {
            Choice::Unread => "/".to_owned(),
            Choice::Today => routes::of(["today"]),
            Choice::Saved => routes::of(["saved"]),
            Choice::Books => routes::of(["books"]),
            Choice::Reading => routes::of(["books", "reading"]),
            Choice::Finished => routes::of(["books", "finished"]),
            Choice::Free => routes::of(["books", "free"]),
            Choice::Folder(name) => routes::of(["folders", name]),
            Choice::Feed(id) => routes::of(["feeds", id]),
        }
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let choice = match parts.as_slice() {
            [] => Choice::Unread,
            ["today"] => Choice::Today,
            ["saved"] => Choice::Saved,
            ["books"] => Choice::Books,
            ["books", "reading"] => Choice::Reading,
            ["books", "finished"] => Choice::Finished,
            ["books", "free"] => Choice::Free,
            ["folders", name] if self.store.folders().iter().any(|f| f == name) => {
                Choice::Folder((*name).to_owned())
            }
            ["feeds", id] if self.store.sub(id).is_some() => Choice::Feed((*id).to_owned()),
            ["feeds", feed, id] => {
                let key = Key {
                    feed: (*feed).to_owned(),
                    id: (*id).to_owned(),
                };
                return self.go_to_article(key);
            }
            _ => return false,
        };
        self.choose(choice);
        self.step = Step::List;
        true
    }

    fn go_to_article(&mut self, key: Key) -> bool {
        if self.store.get(&key).is_none() {
            return false;
        }
        if !self.list.contains(&key) {
            self.choose(Choice::Feed(key.feed.clone()));
            // Otherwise, it isn't in the list if it was read before.
            self.kept.insert(key.clone());
            self.refill();
        }
        let at = self.list.iter().position(|k| *k == key);
        at.into_iter().for_each(|at| self.open_article(at));
        at.is_some()
    }

    fn choose(&mut self, choice: Choice) {
        self.kept.clear();
        self.typed.clear();
        self.field += 1;
        self.choice = choice;
        // The list only asks for others if it needs more than those that it has asked for.
        self.page(|page| page.message("reveal", "articles", &[val("index", "0")]));
        self.shown = None;
        self.show_article();
        self.refill();
        if self.choice.is_shelf() {
            self.scan();
        }
        self.is_dirty = true;
    }

    fn refill(&mut self) {
        let today = words::today(self.now, &self.zone);
        let list = self.store.list(
            &self.choice,
            &self.typed,
            self.only_unread,
            &self.kept,
            &today,
        );
        self.list = list;
        // What is shown can have come from somewhere else.
        self.is_dirty = true;
    }

    fn at(&self) -> Option<usize> {
        let shown = self.shown.as_ref()?;
        self.list.iter().position(|k| k == shown)
    }

    fn open_article(&mut self, at: usize) {
        let Some(key) = self.list.get(at).cloned() else {
            return;
        };
        self.step = Step::Article;
        self.is_dirty = true;
        if self.shown.as_ref() == Some(&key) {
            return;
        }
        self.mark(&key, true);
        self.shown = Some(key);
        self.show_article();
    }

    /// Show the text of the article that is chosen now, from its start.
    fn show_article(&mut self) {
        let article = self.shown.as_ref().and_then(|k| self.store.get(k));
        self.full = match article {
            Some(Article { full: Some(_), .. }) => Full::On,
            _ => Full::Off,
        };
        self.all_images_for = None;
        if self.speaking.as_ref().is_some_and(|s| s.win == Win::Main) {
            self.stop_speaking();
        }
        self.read_article();
    }

    fn read_article(&mut self) {
        let article = self.shown.as_ref().and_then(|k| self.store.get(k));
        let blocks =
            article.map(|a| article_blocks(a, self.full == Full::On, self.settings.is("images")));
        self.article
            .set(blocks.unwrap_or_default(), Some(paper::Spot::default()));
        self.show_article_writing();
        self.is_dirty = true;
    }

    /// Feeds don't say how they are written, but one can guess it from their letters.
    fn show_article_writing(&mut self) {
        let blocks = &self.article.paper.blocks;
        let text: String = blocks.iter().take(30).map(|b| &*b.rich.text).collect();
        let usual = Writing::usual_for(&text);
        let writing = settings::writing(self.settings.get("writing"), None, usual, "");
        self.article.set_writing(writing);
    }

    fn mark(&mut self, key: &Key, is_read: bool) {
        self.kept.insert(key.clone());
        self.store.change_article(key, |a| a.is_read = is_read);
        self.is_dirty = true;
    }

    fn mark_all(&mut self, choice: &Choice) {
        let today = words::today(self.now, &self.zone);
        let all = self.store.list(choice, "", true, &HashSet::new(), &today);
        for key in all {
            self.mark(&key, true);
        }
    }

    /// The list has other rows now. Those that are far above were scrolled past.
    fn ranged(&mut self, first: usize, last: usize) {
        if self.settings.is("mark-scrolled") && first > self.range.0 {
            let passed = self.list.iter().take(first).skip(self.range.0);
            let passed: Vec<_> = passed.cloned().collect();
            for key in passed {
                self.mark(&key, true);
            }
        }
        self.range = (first, last + 1);
        self.is_dirty = true;
    }

    fn step_article(&mut self, by: isize) -> bool {
        let to = match self.at() {
            Some(at) => at.checked_add_signed(by),
            None => Some(0),
        };
        let Some(to) = to.filter(|t| *t < self.list.len()) else {
            return false;
        };
        self.open_article(to);
        self.draw();
        self.page(|page| page.message("select", "articles", &[val("selected", to.to_string())]));
        true
    }

    fn show_full(&mut self) {
        let Some(key) = self.shown.clone() else {
            return;
        };
        let Some(article) = self.store.get(&key) else {
            return;
        };
        self.is_dirty = true;
        match (&self.full, &article.full) {
            (Full::On, _) => self.full = Full::Off,
            (_, Some(_)) => self.full = Full::On,
            (Full::Loading, _) => return,
            _ => {
                self.full = Full::Loading;
                let (url, web) = (article.url.clone(), self.web.clone());
                return self.workers.add(Box::new(move || {
                    let ask = Ask {
                        largest: LARGEST_PAGE,
                        ..Ask::new(AGENT)
                    };
                    let page = byo_feeds::fetch::file(&*web, &url, &ask);
                    let text = page.map(|(data, kind)| {
                        extract::article(&markup::text_of(&data, &kind), &url).unwrap_or_default()
                    });
                    Done::Full(key.feed, key.id, text)
                }));
            }
        }
        self.read_article();
    }

    fn notify(&self, id: &str, fresh: &[Article]) {
        let Some(sub) = self.store.sub(id).filter(|s| s.notifies) else {
            return;
        };
        let Some(first) = fresh.first() else {
            return;
        };
        let title = if first.title.is_empty() {
            &first.excerpt
        } else {
            &first.title
        };
        let body = match fresh.len() {
            1 => shorten(title, 200),
            count => trn!(
                "{count} new article, such as “{title}”",
                "{count} new articles, such as “{title}”",
                count,
                title = shorten(title, 150)
            ),
        };
        if self.in_background {
            // This has ended before someone could choose it.
            let note = [
                val("summary", shorten(sub.name(), 100)),
                val("body", body),
                val("url", format!("{FEED}{id}")),
            ];
            return self
                .page(|page| page.put("background-notification", &format!("news-{id}"), &note));
        }
        let note = [
            val("app", tr!("Reader")),
            val("app-id", APP),
            val("summary", shorten(sub.name(), 100)),
            val("body", body),
            flag("default"),
        ];
        self.page(|page| page.put("notification", &format!("news-{id}"), &note));
    }

    // -- What was done in the background --------------------------------------------------

    fn done(&mut self, done: Done) {
        self.is_dirty = true;
        match done {
            Done::Feed(id, answer) => {
                self.busy.remove(&id);
                let is_new = self.store.sub(&id).is_some_and(|s| s.checked == 0);
                match answer {
                    Ok(Answer::Same) => self.store.is_same(&id, self.now),
                    Ok(Answer::New(news)) => {
                        let fresh = self.store.news(&id, *news, self.now);
                        if !is_new {
                            self.notify(&id, &fresh);
                        }
                        self.refill();
                    }
                    Err(problem) => self.store.failed(&id, problem, self.now),
                }
                self.fetch_icon(&id);
                self.is_refreshing &= !self.busy.is_empty();
            }
            Done::Found(number, result) => self.found(number, result),
            Done::Icon(id, data) => {
                if let Some(cache) = &self.folders.cache {
                    // An empty one says that there is none.
                    let path = cache.join("icons").join(&id);
                    if let Err(e) = files::store(&path, data.unwrap_or_default()) {
                        tracing::warn!("can't keep an icon: {e}");
                    }
                    self.pictures.retry();
                }
            }
            Done::Full(feed, id, text) => {
                let key = Key { feed, id };
                let is_shown = self.shown.as_ref() == Some(&key);
                let problem = match text {
                    Ok(text) if text.is_empty() => {
                        Some(tr!("The article couldn’t be found on its page."))
                    }
                    Ok(text) => {
                        self.store.change_article(&key, |a| a.full = Some(text));
                        None
                    }
                    Err(problem) => Some(match problem {
                        byo_feeds::Problem::Web(byo_kit::web::Trouble::TooLarge) => {
                            tr!("The page is too large.")
                        }
                        problem => problem.text(),
                    }),
                };
                if is_shown && self.full == Full::Loading {
                    self.full = problem.map_or(Full::On, Full::Failed);
                    if self.full == Full::On {
                        self.read_article();
                    }
                }
            }
            Done::Picture(key, picture) => {
                self.is_dirty = self.pictures.arrived(&key, picture, &self.out);
            }
            Done::Books(shelf) => {
                self.is_scanning = false;
                self.shelf = shelf;
                // Covers may be there now.
                self.pictures.retry();
            }
            Done::Book(number, result) => self.book_opened(number, result),
            Done::FreeBooks(number, found) => self.free_found(number, found),
            Done::FreeBook(hit, result) => self.free_arrived(&hit, result),
            Done::Search(number, found) => self.book_searched(number, found),
        }
    }

    // -- Books ----------------------------------------------------------------------------

    fn books_folder(&self) -> PathBuf {
        let usual = || {
            let special = folders::special();
            let documents = special.into_iter().find(|(_, role)| *role == "documents");
            documents
                .map_or_else(|| folders::home().join("Documents"), |(path, _)| path)
                .join("Books")
        };
        self.settings.folder("folder").unwrap_or_else(usual)
    }

    /// The places in `shelf` of the books that are shown
    fn on_shelf(&self) -> Vec<usize> {
        let state = |i: &usize| self.states.get(&self.shelf[*i].key);
        let all = 0..self.shelf.len();
        match self.choice {
            Choice::Reading => {
                let mut all: Vec<_> = all
                    .filter(|i| state(i).is_some_and(|s| s.opened > 0 && !s.is_finished))
                    .collect();
                // The one that was open last comes first.
                all.sort_by_key(|i| std::cmp::Reverse(state(i).map(|s| s.opened)));
                all
            }
            Choice::Finished => all
                .filter(|i| state(i).is_some_and(|s| s.is_finished))
                .collect(),
            _ => all.collect(),
        }
    }

    fn scan(&mut self) {
        let Some(cache) = self.folders.cache.clone().filter(|_| !self.is_scanning) else {
            return;
        };
        self.is_scanning = true;
        let folder = self.books_folder();
        self.workers.add(Box::new(move || {
            Done::Books(library::scan(&folder, &cache))
        }));
    }

    fn add_books(&mut self, paths: &str) {
        let folder = self.books_folder();
        let added = paths
            .lines()
            .map(|path| library::add(Path::new(path), &folder));
        let added: Vec<_> = added.collect();
        if let Some(Err(e)) = added.into_iter().find(Result::is_err) {
            tracing::error!("can't add a book: {e}");
            self.alert(
                "alert-info",
                "w",
                tr!("The book couldn’t be added"),
                tr!("Check that there is enough space on the disk."),
            );
        }
        self.is_scanning = false;
        self.scan();
    }

    // -- Files and addresses ----------------------------------------------------------------

    /// What another program wants to have opened
    fn show_feed(&mut self, id: &str) {
        self.show();
        if self.store.sub(id).is_some() {
            self.choose(Choice::Feed(id.to_owned()));
            self.step = Step::List;
        }
    }

    fn open_wanted(&mut self, props: &[Prop]) {
        let paths = get(props, "paths")
            .or(get(props, "path"))
            .unwrap_or_default();
        let url = get(props, "url").unwrap_or_default();
        if let Some(feed) = url.strip_prefix(FEED) {
            return self.show_feed(feed);
        }
        let mut has_feeds = !url.is_empty() || paths.is_empty();
        for path in paths.lines() {
            let path = Path::new(path);
            let is_book = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("epub"));
            if is_book {
                self.open_book(path.to_owned());
            } else {
                has_feeds = true;
                self.show();
                self.import(path);
            }
        }
        if has_feeds {
            self.show();
        }
        if !url.is_empty() {
            // It is only looked at once someone wants that.
            self.open_adding(url, get(props, "seat").unwrap_or_default());
        }
    }

    fn import(&mut self, path: &Path) {
        let list = fs::read(path)
            .ok()
            .and_then(|data| byo_feeds::opml::parse(&data));
        let Some(list) = list.filter(|l| !l.is_empty()) else {
            let text = tr!("The file isn’t a list of feeds (OPML).");
            return self.alert("alert-info", "w", tr!("No feeds could be imported"), text);
        };
        let title = trn!("Import {count} feed?", "Import {count} feeds?", list.len());
        self.outlines = list;
        self.page(|page| {
            Alert::new(&title)
                .text(tr!("Their servers will be asked for new articles regularly, and see your IP address."))
                // Translators: The verb, such as on a button
                .button("import", tr!("Import"))
                .cancel()
                .parent("w")
                .put("alert-import", page);
        });
    }

    fn file_dialog(&self, id: &str, more: &[Prop]) {
        let mut props = vec![val("parent", "w")];
        props.extend_from_slice(more);
        self.page(|page| page.put("file-dialog", id, &props));
    }

    fn file_chosen(&mut self, id: &str, kind: &str, props: &[Prop]) {
        self.page(|page| page.remove("file-dialog", id));
        let paths = get(props, "paths")
            .filter(|_| kind == "select")
            .unwrap_or_default();
        let Some(first) = paths.lines().next().map(PathBuf::from) else {
            return;
        };
        match id {
            "file-import" => self.import(&first),
            "file-book" => self.add_books(paths),
            _ => {
                let text = byo_feeds::opml::write(tr!("Feeds"), &self.store.outlines());
                if let Err(e) = files::write(&first, text) {
                    tracing::error!("can't export: {e}");
                    self.alert(
                        "alert-info",
                        "w",
                        tr!("The feeds couldn’t be exported"),
                        tr!("The file couldn’t be written."),
                    );
                }
            }
        }
    }

    fn open_link(&mut self, url: &str, event: &[Prop]) {
        let is_web = matches!(address::scheme(url).as_deref(), Some("http" | "https"));
        if let Some(opener) = self.opener.clone().filter(|_| is_web) {
            let seq = self.number();
            let mut props = vec![val("url", url)];
            props.extend(opening::asked_by(event));
            self.out
                .batch(|em| em.request("open", seq, &opener, &props));
        }
    }

    fn copy(&mut self, text: String, seat: &str) {
        let mut page = Page::new(());
        self.copied.put(&mut page, text, seat);
        page.send(&self.out);
    }

    // -- What people do ---------------------------------------------------------------------

    /// Whether something can be done now
    fn can(&self, name: &str) -> bool {
        let article = self.shown.as_ref().and_then(|k| self.store.get(k));
        let has_feeds = !self.store.subs().is_empty();
        match name {
            "read" | "save" | "speak" => article.is_some(),
            "full" | "browser" | "share" | "copy-link" => {
                article.is_some_and(|a| !a.url.is_empty())
            }
            "copy" => self.article.paper.selected().is_some(),
            "next" => self
                .at()
                .map_or(!self.list.is_empty(), |at| at + 1 < self.list.len()),
            "previous" => self.at().is_some_and(|at| at > 0),
            "refresh" | "export" => has_feeds,
            "mark-all" => self
                .list
                .iter()
                .any(|k| self.store.get(k).is_some_and(|a| !a.is_read)),
            "larger" | "smaller" => settings::resized(&self.settings, name == "larger").is_some(),
            _ => true,
        }
    }

    /// Something from a menu, the toolbar or a key of the main window. Returns whether there was something to do.
    fn act(&mut self, name: &str, event: &[Prop]) -> bool {
        let seat = get(event, "seat").unwrap_or_default();
        if !self.can(name) {
            return false;
        }
        self.is_dirty = true;
        if let Some(done) = self.act_on_text(Win::Main, name, event) {
            return done;
        }
        let shown = self.shown.clone();
        match name {
            "add" => self.open_adding("", seat),
            "free" => {
                self.choose(Choice::Free);
                self.step = Step::List;
            }
            "import" => {
                let props = [
                    val("mode", "open"),
                    val("title", tr!("Import Feeds")),
                    val(
                        "filters",
                        format!(
                            "{}:*.opml *.xml;{}:*",
                            tr!("Lists of feeds"),
                            tr!("All files")
                        ),
                    ),
                ];
                self.file_dialog("file-import", &props);
            }
            "export" => {
                let props = [
                    val("mode", "save"),
                    val("title", tr!("Export Feeds")),
                    val("name", "Feeds.opml"),
                ];
                self.file_dialog("file-export", &props);
            }
            "add-book" => {
                let props = [
                    val("mode", "open"),
                    val("title", tr!("Add Books")),
                    val("filters", format!("{}:*.epub", tr!("Books"))),
                    val("accept", tr!("Add")),
                    flag("multiple"),
                ];
                self.file_dialog("file-book", &props);
            }
            "close" => self.close(),
            "refresh" => {
                self.fetch(true);
                self.is_refreshing = !self.busy.is_empty();
            }
            "mark-all" => {
                let choice = self.choice.clone();
                self.mark_all(&choice);
            }
            "unread" => {
                self.only_unread = !self.only_unread;
                self.kept.clear();
                self.refill();
            }
            "read" | "save" => {
                if let Some(key) = &shown {
                    match name {
                        "read" => {
                            let is_read = self.store.get(key).is_some_and(|a| a.is_read);
                            self.mark(key, !is_read);
                        }
                        _ => self.store.change_article(key, |a| a.is_saved = !a.is_saved),
                    }
                }
            }
            "full" => self.show_full(),
            "images" => {
                self.all_images_for = shown;
                self.pictures.retry();
            }
            "browser" | "copy-link" | "share" => {
                let article = shown.as_ref().and_then(|k| self.store.get(k));
                let Some((url, title)) = article.map(|a| (a.url.clone(), a.title.clone())) else {
                    return false;
                };
                match name {
                    "browser" => self.open_link(&url, event),
                    "copy-link" => self.copy(url, seat),
                    _ => self.page(|page| {
                        let what = vec![val("url", url), val("title", title)];
                        share::ask("share", "w", what, seat, page);
                    }),
                }
            }
            "next" | "previous" => return self.step_article(if name == "next" { 1 } else { -1 }),
            "find" => {
                self.step = self.step.max(Step::List);
                self.draw();
                let field = format!("find-{}", self.field);
                self.page(|page| page.focus(&field, seat));
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]))
            }
            "fullscreen" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            _ => return self.act_on_choice(name),
        }
        true
    }

    /// Something from the menu of a feed or folder at the side
    fn act_on_choice(&mut self, name: &str) -> bool {
        let Some(choice) = self.about.clone() else {
            return false;
        };
        let feed = match &choice {
            Choice::Feed(id) => self.store.sub(id).cloned(),
            _ => None,
        };
        let ask = |app: &Self, id: &str, title: &str, value: &str, hint: &str| {
            app.page(|page| {
                Alert::new(title)
                    .field(value, hint)
                    .button("ok", tr!("OK"))
                    .cancel()
                    .parent("w")
                    .put(id, page);
            });
        };
        match (name, &choice, feed) {
            ("mark", ..) => self.mark_all(&choice),
            ("rename", Choice::Folder(folder), _) => ask(
                self,
                "alert-rename",
                tr!("Rename folder"),
                folder,
                tr!("Name"),
            ),
            ("rename", _, Some(sub)) => ask(
                self,
                "alert-rename",
                tr!("Rename feed"),
                sub.name(),
                tr!("Name"),
            ),
            ("move", _, Some(sub)) => ask(
                self,
                "alert-move",
                tr!("Move to folder"),
                &sub.folder,
                tr!("Name of the folder"),
            ),
            ("take-out", _, Some(sub)) => self.store.change(&sub.id, |s| s.folder.clear()),
            ("notify", _, Some(sub)) => self.store.change(&sub.id, |s| s.notifies = !s.notifies),
            ("all-images", _, Some(sub)) => {
                self.store
                    .change(&sub.id, |s| s.has_all_images = !s.has_all_images);
                self.pictures.retry();
            }
            ("copy-address", _, Some(sub)) => self.copy(sub.url, ""),
            ("remove", _, Some(sub)) => {
                let title = tr!("Remove “{feed}”?", feed = shorten(sub.name(), 60));
                self.page(|page| {
                    Alert::new(&title)
                        .text(tr!(
                            "Its articles are removed as well, including those you saved."
                        ))
                        .danger("remove", tr!("Remove"))
                        .cancel()
                        .parent("w")
                        .put("alert-remove", page);
                });
            }
            _ => return false,
        }
        true
    }

    fn alert_answer(&mut self, id: &str, props: &[Prop]) {
        self.page(|page| page.remove("alert", id));
        self.is_dirty = true;
        let answer = alert::Answer::of(props);
        let name = answer.text.trim().to_owned();
        match (id, answer.button, self.about.take()) {
            ("alert-import", "import", _) => {
                for outline in std::mem::take(&mut self.outlines) {
                    self.add_feed(&outline);
                }
            }
            ("alert-rename", "ok", Some(Choice::Folder(folder))) => {
                self.store.rename_folder(&folder, &name);
                if self.choice == Choice::Folder(folder) {
                    self.choice = Choice::Folder(name);
                }
            }
            ("alert-rename", "ok", Some(Choice::Feed(feed))) => {
                self.store.change(&feed, |s| s.name = name)
            }
            ("alert-move", "ok", Some(Choice::Feed(feed))) => {
                self.store.change(&feed, |s| s.folder = name)
            }
            ("alert-remove", "remove", Some(Choice::Feed(feed))) => {
                self.store.remove(&feed);
                if let Some(cache) = &self.folders.cache {
                    let _ = fs::remove_file(cache.join("icons").join(&feed));
                }
                self.choose(Choice::Unread);
            }
            _ => {}
        }
    }

    fn configure(&self, window: &str, props: &[Prop]) {
        self.page(|page| page.resize(window, props));
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                self.setting_changed(key);
                return true;
            }
        }
        if let Some(handled) = self.text_event(kind, id, props) {
            return handled;
        }
        if let Some(number) = book::number_of(id) {
            return self.book_event(number, kind, id, props);
        }
        if id.starts_with("add-") {
            return self.adding_event(kind, id, props);
        }
        if id.starts_with("free-") {
            return self.free_event(kind, id, props);
        }
        if id.starts_with(byo_kit::consent::SHEET) {
            return self.consent_event(kind, id, props);
        }
        match (id, kind) {
            ("main", "activate") => self.show(),
            ("main", "open") => self.open_wanted(props),
            ("main", "continue") => {
                // Without the feed, a browser can show it.
                let url = get(props, "url").filter(|_| get(props, "type") == Some(ARTICLE));
                let Some(key) = url.and_then(|url| self.store.with_url(url)) else {
                    return false;
                };
                self.show();
                self.choose(Choice::Feed(key.feed.clone()));
                self.step = Step::Article;
                self.mark(&key, true);
                self.shown = Some(key);
                self.show_article();
            }
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.show();
                self.settings.show(seat, &self.out);
            }
            ("main", "quit") => {
                self.close_books();
                self.close();
                // Even if there are notifications, someone wants it to end now.
                self.is_quitting = true;
            }
            ("w", "close") => self.close(),
            ("trouble", "close") => self.page(|page| page.remove("notification", "trouble")),
            ("w", "configure") => {
                byo_kit::device::configured("w", props);
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.configure("w", props);
            }
            ("w", "activate") => self.focus(seat),
            ("body", "keydown") => return self.key(props),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.is_dirty = true;
            }
            ("nav", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("nav", "back") => (self.step, self.is_dirty) = (Step::Side, true),
            ("inner", "back") => (self.step, self.is_dirty) = (Step::List, true),
            ("places", "select") => {
                let choice = get(props, "selected").and_then(|s| s.parse().ok());
                let choice = choice.and_then(|at| draw::choice_at(self, at));
                if let Some(choice) = choice {
                    if choice != self.choice {
                        self.choose(choice);
                    }
                    self.step = Step::List;
                }
                self.is_dirty = true;
            }
            ("articles", "range") => {
                let of = |name| number(props, name).unwrap_or(0.0) as usize;
                self.ranged(of("first"), of("last"));
            }
            ("articles", "select") => {
                if let Some(at) = get(props, "selected").and_then(|s| s.parse().ok()) {
                    self.open_article(at);
                }
            }
            ("articles", "refresh") => {
                self.act("refresh", props);
            }
            ("articles", "press") => {
                let at = number(props, "index").unwrap_or(-1.0) as usize;
                let Some(key) = self.list.get(at).cloned() else {
                    return false;
                };
                let article = self.store.get(&key);
                let (is_read, is_saved) =
                    article.map_or((false, false), |a| (a.is_read, a.is_saved));
                match get(props, "action") {
                    Some("save") => self.store.change_article(&key, |a| a.is_saved = !is_saved),
                    _ => self.mark(&key, !is_read),
                }
                self.is_dirty = true;
            }
            ("list-area", "pointerdown") if context::is_wanted(props, "article-") => {
                // The menu is about the one that is shown, which the list has just chosen.
                self.draw();
                self.open_popup(Win::Main, draw::article_menu(self), props);
            }
            ("shelf", "range") => {
                let of = |name| number(props, name).unwrap_or(0.0) as usize;
                self.shelf_range = (of("first"), of("last") + 1);
                self.is_dirty = true;
            }
            ("shelf", "open") => {
                let at = number(props, "index").unwrap_or(-1.0) as usize;
                let book = self.on_shelf().get(at).map(|i| self.shelf[*i].path.clone());
                if let Some(path) = book {
                    self.open_book(path);
                }
            }
            ("shelf", "select" | "press") => {}
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            (_, "select" | "close") if id.starts_with("file-") => self.file_chosen(id, kind, props),
            (_, "activate" | "close") if id.starts_with("news-") => {
                self.page(|page| page.remove("notification", id));
                if kind == "activate" {
                    self.show_feed(id.trim_start_matches("news-"));
                }
            }
            (_, "press" | "close") if id.starts_with("alert-") => self.alert_answer(id, props),
            (_, "input" | "change")
                if index_of(id, "find-") == usize::try_from(self.field).ok() =>
            {
                get(props, "value")
                    .unwrap_or_default()
                    .clone_into(&mut self.typed);
                self.refill();
            }
            (_, "pointerdown") if id.starts_with("fold-") => {
                let folder = index_of(id, "fold-").and_then(|at| draw::choice_at(self, at));
                if let Some(Choice::Folder(folder)) = folder {
                    self.fold(&folder);
                }
            }
            (_, "change") if id.starts_with("side-") => {
                let section = index_of(id, "side-").and_then(|at| draw::section_at(self, at));
                let Some(section) = section else {
                    return false;
                };
                self.fold(section);
            }
            (_, "pointerdown") if id.starts_with("side-") => return self.side_menu(id, props),
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "now" | "head", name)), "press" | "activate") => {
                    return self.act(name, props);
                }
                _ => return false,
            },
        }
        true
    }

    /// The folders that are closed, one per line
    fn is_folded(&self, folder: &str) -> bool {
        self.settings.get("closed").lines().any(|f| f == folder)
    }

    fn fold(&mut self, folder: &str) {
        let is_folded = self.is_folded(folder);
        let all = self.settings.get("closed").lines().filter(|f| *f != folder);
        let mut all: Vec<_> = all.map(str::to_owned).collect();
        all.extend((!is_folded).then(|| folder.to_owned()));
        self.settings.set("closed", &all.join("\n"), &self.out);
        self.is_dirty = true;
    }

    fn side_menu(&mut self, id: &str, props: &[Prop]) -> bool {
        if get(props, "button") != Some("2") {
            return false;
        }
        let choice = index_of(id, "side-").and_then(|at| draw::choice_at(self, at));
        let Some(choice) = choice.filter(|c| !c.is_about_books()) else {
            return false;
        };
        let items = draw::choice_menu(self, &choice);
        self.about = Some(choice);
        self.open_popup(Win::Main, items, props);
        true
    }

    fn setting_changed(&mut self, key: &str) {
        self.is_dirty = true;
        match key {
            "refresh" => self.fetch(false),
            "images" => self.read_article(),
            "folder" if !self.in_background => {
                self.is_scanning = false;
                self.scan();
            }
            "font" | "font-size" | "spacing" | "justify" => {
                self.article.restyle();
                self.books.iter_mut().for_each(|b| b.reading.restyle());
            }
            "layout" | "turn" | "page-size" | "zoom" => self.show_layout(),
            "writing" => {
                self.show_article_writing();
                self.show_layout();
            }
            _ => {}
        }
    }

    fn focus(&self, seat: &str) {
        let target = match (self.step, &self.choice) {
            (Step::Side, _) => "places",
            (_, Choice::Free) => "free-find",
            (_, choice) if choice.is_shelf() => "shelf",
            _ => "articles",
        };
        self.page(|page| page.focus(target, seat));
    }

    fn key(&mut self, props: &[Prop]) -> bool {
        let target = get(props, "target").unwrap_or_default();
        let is_finding = target
            .rsplit(':')
            .next()
            .is_some_and(|t| t.starts_with("find-"));
        let key = get(props, "key").unwrap_or_default();
        let found = byo_kit::menus::pressed(&draw::MENUS, props);
        if let Some(name) = found {
            // In a field, these are about its text.
            let is_about_text = is_finding && matches!(name, "copy" | "select-all");
            return !is_about_text && self.act(name, props);
        }
        let is_plain = !["mod-ctrl", "mod-meta", "mod-alt"]
            .iter()
            .any(|m| has(props, m));
        if is_finding || !is_plain || self.choice.is_about_books() {
            return false;
        }
        match key {
            "j" => self.act("next", props),
            "k" => self.act("previous", props),
            "s" => self.act("save", props),
            "m" => self.act("read", props),
            "v" => self.act("browser", props),
            "f" => self.act("full", props),
            "r" => self.act("refresh", props),
            " " | "Space" | "PageDown" if self.shown.is_some() => {
                self.turn(Win::Main, if has(props, "mod-shift") { -1 } else { 1 });
                true
            }
            "PageUp" if self.shown.is_some() => {
                self.turn(Win::Main, -1);
                true
            }
            "Escape" if self.article.paper.selection.is_some() => {
                self.article.paper.selection = None;
                self.is_dirty = true;
                true
            }
            "Escape" if self.step > Step::Side => {
                self.step = if self.step == Step::Article {
                    Step::List
                } else {
                    Step::Side
                };
                self.is_dirty = true;
                true
            }
            _ => false,
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Upsert { kind, id, props } => {
                if kind == "opener" {
                    self.opener = Some(id.to_string());
                }
                self.tools.learn(&kind, &id, &props, true);
            }
            Command::Patch { kind, id, props } => {
                self.tools.learn(&kind, &id, &props, false);
            }
            Command::Destroy { kind, id } => {
                if kind == "opener" {
                    self.opener = None;
                }
                self.tools.forget(&kind, &id);
            }
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "text-hit" => {
                self.text_answer(seq, &props);
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map_or("", |t| t.as_ref());
                let answer = match kind.as_str() {
                    "text-context" => self.text_context(target),
                    kind => (self.copied.answer(kind, target, &props))
                        .unwrap_or_else(|| vec![val("error", "unhandled")]),
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let local = id.rsplit(':').next().unwrap_or_default().to_owned();
                let handled = self.event(kind.as_str(), &local, &props);
                let mut answer = vec![val("handled", handled.to_string())];
                if std::mem::take(&mut self.captures) {
                    answer.push(val("capture", "true"));
                }
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            _ => {}
        }
    }

    /// How long there is nothing to do by itself
    fn rest(&self) -> Duration {
        let turned = self.books.iter().filter_map(|b| b.reading.due()).min();
        let rest = turned.map(|due| due.saturating_duration_since(Instant::now()));
        rest.unwrap_or(Duration::from_secs(60))
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        self.is_dirty |= formats::is_new(&commands);
        for command in commands {
            self.command(command);
        }
        self.finish()
    }

    /// Show what is different after something has happened. Returns whether to go on.
    fn finish(&mut self) -> bool {
        // What people have chosen about it has to be known first.
        if self.in_background && !self.has_asked && self.settings.is_known() {
            self.has_asked = true;
            self.fetch(false);
        }
        if self.is_dirty {
            self.draw();
        }
        self.ask_texts();
        !self.is_quitting && self.goes_on()
    }
}

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    Done(Done),
    End,
}

fn now() -> i64 {
    Timestamp::now().as_second()
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    if std::env::args().nth(1).is_some_and(|a| a == "--widgets") {
        let io = byo::pipes::Io::of_process("reader");
        std::process::exit(byo_kit::widgets::run(io, "reader", widgets::Widgets));
    }
    let (sender, inputs) = mpsc::channel();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "reader".into());
    let answers = sender.clone();
    let workers = Threads::new(move |done| drop(answers.send(Input::Done(done))));
    let cache = folders::cache().join("byo-os/reader");
    let images = cache.join("images");
    std::thread::spawn(move || prune(&images));
    let places = Folders {
        data: Some(folders::data().join("byo-os/reader")),
        cache: Some(cache),
    };
    let mut app = App::new(
        SharedOut::new(io::stdout()),
        client,
        (Arc::new(Curl), Box::new(workers)),
        places,
        (TimeZone::system(), now()),
    );
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        drop(sender.send(Input::End));
    });
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    app.in_background = arguments.iter().any(|a| a == "--background");
    let (wanted, others): (Vec<_>, Vec<_>) =
        arguments.into_iter().partition(|a| !a.starts_with("--"));
    let (addresses, paths): (Vec<_>, Vec<_>) = wanted
        .into_iter()
        .partition(|a| address::scheme(a).is_some());
    let mut props = Vec::new();
    props.extend((!paths.is_empty()).then(|| val("paths", paths.join("\n"))));
    props.extend(addresses.first().map(|url| val("url", &**url)));
    if !app.in_background {
        app.open_wanted(&props);
    }
    if others.iter().any(|a| a == "--settings") {
        app.settings.show("", &app.out);
    }
    app.finish();
    let mut looked = Instant::now();
    loop {
        let input = inputs.recv_timeout(app.rest());
        app.now = now();
        let goes_on = match input {
            Ok(Input::Commands(commands)) => app.commands(commands),
            Ok(Input::Done(done)) => {
                app.done(done);
                app.finish()
            }
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                // A page was turned, and lies there now.
                app.is_dirty = true;
                app.finish()
            }
        };
        if looked.elapsed() >= Duration::from_secs(60) {
            looked = Instant::now();
            app.fetch(false);
            app.save_books();
            // Times are relative to today.
            app.is_dirty = true;
            app.finish();
        }
        if !goes_on {
            break;
        }
    }
    app.stop_speaking();
    app.save_books();
}

#[cfg(test)]
mod tests;
