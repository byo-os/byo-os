//! Downloads and shares files over BitTorrent. Transmission does that, as a program of its own that only this app
//! talks to. See `TORRENTS.md`.

mod bencode;
mod draw;
mod engine;
mod model;
mod names;
mod options;
mod rpc;
mod settings;
mod source;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::mime;
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::component::{self, Installer};
use byo_kit::copied::Copied;
use byo_kit::find::simplify;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::task::Task;
use byo_kit::{context, folders, routes, share, uri};
use byo_kit::{tr, trn};

use crate::engine::{Place, Said, Wish};
use crate::model::{Details, Filter, State, Torrent};
use crate::options::Options;
use crate::source::New;

const APP: &str = "org.byo.Torrents";
const LIST: &str = "text/uri-list";

/// Without anyone who has the settings, there are the usual ones.
const UNKNOWN: Duration = Duration::from_secs(2);

/// Transmission may take some time to end, but not forever.
const ENDING: Duration = Duration::from_secs(12);

/// More at once can only be a mistake, or someone who wants to annoy.
const MOST_ASKS: usize = 50;

/// The panel has space for so many.
const MOST_TASKS: usize = 20;

enum Input {
    Commands(Vec<Command>),
    Said(Said),
    /// About installing Transmission
    Component(component::News),
    /// The orchestrator has gone.
    Gone,
}

#[derive(Debug, Clone, PartialEq)]
enum Engine {
    Starting,
    Missing,
    Failed(String),
    Runs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    General,
    Files,
    Peers,
    Trackers,
}

