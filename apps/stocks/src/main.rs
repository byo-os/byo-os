//! What shares, funds, currencies and crypto cost, in lists that someone has made.
//!
//! Each kind has a source (`sources`), which can be exchanged. Only `web.rs` asks servers, and only after someone has
//! agreed (`sheets.rs`). `STOCKS.md` says what is sent to whom, and how their terms are met.

mod draw;
mod files;
mod item;
mod lists;
mod plot;
mod settings;
mod sheets;
mod sources;
mod store;
mod web;
mod widgets;
mod words;

use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::drags::Drags;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, shorten};
use byo_kit::props::{get, has, number};
use byo_kit::routes;
use byo_kit::settings::{Heard, Settings};
use byo_kit::{tr, trn};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use byo_kit::consent;
use files::Key;
use item::{Id, Item, Kind, Point, Quote, Range};
use lists::Lists;
use plot::Size;
use sheets::Sheet;
use sources::{Ask, Find, Found, Source, Trouble, Wanted};
use store::{Kept, Store};
use web::{About, News, Question, Web};

const APP: &str = "org.byo.Stocks";

/// What a symbol is while it is dragged to somewhere else
const TEXT: &str = "text/plain;charset=utf-8";

/// How long we wait after something went wrong, in seconds. It is twice as long each time.
const FIRST_WAIT: i64 = 60;
const LIMIT_WAIT: i64 = 3600;
const LONGEST_WAIT: i64 = 6 * 3600;

/// The chart is drawn again once its size has stayed the same for this long.
const SETTLED: Duration = Duration::from_millis(150);

/// What goes on between us and one source
#[derive(Default)]
struct Line {
    /// What the question that isn't answered yet is about, see `Ask`
    busy: Option<Vec<String>>,
    /// When it was asked the last times
    asked: VecDeque<i64>,
    /// It is only its limit that we wait for.
    is_waiting: bool,
    /// Nothing is asked before that.
    hold: i64,
    /// How often it went wrong, one after the other
    times: u32,
    trouble: Option<Trouble>,
}

/// Something that was typed to look for
struct Search {
    number: u64,
    kind: Kind,
    url: String,
    is_sent: bool,
}

/// Whether there is something that keeps us from having newer prices
#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    NotAllowed,
    NoKey,
    Trouble(Trouble),
    Good,
}

struct App {
    out: SharedOut,
    client: String,
    web: Box<dyn Web>,
    zone: TimeZone,
    /// In seconds
    now: i64,
    is_open: bool,
    pub is_full: bool,
    width: f64,
    lists: Lists,
    store: Store,
    key: Key,
    lines: HashMap<Kind, Line>,
    /// What a source couldn't answer, and until when it isn't asked for that again
    failed: HashMap<String, (i64, Trouble)>,
    /// When someone did something here, and when they wanted newer prices
    looked_at: i64,
    forced_at: i64,
    /// The one that is shown
    shown: Option<Id>,
    /// Its chart
    points: Vec<Point>,
    plot: Option<Size>,
    /// The size that it has now, if that isn't drawn yet
    resized: Option<Size>,
    /// The page for adding symbols is shown.
    is_adding: bool,
    /// The list is shown, if there isn't space for both.
    is_choosing: bool,
    /// Someone has pulled the page down, and not all answers are there yet.
    is_refreshing: bool,
    kind: Kind,
    /// What is typed to look for, and what was looked for last
    typed: String,
    looked_for: String,
    search: Option<Search>,
    searches: u64,
    /// Someone wants to look for what is typed as soon as that is allowed.
    wants_search: bool,
    found: Vec<Found>,
    /// Counts the fields, as another one is empty
    field: u64,
    note: String,
    sheet: Option<Sheet>,
    /// It isn't kept anywhere before someone saves it.
    typed_key: String,
    drags: Drags<Id>,
    /// The symbol that another one would be dropped at, and whether that is after it
    over: Option<(usize, bool)>,
    action: Option<&'static str>,
    /// What opens websites
    opener: Option<String>,
    next: u64,
    drawn: draw::Drawn,
    settings: Settings,
}

fn index_of(id: &str, start: &str) -> Option<usize> {
    let id = id.rsplit(':').next()?.strip_prefix(start)?;
    id.split('-').next()?.parse().ok()
}

impl App {
    fn new(
        out: SharedOut,
        client: String,
        web: Box<dyn Web>,
        (lists, store, key): (Lists, Store, Key),
        (zone, now): (TimeZone, i64),
    ) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["opener"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let mut settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Stocks"),
            &settings::CARDS,
        );
        settings.start(&out);
        for source in sources::all() {
            let key = settings::allowed(source.name());
            settings.offer(key, [(source.host(), tr!("Allowed"))], &out);
        }
        let shown = lists.items().first().map(Item::id);
        Self {
            out,
            client,
            web,
            zone,
            now,
            is_open: false,
            is_full: false,
            width: 0.0,
            lists,
            store,
            key,
            lines: HashMap::new(),
            failed: HashMap::new(),
            looked_at: now,
            forced_at: i64::MIN / 2,
            shown,
            points: Vec::new(),
            plot: None,
            resized: None,
            is_adding: false,
            is_choosing: false,
            is_refreshing: false,
            kind: Kind::Shares,
            typed: String::new(),
            looked_for: String::new(),
            search: None,
            searches: 0,
            wants_search: false,
            found: Vec::new(),
            field: 0,
            note: String::new(),
            sheet: None,
            typed_key: String::new(),
            drags: Drags::default(),
            over: None,
            action: None,
            opener: None,
            next: 0,
            drawn: draw::Drawn::default(),
            settings,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.look();
    }

    fn close(&mut self) {
        self.close_sheet();
        self.settings.close(&self.out);
        self.is_open = false;
        let mut drawn = std::mem::take(&mut self.drawn);
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        drawn.pictures.sweep(&self.out);
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        self.is_refreshing &= self.is_asking();
        self.points = self.chart_points();
        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut self.drawn);
        drawn.update(self, &mut page);
        page.send(&self.out);
        drawn.pictures.sweep(&self.out);
        self.drawn = drawn;
    }

    fn tell(&self, body: &str) {
        let note = [
            val("app", tr!("Stocks")),
            val("app-id", APP),
            val("summary", tr!("The action couldn’t be completed")),
            val("body", body),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "trouble", &note));
    }

    /// Say so if a file couldn't be written.
    fn saved(&mut self, result: io::Result<()>) {
        if let Err(e) = result {
            tracing::error!("can't save: {e}");
            self.tell(tr!("Your changes couldn’t be saved to the disk."));
        }
    }

    // -- What there is ----------------------------------------------------------

    /// Where the one that is shown is in the list
    fn at(&self) -> Option<usize> {
        let id = self.shown.as_ref()?;
        self.lists.items().iter().position(|i| i.is(id))
    }

    fn item(&self) -> Option<&Item> {
        self.at().map(|at| &self.lists.items()[at])
    }

    fn currency(&self) -> &str {
        // Someone can have written anything into the file, and it is a part of addresses.
        let set = self.settings.get("currency");
        let is_code = set.len() == 3 && set.chars().all(|c| c.is_ascii_lowercase());
        if is_code { set } else { "usd" }
    }

    fn quote(&self, item: &Item) -> Option<Quote> {
        sources::of(item.kind).quote(item, self.currency(), &self.store)
    }

    /// The range that was chosen, or the nearest one that there is for what is shown
    fn range(&self) -> Range {
        let range = Range::find(self.settings.get("range")).unwrap_or(Range::Month);
        match self.item() {
            Some(item) => range.within(sources::of(item.kind).ranges()),
            None => range,
        }
    }

    fn chart_points(&self) -> Vec<Point> {
        let Some(item) = self.item() else {
            return Vec::new();
        };
        let source = sources::of(item.kind);
        source.points(item, self.range(), self.currency(), &self.store)
    }

    /// When a point of the chart was
    fn moment(&self, at: i64) -> String {
        let is_day = self.item().is_none_or(|i| i.kind != Kind::Crypto);
        words::moment(at, self.range().days(), is_day, &self.zone)
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn is_allowed(&self, source: &dyn Source) -> bool {
        self.settings.get(settings::allowed(source.name())) == source.host()
    }

    fn lacks_key(&self, source: &dyn Source) -> bool {
        source.needs_key() && self.key.now.is_empty()
    }

    fn can_ask(&self, source: &dyn Source) -> bool {
        self.is_allowed(source) && !self.lacks_key(source)
    }

    /// How it is with the source of what is shown
    fn state(&self, source: &dyn Source) -> State {
        if self.lacks_key(source) {
            return State::NoKey;
        }
        if !self.is_allowed(source) {
            return State::NotAllowed;
        }
        let line = self.lines.get(&source.kind());
        if let Some(trouble) = line.and_then(|l| l.trouble) {
            return State::Trouble(trouble);
        }
        let shown = self.item().filter(|i| i.kind == source.kind());
        let asks = shown.map(|item| self.asks(source, vec![item]));
        let failed = asks.into_iter().flatten().find_map(|ask| {
            let (until, trouble) = self.failed.get(&ask.key)?;
            (*until > self.now).then_some(*trouble)
        });
        failed.map_or(State::Good, State::Trouble)
    }

    fn next_try(&self, source: &dyn Source) -> String {
        let hold = self.lines.get(&source.kind()).map_or(0, |l| l.hold);
        match hold > self.now && hold < i64::MAX {
            true => tr!(
                "Next attempt at {time}.",
                time = words::time(hold, self.now, &self.zone)
            ),
            false => String::new(),
        }
    }

    // -- Asking sources ---------------------------------------------------------

    fn asks(&self, source: &dyn Source, items: Vec<&Item>) -> Vec<Ask> {
        let shown = self.item().filter(|i| i.kind == source.kind());
        source.wants(&Wanted {
            items,
            shown: shown.map(|item| (item, self.range())),
            currency: self.currency(),
            secret: &self.key.now,
        })
    }

    /// Someone looks at this now, so it can be brought up to date.
    fn look(&mut self) {
        self.looked_at = self.now;
        self.fetch();
        self.draw();
    }

    /// Ask each source for the next thing that is missing or too old.
    fn fetch(&mut self) {
        if self.is_open {
            sources::all().for_each(|source| self.fetch_from(source));
        }
    }

    fn fetch_from(&mut self, source: &dyn Source) {
        let kind = source.kind();
        if !self.can_ask(source) {
            return;
        }
        let line = self.lines.entry(kind).or_default();
        line.is_waiting = false;
        if line.busy.is_some() || self.now < line.hold {
            return;
        }
        let search = self.search.as_ref();
        let search = search.filter(|s| s.kind == kind && !s.is_sent);
        let (question, about) = if let Some(search) = search {
            let question = Question {
                kind,
                about: About::Search(search.number),
                url: search.url.clone(),
                since: String::new(),
            };
            (question, Vec::new())
        } else {
            let Some(ask) = self.next_ask(source) else {
                return;
            };
            let kept = self.store.get(&ask.key);
            let question = Question {
                kind,
                since: kept.map_or(String::new(), |k| k.since.clone()),
                about: About::Data(ask.key),
                url: ask.url,
            };
            (question, ask.about)
        };
        let pace = source.pace();
        let now = self.now;
        let line = self.lines.entry(kind).or_default();
        line.asked.retain(|at| now - at < pace.within);
        if line.asked.len() >= pace.most {
            line.is_waiting = true;
            return;
        }
        line.asked.push_back(now);
        line.busy = Some(about);
        if let (About::Search(_), Some(search)) = (&question.about, &mut self.search) {
            search.is_sent = true;
        }
        self.web.ask(question);
    }

    fn next_ask(&self, source: &dyn Source) -> Option<Ask> {
        let items = self.lists.items().iter();
        let items = items.filter(|i| i.kind == source.kind()).collect();
        let mut asks = self.asks(source, items).into_iter();
        asks.find(|ask| self.is_due(source, ask))
    }

    fn is_due(&self, source: &dyn Source, ask: &Ask) -> bool {
        let failed = self.failed.get(&ask.key);
        if failed.is_some_and(|(until, _)| *until > self.now) {
            return false;
        }
        let Some(kept) = self.store.get(&ask.key) else {
            return true;
        };
        if ask.about.iter().any(|a| !kept.about.contains(a)) {
            return true;
        }
        // Some don't want to be asked by the clock.
        let at = if source.polls() {
            self.now
        } else {
            self.looked_at
        };
        let is_wanted = |least: i64| self.forced_at - kept.checked >= least;
        ask.every.is_due(kept.checked, at) || ask.least.is_some_and(is_wanted)
    }

    fn answer(&mut self, answer: web::Answer) {
        let now = self.now;
        let line = self.lines.entry(answer.kind).or_default();
        let about = line.busy.take().unwrap_or_default();
        if let About::Search(number) = answer.about {
            self.search_answer(number, answer.result, answer.kind, answer.wait);
        } else if let About::Data(key) = answer.about {
            match answer.result {
                Ok(news) => {
                    line.times = 0;
                    line.trouble = None;
                    match news {
                        News::Data(data, since) => {
                            let kept = Kept {
                                since,
                                about,
                                ..Kept::new(data, now)
                            };
                            self.store.put(&key, kept);
                        }
                        _ => self.store.is_same(&key, now),
                    }
                    self.failed.remove(&key);
                }
                // This is only about one of them.
                Err(trouble @ (Trouble::Unknown | Trouble::Broken)) => {
                    self.failed.insert(key, (now + LIMIT_WAIT, trouble));
                }
                Err(trouble) => self.hold(answer.kind, trouble, answer.wait),
            }
        }
        self.fetch();
        self.draw();
    }

    /// Leave a source alone for a while.
    fn hold(&mut self, kind: Kind, trouble: Trouble, wait: Option<i64>) {
        let line = self.lines.entry(kind).or_default();
        let first = match trouble {
            Trouble::Limit | Trouble::Refused => LIMIT_WAIT,
            _ => FIRST_WAIT,
        };
        let usual = (first << line.times.min(10)).min(LONGEST_WAIT);
        line.hold = match trouble {
            // It would say the same again.
            Trouble::Key => i64::MAX,
            _ => self.now + usual.max(wait.unwrap_or(0)),
        };
        line.times += 1;
        line.trouble = Some(trouble);
    }

    /// Whether a source is asked for something, or will be in a moment
    fn is_asking(&self) -> bool {
        let is_busy = |l: &Line| l.busy.is_some() || l.is_waiting;
        self.lines.values().any(is_busy)
    }

    fn refresh(&mut self) {
        self.forced_at = self.now;
        self.failed.clear();
        for line in self.lines.values_mut() {
            // Someone may have connected the computer now.
            if line.trouble == Some(Trouble::Offline) {
                line.hold = 0;
            }
        }
        self.looked_at = self.now;
        self.fetch();
        self.note = match self.is_asking() {
            true => String::new(),
            false => tr!("Prices are up to date.").into(),
        };
        self.draw();
    }

    // -- Looking for symbols ----------------------------------------------------

    fn find(&mut self) {
        let text = self.typed.trim().to_owned();
        let source = sources::of(self.kind);
        if text.is_empty() || self.sheet.is_some() || self.lacks_key(source) {
            return;
        }
        self.note.clear();
        self.found.clear();
        let url = match source.find(&text, self.currency(), &self.key.now) {
            Find::Here(found) => {
                self.search = None;
                self.looked_for = text;
                self.found = found;
                self.note_nothing();
                return self.draw();
            }
            Find::Online(url) => url,
        };
        if !self.is_allowed(source) {
            self.wants_search = true;
            return self.ask_consent(self.kind);
        }
        self.looked_for = text;
        let line = self.lines.entry(self.kind).or_default();
        if self.now < line.hold
            && let Some(trouble) = line.trouble.filter(|t| *t != Trouble::Offline)
        {
            let trouble = words::trouble(trouble, source.label());
            let note = format!("{trouble} {}", self.next_try(source));
            note.trim_end().clone_into(&mut self.note);
            return self.draw();
        }
        line.hold = 0;
        self.searches += 1;
        self.search = Some(Search {
            number: self.searches,
            kind: self.kind,
            url,
            is_sent: false,
        });
        self.note = tr!("Searching…").into();
        self.fetch();
        self.draw();
    }

    fn note_nothing(&mut self) {
        self.note = match self.found.is_empty() {
            true => tr!("No results for “{text}”", text = self.looked_for),
            false => String::new(),
        };
    }

    fn search_answer(
        &mut self,
        number: u64,
        result: Result<News, Trouble>,
        kind: Kind,
        wait: Option<i64>,
    ) {
        let is_wanted = self.search.as_ref().is_some_and(|s| s.number == number);
        if is_wanted {
            self.search = None;
        }
        if result.is_ok() {
            let line = self.lines.entry(kind).or_default();
            (line.times, line.trouble) = (0, None);
        }
        match result {
            Ok(News::Found(found)) if is_wanted => {
                self.found = found;
                self.note_nothing();
            }
            Ok(_) => {}
            Err(trouble) => {
                if is_wanted {
                    self.note = words::trouble(trouble, sources::of(kind).label());
                }
                if !matches!(trouble, Trouble::Unknown | Trouble::Broken) {
                    self.hold(kind, trouble, wait);
                }
            }
        }
    }

    fn leave_adding(&mut self) {
        self.is_adding = false;
        self.clear_search();
    }

    fn clear_search(&mut self) {
        self.found.clear();
        self.note.clear();
        self.typed.clear();
        self.looked_for.clear();
        self.search = None;
        self.wants_search = false;
        self.field += 1;
    }

    fn start_adding(&mut self, seat: &str) {
        self.leave_adding();
        self.is_adding = true;
        self.is_choosing = false;
        self.draw();
        self.focus(seat);
    }

    fn choose_kind(&mut self, kind: Kind, seat: &str) {
        let typed = std::mem::take(&mut self.typed);
        if self.kind != kind {
            self.kind = kind;
            self.clear_search();
        } else {
            self.typed = typed;
        }
        self.draw();
        self.focus(seat);
    }

    fn add(&mut self, at: usize) -> bool {
        let Some(found) = self.found.get(at).cloned() else {
            return false;
        };
        let kind = found.item.kind;
        self.shown = Some(found.item.id());
        // There can be more to add, so the page stays.
        self.is_adding = true;
        let result = self.lists.add(found.item);
        self.saved(result);
        self.look();
        // Only once, or it would be a nuisance for whoever doesn't want it.
        let count = self.lists.items().iter().filter(|i| i.kind == kind).count();
        if count == 1 && !self.is_allowed(sources::of(kind)) {
            self.ask_consent(kind);
        }
        true
    }

    // -- Asking people ----------------------------------------------------------

    fn close_sheet(&mut self) {
        self.typed_key.clear();
        if let Some(sheet) = self.sheet.take() {
            self.page(|page| page.remove("app-window", sheet.window()));
        }
    }

    fn open_sheet(&mut self, sheet: Sheet, seat: &str) {
        self.close_sheet();
        self.page(|page| sheet.open(page, seat));
        self.sheet = Some(sheet);
    }

    fn ask_consent(&mut self, kind: Kind) {
        let sheet = Sheet::Consent {
            kind,
            shows_more: false,
        };
        self.open_sheet(sheet, "");
    }

    fn agree(&mut self) {
        match self.sheet.clone() {
            Some(Sheet::Consent { kind, .. }) => {
                self.close_sheet();
                let source = sources::of(kind);
                let key = settings::allowed(source.name());
                self.settings.set(key, source.host(), &self.out);
                if std::mem::take(&mut self.wants_search) {
                    self.find();
                }
                self.look();
            }
            Some(Sheet::Key { has_one, .. }) => {
                let key = self.typed_key.trim().to_owned();
                if files::is_key(&key) {
                    return self.set_key(&key);
                }
                let note = tr!("Enter the letters and digits of the key you received.");
                let sheet = Sheet::Key { has_one, note };
                self.page(|page| sheet.draw(page));
                self.sheet = Some(sheet);
            }
            None => {}
        }
    }

    fn set_key(&mut self, key: &str) {
        self.close_sheet();
        let result = self.key.set(key);
        self.saved(result);
        self.lines.remove(&Kind::Shares);
        self.failed.clear();
        self.look();
        let has_shares = self.lists.items().iter().any(|i| i.kind == Kind::Shares);
        if !key.is_empty() && has_shares && !self.is_allowed(sources::of(Kind::Shares)) {
            self.ask_consent(Kind::Shares);
        }
    }

    fn refuse(&mut self) {
        if std::mem::take(&mut self.wants_search) {
            self.typed.trim().clone_into(&mut self.looked_for);
            self.note = tr!("Nothing was sent.").into();
        }
        self.close_sheet();
        self.draw();
    }

    fn sheet_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        match (id, kind) {
            (sheets::YES, "press") => self.agree(),
            (sheets::NO, "press") | (sheets::SHEET, "close") => self.refuse(),
            (sheets::GET, "press") => self.open(sheets::KEYS),
            (sheets::REMOVE, "press") => self.set_key(""),
            (sheets::FIELD, "input" | "change") => {
                get(props, "value")
                    .unwrap_or_default()
                    .clone_into(&mut self.typed_key);
                if kind == "change" && has(props, "entered") {
                    self.agree();
                }
            }
            (sheets::BODY, "keydown") if get(props, "key") == Some("Escape") => self.refuse(),
            (sheets::SHEET | consent::SHEET, "configure") => self.configure(id, props),
            _ => match consent::answer(kind, id, props) {
                Some(consent::Answer::Yes) => self.agree(),
                Some(consent::Answer::No) => self.refuse(),
                Some(consent::Answer::More) => self.toggle_details(),
                None => return false,
            },
        }
        true
    }

    fn toggle_details(&mut self) {
        if let Some(Sheet::Consent { shows_more, .. }) = &mut self.sheet {
            *shows_more = !*shows_more;
        }
        if let Some(sheet) = &self.sheet {
            self.page(|page| sheet.draw(page));
        }
    }

    fn configure(&self, window: &str, props: &[Prop]) {
        self.page(|page| page.resize(window, props));
    }

    // -- Lists ------------------------------------------------------------------

    fn route(&self) -> String {
        let shown = self.shown.iter();
        routes::of(shown.flat_map(|(kind, symbol)| ["symbols", kind.name(), symbol]))
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let id = match parts.as_slice() {
            [] => self.lists.items().first().map(Item::id),
            ["symbols", kind, symbol] => {
                let id = Kind::find(kind).map(|kind| (kind, (*symbol).to_owned()));
                id.filter(|id| self.lists.has(id))
            }
            _ => None,
        };
        let is_there = id.is_some();
        id.into_iter().for_each(|id| self.go(id));
        is_there || parts.is_empty()
    }

    fn go(&mut self, id: Id) {
        self.leave_adding();
        self.is_choosing = false;
        self.shown = Some(id);
        self.look();
    }

    /// The list isn't what it was. Show the one that takes the place of one that is gone.
    fn lists_changed(&mut self, old: Option<usize>, result: io::Result<()>) {
        self.saved(result);
        if self.at().is_none() {
            let items = self.lists.items();
            let next = old.unwrap_or(0).min(items.len().saturating_sub(1));
            self.shown = items.get(next).map(Item::id);
        }
        self.over = None;
        self.look();
    }

    fn arrange(&mut self, from: usize, to: usize) {
        let result = self.lists.arrange(from, to);
        self.lists_changed(None, result);
    }

    fn ask_name(&self, id: &str, title: &str, value: &str, yes: &str) {
        self.page(|page| {
            Alert::new(title)
                .field(value, tr!("Name"))
                .button("ok", yes)
                .cancel()
                .parent("w")
                .put(id, page);
        });
    }

    fn delete_list(&mut self) {
        let list = self.lists.shown();
        if list.items.is_empty() {
            let result = self.lists.delete_list();
            return self.lists_changed(None, result);
        }
        let title = tr!("Delete “{name}”?", name = shorten(list.title(), 60));
        let text = trn!(
            "This list has {count} symbol.",
            "This list has {count} symbols.",
            list.items.len()
        );
        self.page(|page| {
            Alert::new(&title)
                .text(&text)
                .danger("delete", tr!("Delete"))
                .cancel()
                .parent("w")
                .put("alert-delete", page);
        });
    }

    fn alert_answer(&mut self, id: &str, props: &[Prop]) {
        self.page(|page| page.remove("alert", id));
        let answer = Answer::of(props);
        let name = answer.text.trim();
        let result = match (id, answer.button) {
            ("alert-new", "ok") if !name.is_empty() => self.lists.new_list(name),
            ("alert-rename", "ok") if !name.is_empty() => self.lists.rename(name),
            ("alert-delete", "delete") => self.lists.delete_list(),
            _ => return,
        };
        self.leave_adding();
        self.lists_changed(None, result);
    }

    /// Say again what is selected, as the list has something else now.
    fn reselect(&self) {
        let at = self.at().filter(|_| !self.is_adding);
        let selected = [val("selected", at.map_or(String::new(), |i| i.to_string()))];
        self.page(|page| page.message("select", "items", &selected));
    }

    // -- Dragging ---------------------------------------------------------------

    fn start_drag(&mut self, at: usize, seat: &str) {
        let Some(item) = self.lists.items().get(at).cloned() else {
            return;
        };
        self.next += 1;
        let id = format!("drag{}", self.next);
        self.page(|page| draw::dragged(&id, &item, seat, page));
        self.drags.add(id, item.id());
    }

    /// Where the symbol that is dragged is, if it is one of this list
    fn own_drag(&self, props: &[Prop]) -> Option<usize> {
        let id = self.drags.get(get(props, "drag")?, &self.client)?;
        self.lists.items().iter().position(|i| i.is(id))
    }

    fn over(&self, id: &str, props: &[Prop]) -> Option<(usize, bool)> {
        self.own_drag(props)?;
        let at = index_of(id, "item-").filter(|at| *at < self.lists.items().len())?;
        let side = |name| number(props, name).unwrap_or(0.0);
        Some((at, side("y") > side("height") / 2.0))
    }

    fn dragged_over(&mut self, id: &str, props: &[Prop]) -> bool {
        let over = self.over(id, props);
        self.action = over.map(|_| "move");
        if self.over != over {
            self.over = over;
            self.draw();
        }
        over.is_some()
    }

    fn drop(&mut self, id: &str, props: &[Prop]) {
        let (over, from) = (self.over(id, props), self.own_drag(props));
        self.over = None;
        self.end_drag(get(props, "drag").unwrap_or_default());
        if let (Some((at, is_after)), Some(from)) = (over, from) {
            // Without the one that is dragged, those after it are one further up.
            let to = at + usize::from(is_after);
            self.arrange(from, if to > from { to - 1 } else { to });
        }
        self.draw();
    }

    fn end_drag(&mut self, id: &str) {
        if let Some((id, _)) = self.drags.remove(id, &self.client) {
            self.page(|page| page.remove("drag", &id));
        }
    }

    /// The symbol, for other programs
    fn give(&self, target: &str, props: &[Prop]) -> Vec<Prop> {
        let own = self.drags.get(target, &self.client);
        let item = own.and_then(|id| self.lists.items().iter().find(|i| i.is(id)));
        let Some(item) = item else {
            return vec![val("error", "failed")];
        };
        byo_kit::copied::give(&item.short, props)
    }

    // -- The chart --------------------------------------------------------------

    fn resize_plot(&mut self, props: &[Prop]) {
        let side = |name| number(props, name).unwrap_or(0.0);
        let size = Size {
            width: side("width"),
            height: side("height"),
            scale: number(props, "scale").unwrap_or(2.0),
        };
        if self.plot.is_none() {
            self.plot = Some(size);
            self.draw();
        } else if self.plot != Some(size) {
            // While someone drags the edge of the window, there would be many.
            self.resized = Some(size);
        }
    }

    /// Nothing has happened for a moment.
    fn settle(&mut self) {
        if let Some(size) = self.resized.take() {
            self.plot = Some(size);
            self.draw();
        }
    }

    /// Say what the price was at the pointer, or nothing special if it is `None`.
    fn point_at(&self, x: Option<f64>) {
        let size = self.resized.or(self.plot);
        let place = x.zip(size.filter(|s| s.width > 0.0));
        let place = place.filter(|_| self.points.len() > 1);
        let quote = self.item().and_then(|i| self.quote(i));
        let Some(((x, size), quote)) = place.zip(quote) else {
            let text = draw::chart_text(self);
            return self.page(|page| {
                page.patch("text", "chart-at", &[val("content", text)]);
                page.patch("view", "plot-line", &[flag("hidden")]);
            });
        };
        let at = plot::nearest(self.points.len(), x / size.width);
        let point = self.points[at];
        let price = quote.unit.show(point.value);
        let text = format!("{price}, {}", self.moment(point.at));
        let left = 100.0 * at as f64 / (self.points.len() - 1) as f64;
        self.page(|page| {
            page.patch("text", "chart-at", &[val("content", text)]);
            let line = [val("left", format!("{left:.2}%")), Prop::remove("hidden")];
            page.patch("view", "plot-line", &line);
        });
    }

    // -- What people do ---------------------------------------------------------

    /// Something from a menu, the toolbar or a key. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !draw::can(self, name) {
            return false;
        }
        if let Some(at) = index_of(name, "list-") {
            let result = self.lists.go(at);
            self.leave_adding();
            self.lists_changed(None, result);
            return true;
        }
        let at = self.at();
        match name {
            "add" => self.start_adding(seat),
            "find" => self.find(),
            "allow" => {
                if let Some(kind) = self.item().map(|i| i.kind) {
                    self.ask_consent(kind);
                }
            }
            "key" => {
                let has_one = !self.key.now.is_empty();
                self.open_sheet(Sheet::Key { has_one, note: "" }, seat);
            }
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.close(),
            "undo" | "redo" => {
                let result = self.lists.back(name == "undo");
                self.lists_changed(at, result);
            }
            "delete" => {
                let Some(id) = self.shown.clone() else {
                    return false;
                };
                let result = self.lists.remove(&id);
                self.lists_changed(at, result);
            }
            "refresh" | "refresh-now" => self.refresh(),
            "new-list" => self.ask_name("alert-new", tr!("New list"), "", tr!("Create")),
            "rename" => {
                let name = self.lists.shown().title().to_owned();
                self.ask_name("alert-rename", tr!("Rename list"), &name, tr!("Rename"));
            }
            "delete-list" => self.delete_list(),
            "up" | "down" => {
                let Some(at) = at else { return false };
                self.arrange(at, if name == "up" { at - 1 } else { at + 1 });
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

    fn open(&mut self, address: &str) {
        if let Some(opener) = self.opener.clone() {
            self.next += 1;
            let seq = self.next;
            let props = [val("url", address)];
            self.out
                .batch(|em| em.request("open", seq, &opener, &props));
        }
    }

    fn setting_changed(&mut self, key: &str) {
        match key {
            "gains" => self.draw(),
            // The pairs that were found are about the old one.
            "currency" if self.kind == Kind::Currencies => {
                self.found.clear();
                self.look();
            }
            _ => self.look(),
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                self.setting_changed(key);
                return true;
            }
        }
        if id == sheets::SHEET || id.starts_with("ask-") || id.starts_with(consent::SHEET) {
            return self.sheet_event(kind, id, props);
        }
        match (id, kind) {
            ("main", "activate" | "open") => self.show(),
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.show();
                return self.act("settings", seat);
            }
            ("main", "quit") | ("w", "close") => self.close(),
            ("trouble", "close") => self.page(|page| page.remove("notification", "trouble")),
            ("w", "configure") => {
                byo_kit::device::configured("w", props);
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.configure("w", props);
            }
            ("w", "activate") => {
                self.focus(seat);
                self.look();
            }
            ("body", "keydown") => return self.key(props, seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("nav", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("nav", "back") => {
                self.is_choosing = true;
                self.draw();
            }
            ("sheet-scroll", "refresh") => {
                // Drawing takes it back if there is nothing to wait for.
                self.is_refreshing = true;
                if !self.act("refresh", seat) {
                    self.draw();
                }
            }
            ("items", "select") => {
                let at = get(props, "selected").and_then(|s| s.parse().ok());
                let item = at.and_then(|at: usize| self.lists.items().get(at));
                match item.map(Item::id) {
                    Some(id) => self.go(id),
                    None => self.reselect(),
                }
            }
            ("items", "dragstart") => {
                let at = get(props, "index").and_then(|i| i.parse().ok());
                self.start_drag(at.unwrap_or(usize::MAX), seat);
            }
            ("list", "change") => return self.act(&format!("list-{value}"), seat),
            ("range", "change") => {
                if let Some(range) = Range::find(value) {
                    self.settings.set("range", range.name(), &self.out);
                    self.look();
                }
            }
            ("kind", "change") => {
                if let Some(kind) = Kind::find(value) {
                    self.choose_kind(kind, seat);
                }
            }
            ("plot", "resize") => self.resize_plot(props),
            ("plot", "pointermove") => self.point_at(number(props, "x")),
            ("plot", "pointerleave") => self.point_at(None),
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            (_, "press" | "close") if id.starts_with("alert-") => self.alert_answer(id, props),
            (_, "dragend") if self.drags.get(id, &self.client).is_some() => {
                // Whoever has taken it says so later.
                if get(props, "action").is_none_or(str::is_empty) {
                    self.end_drag(id);
                }
            }
            (_, "dragover") => return self.dragged_over(id, props),
            (_, "dragleave") => {
                self.over = None;
                self.draw();
            }
            (_, "drop") => self.drop(id, props),
            (_, "pointerdown") => return self.menu_for(id, props),
            _ if id.starts_with("find-") => return self.typed(kind, id, value, props),
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("link", "credit")), "press") => {
                    if let Some(kind) = self.item().map(|i| i.kind) {
                        self.open(sources::of(kind).credit()[1]);
                    }
                }
                (Some(("found", at)), "press") => {
                    return at.parse().is_ok_and(|at| self.add(at));
                }
                _ => return false,
            },
        }
        true
    }

    fn typed(&mut self, kind: &str, id: &str, value: &str, props: &[Prop]) -> bool {
        if index_of(id, "find-") != usize::try_from(self.field).ok() {
            return false;
        }
        value.clone_into(&mut self.typed);
        let is_entered = kind == "change" && has(props, "entered");
        // These are only looked for here.
        let is_local = kind == "input" && self.kind == Kind::Currencies;
        if self.typed.trim().is_empty() {
            self.found.clear();
            self.note.clear();
            self.draw();
        } else if is_entered || is_local {
            self.find();
        }
        true
    }

    fn focus(&self, seat: &str) {
        let field = format!("find-{}", self.field);
        let is_adding = self.is_adding || self.item().is_none();
        let target = match is_adding {
            true if self.lacks_key(sources::of(self.kind)) => "body",
            // On a phone, that would bring up the keyboard before someone has read what this is.
            true if byo_kit::device::is_phone("w") && !self.is_adding => "body",
            true => &*field,
            false => "items",
        };
        self.page(|page| page.focus(target, seat));
    }

    fn menu_for(&mut self, id: &str, props: &[Prop]) -> bool {
        if get(props, "button") != Some("2") {
            return false;
        }
        let item = index_of(id, "item-").and_then(|at| self.lists.items().get(at));
        let Some(id) = item.map(Item::id) else {
            return false;
        };
        // The menu is about the one that is shown.
        let was_choosing = self.is_choosing;
        self.go(id);
        self.is_choosing = was_choosing;
        self.draw();
        self.page(|page| draw::symbol_menu(self, props, page));
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let target = get(props, "target").unwrap_or_default();
        let target = target.rsplit(':').next().unwrap_or_default();
        let is_finding = target.starts_with("find-");
        let key = get(props, "key").unwrap_or_default();
        let found = byo_kit::menus::pressed(&draw::MENUS, props);
        if let Some(name) = found {
            // In a field, these are about its text.
            let is_about_text = is_finding && matches!(name, "delete" | "undo" | "redo");
            return !is_about_text && self.act(name, seat);
        }
        match key {
            "Delete" | "Backspace" if !is_finding => return self.act("delete", seat),
            // Fields only say that something was entered if it is another text than before.
            "Enter" if is_finding && self.typed.trim() == self.looked_for => self.find(),
            "Escape" if self.is_adding && !self.lists.items().is_empty() => {
                self.leave_adding();
                self.draw();
                self.focus(seat);
            }
            "Escape" if self.is_narrow() && !self.is_choosing => {
                self.is_choosing = true;
                self.draw();
            }
            _ => return false,
        }
        true
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map_or("", |t| t.as_ref());
                let answer = match kind.as_str() {
                    "paste" => self.give(target, &props),
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Message { kind, target, .. } if kind.as_str() == "dropped" => {
                self.end_drag(&target);
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", handled.to_string())];
                answer.extend(self.action.take().map(|a| val("action", a)));
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return self.is_open;
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        if byo_kit::formats::is_new(&commands) {
            self.draw();
        }
        commands.into_iter().all(|c| self.command(c))
    }

    /// How long to wait if nothing happens
    fn patience(&self) -> Duration {
        if self.resized.is_some() {
            return SETTLED;
        }
        let is_waiting = self.lines.values().any(|l| l.is_waiting);
        Duration::from_secs(if is_waiting { 1 } else { 60 })
    }
}

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    Answer(web::Answer),
    End,
}