/// A torrent that someone has opened. Nothing is downloaded before they have said yes, as websites can open links
/// as well.
struct Ask {
    new: New,
    folder: PathBuf,
    unwanted: HashSet<usize>,
    starts: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Sheet {
    /// About the first of `asks`
    Ask,
    Link,
    /// The torrent with this hash
    Remove(String),
}

type StartEngine = Box<dyn FnOnce(Options)>;

struct App {
    out: SharedOut,
    wishes: Sender<Wish>,
    /// Until it was started, for which the settings are needed
    start: Option<StartEngine>,
    began: Instant,
    told: HashSet<String>,
    engine: Engine,
    installer: Installer,
    settings: Settings,
    /// What they mean
    options: Options,
    is_open: bool,
    is_ending: bool,
    has_ended: bool,
    /// So many were added that aren't in the list yet.
    adding: usize,
    width: f64,
    torrents: Vec<Torrent>,
    /// It is known which there are.
    is_known: bool,
    filter: Filter,
    text: String,
    chosen: Option<String>,
    details: Option<Details>,
    tab: Tab,
    /// What can be seen of each list
    ranges: HashMap<&'static str, (usize, usize)>,
    asks: VecDeque<Ask>,
    sheet: Option<Sheet>,
    /// What went wrong last
    problem: String,
    tasks: BTreeMap<String, Task>,
    /// Those that were complete, or not, when they were last heard of
    done: HashMap<String, bool>,
    notes: HashSet<String>,
    copied: Copied,
    opener: Option<String>,
    dropping: HashMap<u64, String>,
    next: u64,
    drawn: Drawn,
}

/// What is in each place of the window
#[derive(Default)]
struct Drawn {
    /// Props of what is there all the time
    fixed: HashMap<&'static str, Vec<Prop>>,
    bar: Parts,
    side: Parts,
    items: Parts,
    stage: Parts,
    empty: Parts,
    rows: Parts,
    /// Which list `rows` are in
    rows_of: &'static str,
    sheet: Parts,
    ask_rows: Parts,
    menus: Parts,
}

fn has_files(props: &[Prop]) -> bool {
    let types = get(props, "types").unwrap_or_default();
    types.split(',').any(|t| mime::is_same(t.trim(), LIST))
}

fn index(text: &str) -> Option<usize> {
    text.trim().parse().ok()
}

impl App {
    fn new(out: SharedOut, wishes: Sender<Wish>, start: StartEngine) -> Self {
        out.batch(|em| {
            em.observe_many(&["opener"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            options::DOMAIN,
            APP,
            byo_kit::tr_later!("Torrents"),
            &settings::CARDS,
        );
        byo_kit::formats::observe(&out);
        settings.start(&out);
        let mut installer = Installer::new(&engine::COMPONENT, APP);
        installer.can_copy = true;
        Self {
            out,
            wishes,
            start: Some(start),
            began: Instant::now(),
            told: HashSet::new(),
            engine: Engine::Starting,
            installer,
            settings,
            options: Options::default(),
            is_open: false,
            is_ending: false,
            has_ended: false,
            adding: 0,
            width: 0.0,
            torrents: Vec::new(),
            is_known: false,
            filter: Filter::All,
            text: String::new(),
            chosen: None,
            details: None,
            tab: Tab::General,
            ranges: HashMap::new(),
            asks: VecDeque::new(),
            sheet: None,
            problem: String::new(),
            tasks: BTreeMap::new(),
            done: HashMap::new(),
            notes: HashSet::new(),
            copied: Copied::default(),
            opener: None,
            dropping: HashMap::new(),
            next: 0,
            drawn: Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn wish(&self, wish: Wish) {
        if self.wishes.send(wish).is_err() {
            tracing::error!("the thread for Transmission has ended");
        }
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop]) -> u64 {
        self.next += 1;
        self.out
            .batch(|em| em.request(kind, self.next, target, props));
        self.next
    }

    /// Start Transmission once it is known how.
    fn wait(&mut self, now: Instant) -> Duration {
        let is_time = self.told.len() == options::KEYS.len() || now >= self.began + UNKNOWN;
        if is_time && let Some(start) = self.start.take() {
            start(self.options.clone());
        }
        match self.start {
            Some(_) => (self.began + UNKNOWN).saturating_duration_since(now),
            None => Duration::from_secs(3600),
        }
    }

    // -- The window -----------------------------------------------------------

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.drawn = Drawn::default();
        self.page(draw::window);
        self.wish(Wish::Look(self.chosen.clone()));
        self.draw();
        self.show_next_ask();
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    /// Downloads go on without the window.
    fn close(&mut self) {
        if !self.is_open {
            return;
        }
        self.asks.clear();
        self.close_sheet();
        self.settings.close(&self.out);
        self.is_open = false;
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        self.wish(Wish::Look(None));
        self.end_if_idle();
    }

    fn end_if_idle(&mut self) {
        let is_loading = self.torrents.iter().any(Torrent::is_loading);
        let is_adding = self.adding > 0 && matches!(self.engine, Engine::Starting | Engine::Runs);
        // Those that were paused in the panel can go on there.
        let is_shown = !self.tasks.is_empty();
        let is_busy = is_loading
            || is_shown
            || is_adding
            || self.installer.is_running()
            || !self.notes.is_empty();
        if !self.is_open && !is_busy {
            self.end();
        }
    }

    /// Transmission has to save how far it is first.
    fn end(&mut self) {
        if !std::mem::replace(&mut self.is_ending, true) {
            // If it never was started, nobody answers.
            match self.start.take() {
                Some(_) => self.has_ended = true,
                None => self.wish(Wish::End),
            }
        }
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn range(&self, list: &str, count: usize) -> std::ops::Range<usize> {
        let (first, last) = self.ranges.get(list).copied().unwrap_or_default();
        first.min(count)..last.min(count)
    }

    fn torrent(&self) -> Option<&Torrent> {
        self.find(self.chosen.as_deref()?)
    }

    fn find(&self, hash: &str) -> Option<&Torrent> {
        self.torrents.iter().find(|t| t.hash == hash)
    }

    /// What fits the filter and the search
    fn shown(&self) -> Vec<&Torrent> {
        let text = simplify(&self.text);
        let words: Vec<_> = text.split_whitespace().collect();
        let is_it = |t: &&Torrent| {
            let name = simplify(&t.name);
            self.filter.fits(t) && words.iter().all(|w| name.contains(w))
        };
        self.torrents.iter().filter(is_it).collect()
    }

    fn route(&self) -> String {
        let parts = self.chosen.iter().flat_map(|hash| ["torrents", hash]);
        routes::of(parts)
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let hash = match parts.as_slice() {
            [] => None,
            ["torrents", hash] if self.torrents.iter().any(|t| t.hash == *hash) => {
                Some((*hash).to_owned())
            }
            _ => return false,
        };
        self.choose(hash);
        true
    }

    fn choose(&mut self, hash: Option<String>) {
        if self.chosen != hash {
            self.details = None;
            self.chosen.clone_from(&hash);
            self.wish(Wish::Look(hash));
        }
        self.draw();
    }

    fn complain(&mut self, problem: String) {
        self.problem = problem;
        self.draw();
    }

    // -- What Transmission says -----------------------------------------------

    fn start_again(&mut self) {
        self.engine = Engine::Starting;
        self.wish(Wish::Again);
    }

    /// What is said while Transmission is being installed
    fn heard(&mut self, news: component::News) {
        match self.installer.hear(news, &self.out) {
            component::Heard::Nothing => return,
            component::Heard::Changed => {}
            component::Heard::Installed => self.start_again(),
        }
        self.draw();
        // The window may have been closed in the meantime.
        self.end_if_idle();
    }

    fn said(&mut self, said: Said) {
        match said {
            Said::Missing => self.engine = Engine::Missing,
            Said::Failed(why) => {
                self.engine = Engine::Failed(why);
                self.torrents.clear();
                self.update_tasks();
            }
            Said::Started => {
                self.engine = Engine::Runs;
                self.wish(Wish::Look(self.chosen.clone()));
            }
            Said::List(all) => {
                self.torrents = all;
                self.is_known = true;
                if self.torrent().is_none() {
                    self.chosen = None;
                    self.details = None;
                }
                self.notice_done();
                self.update_tasks();
                self.end_if_idle();
            }
            Said::Details(details) => {
                if self.chosen.as_ref() == Some(&details.hash) {
                    self.details = Some(*details);
                }
            }
            Said::Added { hash, name, is_new } => {
                self.adding = self.adding.saturating_sub(1);
                if !is_new {
                    self.problem = tr!(
                        "“{name}” is already in the list.",
                        name = names::shown(&name)
                    );
                }
                self.filter = Filter::All;
                self.text.clear();
                if self.is_open && !self.is_narrow() {
                    self.choose(Some(hash));
                }
            }
            Said::Error(why) => {
                self.adding = 0;
                if !self.is_open {
                    self.tell(tr!("Torrent error"), &why);
                }
                self.problem = why;
            }
            Said::Ended => self.has_ended = true,
        }
        self.draw();
    }

    fn tell(&self, title: &str, body: &str) {
        let note = [
            val("app", tr!("Torrents")),
            val("app-id", APP),
            val("summary", title),
            val("body", body),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "note", &note));
    }

    /// Say so if one is complete that wasn't before.
    fn notice_done(&mut self) {
        let now: HashMap<_, _> = self
            .torrents
            .iter()
            .map(|t| (t.hash.clone(), t.is_done()))
            .collect();
        let old = std::mem::replace(&mut self.done, now);
        let is_new = |t: &&Torrent| t.is_done() && old.get(&t.hash) == Some(&false);
        let new: Vec<_> = self.torrents.iter().filter(is_new).cloned().collect();
        for torrent in new.iter().filter(|_| self.options.notifies) {
            let hash = &torrent.hash;
            let note = [
                val("app", tr!("Torrents")),
                val("app-id", APP),
                val("summary", tr!("Downloaded")),
                val("body", names::shown(&torrent.name)),
                flag("default"),
            ];
            self.page(|page| {
                page.put_with("notification", &format!("done-{hash}"), &note, |page| {
                    let label = [val("label", tr!("Show in Files"))];
                    page.put("action", &format!("show-{hash}"), &label);
                });
            });
            self.notes.insert(hash.clone());
        }
    }

    fn end_note(&mut self, hash: &str) {
        if self.notes.remove(hash) {
            self.page(|page| page.remove("notification", &format!("done-{hash}")));
        }
        self.end_if_idle();
    }

    /// What is downloaded is shown in the panel. Someone who pauses it there can go on there.
    fn update_tasks(&mut self) {
        let mut new = BTreeMap::new();
        for torrent in &self.torrents {
            let is_paused = torrent.state == State::Paused;
            let is_known = self.tasks.contains_key(&torrent.hash);
            let is_it = torrent.state == State::Downloading || (is_paused && is_known);
            if !is_it || !torrent.has_files() || torrent.is_done() || new.len() >= MOST_TASKS {
                continue;
            }
            let state = match (torrent.error.is_empty(), is_paused) {
                (false, _) => "failed",
                (_, true) => "paused",
                _ => "running",
            };
            let status = match (&*torrent.error, is_paused) {
                ("", true) => String::new(),
                ("", false) => trn!("From {count} peer", "From {count} peers", torrent.sending),
                (error, _) => error.to_owned(),
            };
            let mut props = vec![
                val("title", names::shown(&torrent.name)),
                val("status", status),
                val("done", torrent.have().to_string()),
                val("total", torrent.size.to_string()),
                val("unit", "bytes"),
                val("state", state),
                val("can", "pause"),
                val("app-id", APP),
                flag("default"),
            ];
            props.extend(torrent.eta.map(|eta| val("eta", eta.to_string())));
            new.insert(torrent.hash.clone(), props);
        }
        self.out.page(|page| {
            self.tasks.retain(|hash, task| {
                let is_there = new.contains_key(hash);
                if !is_there {
                    task.end(page);
                }
                is_there
            });
            for (hash, props) in new {
                let id = format!("task-{hash}");
                let task = self.tasks.entry(hash);
                task.or_insert_with(|| Task::new(id)).set(props, page);
            }
        });
    }

    // -- Adding ---------------------------------------------------------------

    fn add(&mut self, new: New) {
        if self.asks.len() >= MOST_ASKS {
            return self.complain(tr!("Too many torrents are being added at once.").to_owned());
        }
        self.asks.push_back(Ask {
            new,
            folder: self.options.folder(),
            unwanted: HashSet::new(),
            starts: true,
        });
        self.open();
        self.show_next_ask();
    }

    fn add_file(&mut self, path: &Path) {
        match source::read(path) {
            Ok(new) => self.add(new),
            Err(why) => self.complain(why),
        }
    }

    /// A link or a file, as programs get them
    fn add_address(&mut self, address: &str) {
        if let Some(path) = uri::to_paths(address).first() {
            self.add_file(path);
        } else if address.starts_with('/') {
            self.add_file(Path::new(address));
        } else if let Some(new) = source::from_magnet(address) {
            self.add(new);
        } else {
            self.complain(tr!("This isn’t a magnet link.").to_owned());
        }
    }

    fn show_next_ask(&mut self) {
        if self.is_open && self.sheet.is_none() && !self.asks.is_empty() {
            self.show_sheet(Sheet::Ask);
        }
    }

    /// Someone has said yes or no to the first one.
    fn answer(&mut self, is_yes: bool) {
        let Some(ask) = self.asks.pop_front() else {
            return;
        };
        let count = ask.new.files.len();
        if is_yes && (count == 0 || ask.unwanted.len() < count) {
            let mut unwanted: Vec<_> = ask.unwanted.into_iter().collect();
            unwanted.sort_unstable();
            self.adding += 1;
            self.wish(Wish::Add {
                new: Box::new(ask.new),
                folder: ask.folder,
                unwanted,
                starts: ask.starts,
            });
        }
        self.close_sheet();
        self.show_next_ask();
    }

    // -- Sheets ---------------------------------------------------------------

    fn show_sheet(&mut self, sheet: Sheet) {
        self.close_sheet();
        self.page(|page| match &sheet {
            Sheet::Ask => draw::sheet(page),
            Sheet::Link => draw::link(false, page),
            Sheet::Remove(hash) => {
                let name = self.find(hash).map_or("", |t| &t.name);
                draw::remove(name, page);
            }
        });
        let is_ask = sheet == Sheet::Ask;
        self.sheet = Some(sheet);
        self.draw();
        if is_ask {
            self.page(|page| page.focus("sheet-body", ""));
        }
    }

    fn close_sheet(&mut self) {
        match self.sheet.take() {
            Some(Sheet::Ask) => {
                self.drawn.sheet.clear();
                self.drawn.ask_rows.clear();
                self.ranges.remove("ask-files");
                self.page(|page| page.remove("app-window", "sheet"));
            }
            Some(Sheet::Link) => self.page(|page| page.remove("alert", "link")),
            Some(Sheet::Remove(_)) => self.page(|page| page.remove("alert", "remove")),
            None => {}
        }
    }

    /// Someone doesn't want what is in it.
    fn cancel_sheet(&mut self) {
        match self.sheet {
            Some(Sheet::Ask) => self.answer(false),
            _ => {
                self.close_sheet();
                self.show_next_ask();
            }
        }
    }

    fn add_link(&mut self, text: &str) {
        match source::from_magnet(text) {
            Some(new) => {
                self.close_sheet();
                self.add(new);
            }
            // What was typed stays.
            None => self.page(|page| draw::link(true, page)),
        }
    }

    // -- What people do -------------------------------------------------------

    fn copy(&mut self, text: String, seat: &str) {
        if text.is_empty() {
            return;
        }
        let mut page = Page::new(());
        self.copied.put(&mut page, text, seat);
        page.send(&self.out);
    }

    /// Where it is on the disk: its folder or its only file
    fn path_of(torrent: &Torrent) -> Option<PathBuf> {
        let top = torrent.name.split('/').next()?;
        names::existing(Path::new(&torrent.folder), top)
    }

    fn show_in_files(&mut self, hash: &str) {
        let Some(torrent) = self.find(hash) else {
            return;
        };
        let path = Self::path_of(torrent).unwrap_or_else(|| PathBuf::from(&torrent.folder));
        let paths = [val("paths", path.to_string_lossy())];
        self.ask("launch", "apps:byo-explorer", &paths);
    }

    fn open_it(&mut self) {
        let path = self
            .torrent()
            .filter(|t| t.is_done())
            .and_then(Self::path_of);
        if let (Some(path), Some(opener)) = (path, self.opener.clone()) {
            let paths = [val("paths", path.to_string_lossy())];
            self.ask("open", &opener, &paths);
        }
    }

    fn ask_for_files(&mut self) {
        let props = [
            val("mode", "open"),
            val("title", tr!("Open Torrents")),
            val(
                "filters",
                format!("{}:*.torrent;{}:*", tr!("Torrents"), tr!("All files")),
            ),
            flag("multiple"),
            val("parent", "w"),
        ];
        self.page(|page| page.put("file-dialog", "open-files", &props));
    }

    fn ask_for_folder(&mut self, id: &str, now: &Path) {
        let props = [
            val("mode", "folder"),
            val("title", tr!("Choose Folder")),
            val("folder", now.to_string_lossy()),
            val("parent", "sheet"),
        ];
        self.page(|page| page.put("file-dialog", id, &props));
    }

    fn follow_setting(&mut self, key: &str) {
        let is_new = self.options.set(key, self.settings.get(key));
        // Before that, it gets all of them when it starts.
        if is_new && self.start.is_none() {
            self.wish(Wish::Set(self.options.clone()));
        }
        self.draw();
    }

    /// Something from the menu or a button. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        let all = |f: fn(&Torrent) -> bool| {
            let all = self.torrents.iter().filter(|t| f(t));
            all.map(|t| t.hash.clone()).collect::<Vec<_>>()
        };
        let one = self.torrent().cloned();
        let hash = one.as_ref().map(|t| t.hash.clone());
        let hashes = hash.clone().into_iter().collect::<Vec<_>>();
        match (name, hash, one) {
            ("add", ..) => self.ask_for_files(),
            ("add-link", ..) => self.show_sheet(Sheet::Link),
            ("pause-all", ..) => self.wish(Wish::Stop(all(Torrent::is_active))),
            ("resume-all", ..) => self.wish(Wish::Start(all(|t| !t.is_active()))),
            ("settings", ..) => self.settings.show(seat, &self.out),
            ("find", ..) => self.page(|page| page.focus("find", seat)),
            ("toolbar", ..) => {
                let props = (!seat.is_empty()).then(|| val("seat", seat));
                self.page(|page| page.message("customize", "bar-top", props.as_slice()));
            }
            ("again", ..) => {
                self.installer.look_again();
                self.start_again();
            }
            ("get-component" | "stop-component" | "component-info" | "show-components", ..) => {
                self.installer.act(name, &self.out);
            }
            ("copy-command", ..) => {
                self.copy(self.installer.command().unwrap_or_default(), seat);
            }
            ("hide-problem", ..) => self.problem.clear(),
            ("back", ..) => self.choose(None),
            ("close", ..) => self.close(),
            ("toggle", _, Some(one)) => self.wish(match one.is_active() {
                true => Wish::Stop(hashes),
                false => Wish::Start(hashes),
            }),
            ("start-now", Some(_), _) => self.wish(Wish::StartNow(hashes)),
            ("check", Some(_), _) => self.wish(Wish::Check(hashes)),
            ("announce", Some(_), _) => self.wish(Wish::Announce(hashes)),
            ("first", Some(hash), _) => self.wish(Wish::Queue(hash, Place::First)),
            ("up", Some(hash), _) => self.wish(Wish::Queue(hash, Place::Up)),
            ("down", Some(hash), _) => self.wish(Wish::Queue(hash, Place::Down)),
            ("last", Some(hash), _) => self.wish(Wish::Queue(hash, Place::Last)),
            ("show", Some(hash), _) => self.show_in_files(&hash),
            ("open", ..) => self.open_it(),
            ("copy-link", ..) => {
                let link = self.details.as_ref().map(|d| d.link.clone());
                self.copy(link.unwrap_or_default(), seat);
            }
            ("share", _, Some(one)) => {
                let link = self.details.as_ref().map(|d| d.link.clone());
                let link = link.filter(|l| !l.is_empty());
                let link = link.unwrap_or_else(|| source::link_to(&one.hash, &one.name));
                let what = vec![val("url", link), val("title", &*one.name)];
                self.page(|page| share::ask("share", "w", what, seat, page));
            }
            ("remove", Some(hash), _) => self.show_sheet(Sheet::Remove(hash)),
            ("want-all", ..) => self.want(None, true),
            ("want-none", ..) => self.want(None, false),
            _ => return false,
        }
        self.draw();
        true
    }

    /// Whether to download one of the files of what is shown, or all of them
    fn want(&mut self, index: Option<usize>, is_wanted: bool) {
        let Some(details) = &mut self.details else {
            return;
        };
        let mut changed = Vec::new();
        for (i, file) in details.files.iter_mut().enumerate() {
            if index.is_none_or(|index| index == i) && file.is_wanted != is_wanted {
                file.is_wanted = is_wanted;
                changed.push(i);
            }
        }
        let hash = details.hash.clone();
        self.wish(Wish::Files {
            hash,
            files: changed,
            is_wanted,
        });
        self.draw();
    }

    /// Buttons of sheets. Returns whether it was one.
    fn sheet_press(&mut self, name: &str) -> bool {
        match (name, self.sheet.clone()) {
            ("cancel", _) => self.cancel_sheet(),
            ("yes", Some(Sheet::Ask)) => self.answer(true),
            ("all", _) => {
                if let Some(ask) = self.asks.front_mut() {
                    ask.unwanted.clear();
                }
            }
            ("none", _) => {
                if let Some(ask) = self.asks.front_mut() {
                    ask.unwanted = (0..ask.new.files.len()).collect();
                }
            }
            ("place", _) => {
                if let Some(folder) = self.asks.front().map(|a| a.folder.clone()) {
                    self.ask_for_folder("place", &folder);
                }
            }
            _ => return false,
        }
        self.draw();
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let found = byo_kit::menus::pressed(&draw::MENUS, props);
        let is_in_field = get(props, "target").is_some_and(|t| t != "body" && t != "list");
        if let Some(name) = found {
            // It deletes text there.
            let is_text = is_in_field && name == "remove";
            return !is_text && self.act(name, seat);
        }
        match get(props, "key").unwrap_or_default() {
            "Escape" if self.is_narrow() && self.chosen.is_some() => self.choose(None),
            "Delete" | "Backspace" if !is_in_field => return self.act("remove", seat),
            " " if !is_in_field => return self.act("toggle", seat),
            _ => return false,
        }
        true
    }

    // -- Commands -------------------------------------------------------------

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, is_first } => {
                if is_first {
                    self.told.insert(key.to_owned());
                }
                self.follow_setting(key);
                return true;
            }
        }
        if self.installer.event(kind, id, &self.out) {
            self.draw();
            return true;
        }
        match (id, kind) {
            (_, "ping") => {}
            ("main", "activate") => self.open(),
            ("main", "open") => {
                self.open();
                let paths = get(props, "paths").unwrap_or_default().lines();
                paths.for_each(|path| self.add_file(Path::new(path)));
                if let Some(url) = get(props, "url") {
                    self.add_address(url);
                }
            }
            ("main", "action") => {
                self.open();
                return self.act("settings", seat);
            }
            ("main", "quit") => {
                self.close();
                self.end();
            }
            ("w", "close") => self.close(),
            ("w" | "sheet", "configure") => {
                if id == "w" && byo_kit::device::configured("w", props) {
                    self.draw();
                }
                self.page(|page| page.resize(id, props));
            }
            ("w", "activate") => self.page(|page| page.focus("list", seat)),
            ("sheet", "close") => self.cancel_sheet(),
            ("sheet-body", "keydown") => match get(props, "key") {
                Some("Escape") => self.cancel_sheet(),
                _ => return false,
            },
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("split", "back") => return self.act("back", seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("body", "dragover") => return has_files(props),
            ("body", "drop") => {
                let drag = get(props, "drag").unwrap_or_default().to_owned();
                let seq = self.ask("paste", &drag, &[val("type", LIST)]);
                self.dropping.insert(seq, drag);
            }
            ("find", "input") => {
                value.clone_into(&mut self.text);
                self.draw();
            }
            ("filter", "change") => {
                self.filter = Filter::from_name(value);
                self.draw();
            }
            ("tab", "change") => {
                self.tab = draw::tab_of(value);
                self.draw();
            }
            ("list" | "files" | "peers" | "ask-files", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                let list = ["list", "files", "peers", "ask-files"];
                let list = list.into_iter().find(|l| *l == id).unwrap_or("list");
                self.ranges.insert(list, (at("first"), at("last") + 1));
                self.draw();
            }
            ("list", "select") => {
                let at = get(props, "selected").and_then(index);
                let hash = at.and_then(|i| Some(self.shown().get(i)?.hash.clone()));
                self.choose(hash);
            }
            ("list", "open") => return self.act("open", seat),
            ("list-box", "pointerdown") => {
                let Some(one) = self
                    .torrent()
                    .filter(|_| context::is_wanted(props, "item-"))
                else {
                    return false;
                };
                let items = [
                    (
                        "toggle",
                        if one.is_active() {
                            tr!("Pause")
                        } else {
                            tr!("Resume")
                        },
                        true,
                    ),
                    ("-", "", true),
                    ("open", tr!("Open"), one.is_done() && self.opener.is_some()),
                    ("show", tr!("Show in Files"), true),
                    ("share", share::LABEL, true),
                    ("-", "", true),
                    ("remove", tr!("Remove…"), true),
                ];
                self.page(|page| context::open("popup", props, &items, page));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("open-files" | "place", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                self.files_chosen(id, get(props, "paths").unwrap_or_default());
            }
            ("link" | "remove", "press") => {
                let answer = Answer::of(props);
                match (answer.button, self.sheet.clone()) {
                    ("add", Some(Sheet::Link)) => self.add_link(answer.text.trim()),
                    ("remove", Some(Sheet::Remove(hash))) => {
                        let with_files = answer.is_checked;
                        self.wish(Wish::Remove { hash, with_files });
                        self.cancel_sheet();
                    }
                    _ => self.cancel_sheet(),
                }
            }
            _ => return self.part_event(kind, id, props),
        }
        true
    }

    fn files_chosen(&mut self, id: &str, paths: &str) {
        let first = paths.lines().next();
        match (id, first) {
            ("open-files", _) => paths.lines().for_each(|p| self.add_file(Path::new(p))),
            ("place", Some(path)) => {
                if let Some(ask) = self.asks.front_mut() {
                    ask.folder = path.into();
                }
                self.draw();
            }
            _ => {}
        }
    }

    /// Events of what has a name in two parts
    fn part_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let is_on = match get(props, "checked") {
            Some(checked) => checked == "true",
            None => has(props, "checked"),
        };
        let Some((start, name)) = id.split_once('-') else {
            return false;
        };
        match (start, kind) {
            ("do" | "side" | "menu" | "pop", "press" | "activate") => return self.act(name, seat),
            ("sheet", "press") => return self.sheet_press(name),
            ("want", "change") => self.want(index(name), is_on),
            ("askwant", "change") => {
                if let (Some(i), Some(ask)) = (index(name), self.asks.front_mut()) {
                    match is_on {
                        true => ask.unwanted.remove(&i),
                        false => ask.unwanted.insert(i),
                    };
                }
                self.draw();
            }
            ("option", "change") => {
                match (name, &self.sheet, self.asks.front_mut()) {
                    ("starts", Some(Sheet::Ask), Some(ask)) => ask.starts = is_on,
                    _ => return false,
                }
                self.draw();
            }
            ("done", "activate") => {
                self.open();
                self.choose(Some(name.to_owned()));
                self.end_note(name);
            }
            ("show", "activate") => {
                self.show_in_files(name);
                self.end_note(name);
            }
            ("done", "close") => self.end_note(name),
            ("task", "pause") => self.wish(Wish::Stop(vec![name.to_owned()])),
            ("task", "resume") => self.wish(Wish::Start(vec![name.to_owned()])),
            ("task", "activate") => {
                self.open();
                self.choose(Some(name.to_owned()));
            }
            ("task", "close") => {
                if let Some(mut task) = self.tasks.remove(name) {
                    self.page(|page| task.end(page));
                }
                self.end_if_idle();
            }
            _ => return false,
        }
        true
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = self.copied.answer(kind.as_str(), &target, &props);
                let answer = answer.unwrap_or_else(|| vec![val("error", "unhandled")]);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                if is_handled && kind.as_str() == "dragover" {
                    answer.push(val("action", "copy"));
                }
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } => self.responded(seq, &props),
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            _ => {}
        }
    }

    fn responded(&mut self, seq: u64, props: &[Prop]) {
        let Some(drag) = self.dropping.remove(&seq) else {
            if let Some(error) = get(props, "error") {
                self.complain(tr!("Couldn’t open the file: {error}", error));
            }
            return;
        };
        let list = match (get(props, "text"), get(props, "path")) {
            (Some(text), _) => text.to_owned(),
            (_, Some(path)) => {
                let data = byo::memory::read(path, 1 << 20).unwrap_or_default();
                String::from_utf8_lossy(&data).into_owned()
            }
            _ => String::new(),
        };
        let paths = uri::to_paths(&list);
        let mut action = Vec::new();
        if !paths.is_empty() {
            action.push(val("action", "copy"));
        }
        self.page(|page| page.message("dropped", &drag, &action));
        for path in paths {
            self.add_file(&path);
        }
    }
}