fn now() -> i64 {
    Timestamp::now().as_second()
}

/// With the files of the user
fn app(out: SharedOut, client: String, web: Box<dyn Web>) -> App {
    let data = files::data();
    let kept = (
        Lists::load(data.join("lists.json")),
        Store::open(files::cache()),
        Key::load(data.join("alpha-vantage.key")),
    );
    App::new(out, client, web, kept, (TimeZone::system(), now()))
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    if std::env::args().nth(1).is_some_and(|a| a == "--widgets") {
        std::process::exit(widgets::run(byo::pipes::Io::of_process("stocks")));
    }
    let (sender, inputs) = mpsc::channel();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "stocks".into());
    let answers = sender.clone();
    let web = web::Curl(move |answer| drop(answers.send(Input::Answer(answer))));
    let mut app = app(SharedOut::new(io::stdout()), client, Box::new(web));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        drop(sender.send(Input::End));
    });
    app.show();
    if std::env::args().any(|a| a == "--settings") {
        app.act("settings", "");
    }
    loop {
        let input = inputs.recv_timeout(app.patience());
        app.now = now();
        match input {
            Ok(Input::Commands(commands)) => {
                if !app.commands(commands) {
                    break;
                }
            }
            Ok(Input::Answer(answer)) => app.answer(answer),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) if app.resized.is_some() => app.settle(),
            Err(RecvTimeoutError::Timeout) => {
                app.fetch();
                app.draw();
            }
        }
    }
}

#[cfg(test)]
mod tests;