/// Where Transmission has all of its files
fn data_folder() -> PathBuf {
    folders::data().join("byo-os/torrents/engine")
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let (wishes, wished) = mpsc::channel();
    let says = sender.clone();
    let start = Box::new(move |options| {
        std::thread::spawn(move || {
            let say = |said| drop(says.send(Input::Said(said)));
            engine::run(&data_folder(), options, &wished, say);
        });
    });
    let mut app = App::new(SharedOut::new(io::stdout()), wishes, start);
    let news = sender.clone();
    app.installer
        .tell(move |said| drop(news.send(Input::Component(said))));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::Gone);
    });
    app.open();
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--settings" => drop(app.act("settings", "")),
            address => app.add_address(address),
        }
    }
    let mut end = None;
    while !app.has_ended {
        let now = Instant::now();
        let mut wait = app.wait(now);
        if app.is_ending {
            let end = *end.get_or_insert(now + ENDING);
            wait = wait.min(end.saturating_duration_since(now));
            if now >= end {
                break;
            }
        }
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => {
                if byo_kit::formats::is_new(&commands) {
                    app.draw();
                }
                commands.into_iter().for_each(|c| app.command(c));
            }
            Ok(Input::Said(said)) => app.said(said),
            Ok(Input::Component(news)) => app.heard(news),
            Ok(Input::Gone) => app.end(),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;
