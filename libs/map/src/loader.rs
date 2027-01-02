//! Gets the tiles that can be seen: from the cache, or else from the server.
//!
//! The main loop says which ones can be seen, and two threads look for them. What can't be seen any
//! more before its turn has come is never asked for.
//!
//! A program with several maps has one of these for each, and all of them share the threads, the cache and what was
//! loaded. What several maps need is only asked for once.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use byo_kit::icons::Picture;
use byo_kit::tr;
use byo_kit::web::{Curl, Fetch, HAS_CURL, Hosts, Reply, Request, is_safe, quoted};

use crate::cache::{self, Facts};
use crate::shapes::Shapes;
use crate::tiles::Tile;

/// Who we are, for those who run the servers. It says nothing about the person who uses it.
pub const AGENT: &str = concat!(
    "byo-maps/",
    env!("CARGO_PKG_VERSION"),
    " (BYO/OS desktop environment)"
);
/// How many are asked for with one connection
const BATCH: usize = 8;
const AT_ONCE: usize = 4;
const LARGEST: u64 = 2_000_000;
/// How often a server can send us on
const MOVES: usize = 3;
/// How long to wait after something went wrong
const OFFLINE: Duration = Duration::from_secs(10);
const BUSY: Duration = Duration::from_secs(60);
const REFUSED: Duration = Duration::from_secs(3600);
/// The address of tiles with shapes changes each week, with their data. So it is looked up once a day, or a bit
/// later if that didn't work. In seconds
const DAY: u64 = 86400;
const LATER: Duration = Duration::from_secs(600);
/// They would be good forever, as newer ones have another address.
const WEEK: u64 = 7 * DAY;

/// What a server gives
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Whether to make them dark
    Pictures { is_dark: bool },
    /// The languages that names should be in, the best first
    Shapes { languages: Vec<String> },
}

impl Default for Kind {
    fn default() -> Self {
        Self::Pictures { is_dark: false }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Server {
    /// With `{z}`, `{x}` and `{y}`, or where a file (TileJSON) is that says this
    pub url: String,
    pub kind: Kind,
}

#[derive(Clone)]
pub enum Content {
    Picture(Picture),
    Shapes(Arc<Shapes>),
}

pub enum News {
    /// There is none if the server doesn't have it.
    Tile {
        tile: Tile,
        generation: u64,
        content: Option<Content>,
    },
    /// Something is wrong, or not any more if the text is empty.
    Trouble {
        text: &'static str,
        generation: u64,
        /// The server is there, but gives us nothing.
        is_lasting: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    /// Someone looks for it in the cache.
    Looking,
    /// It isn't in the cache.
    Missing,
    /// It is shown, but there may be a newer one.
    Old,
    Loading,
    Done,
}

type Tell = Arc<dyn Fn(News) + Send + Sync>;

/// Which tiles a map needs, and how far that is
struct Client {
    server: Server,
    generation: u64,
    visible: Vec<Tile>,
    states: HashMap<Tile, State>,
    tell: Tell,
}

/// Those of all maps
#[derive(Default)]
struct Queue {
    clients: BTreeMap<u64, Client>,
    last: u64,
    /// The map that had its turn last
    turn: u64,
    /// Servers that aren't asked until then
    blocked: HashMap<String, Instant>,
    /// What some map still has
    kept: HashMap<(Server, Tile), Weak<Shapes>>,
}

#[derive(Debug, PartialEq)]
enum Answer {
    New,
    /// What there is is still good.
    Same,
    None,
    Refused,
    Busy,
    Offline,
}

impl Answer {
    fn of(status: u16) -> Self {
        match status {
            200 => Self::New,
            304 => Self::Same,
            204 | 400 | 404 | 410 => Self::None,
            0 => Self::Offline,
            401 | 403 | 418 | 451 => Self::Refused,
            _ => Self::Busy,
        }
    }

    /// How long not to ask again, and what to tell people
    fn trouble(&self) -> Option<(Duration, &'static str)> {
        match self {
            Self::Offline => Some((OFFLINE, tr!("The map server can’t be reached"))),
            Self::Busy => Some((BUSY, tr!("The map server is busy"))),
            Self::Refused => Some((REFUSED, tr!("The map server refused access to this app"))),
            _ => None,
        }
    }
}

impl Client {
    /// Those in this state that can be seen
    fn of(&self, state: State) -> impl Iterator<Item = Tile> {
        let has = move |t: &&Tile| self.states.get(*t) == Some(&state);
        self.visible.iter().filter(has).copied()
    }
}

impl Queue {
    fn join(&mut self, tell: Tell) -> u64 {
        self.last += 1;
        let client = Client {
            server: Server::default(),
            generation: 0,
            visible: Vec::new(),
            states: HashMap::new(),
            tell,
        };
        self.clients.insert(self.last, client);
        self.last
    }

    /// One map after the other, so that none waits for all of another one
    fn turns(&self) -> Vec<u64> {
        let after = self.clients.range(self.turn + 1..);
        let all = after.chain(self.clients.range(..=self.turn));
        all.map(|(id, _)| *id).collect()
    }

    fn next_to_look(&mut self) -> Option<(Server, Tile)> {
        let (id, tile) = self.turns().into_iter().find_map(|id| {
            let client = &self.clients[&id];
            let mut visible = client.visible.iter();
            let tile = visible.find(|t| !client.states.contains_key(*t))?;
            Some((id, *tile))
        })?;
        self.turn = id;
        let server = self.clients[&id].server.clone();
        for client in self.clients.values_mut().filter(|c| c.server == server) {
            if client.visible.contains(&tile) {
                client.states.entry(tile).or_insert(State::Looking);
            }
        }
        Some((server, tile))
    }

    /// The next to ask a server for, with those first that there is nothing of
    fn next_to_load(&mut self, now: Instant) -> Option<(Server, Vec<Tile>)> {
        let (id, tiles) = self.turns().into_iter().find_map(|id| {
            let client = &self.clients[&id];
            let until = self.blocked.get(&client.server.url);
            if until.is_some_and(|until| now < *until) {
                return None;
            }
            let batch = client.of(State::Missing).chain(client.of(State::Old));
            let batch: Vec<Tile> = batch.take(BATCH).collect();
            (!batch.is_empty()).then_some((id, batch))
        })?;
        self.turn = id;
        let server = self.clients[&id].server.clone();
        for client in self.clients.values_mut().filter(|c| c.server == server) {
            for tile in &tiles {
                if let Some(state @ (State::Missing | State::Old)) = client.states.get_mut(tile) {
                    *state = State::Loading;
                }
            }
        }
        Some((server, tiles))
    }

    /// How long until a server can be asked again that a map needs
    fn rest(&self, now: Instant) -> Option<Duration> {
        let needed = self.clients.values().filter(|c| {
            let mut waiting = c.of(State::Missing).chain(c.of(State::Old));
            waiting.next().is_some()
        });
        let until = needed.filter_map(|c| self.blocked.get(&c.server.url));
        until.min().map(|u| u.saturating_duration_since(now))
    }

    /// A tile has got further. Returns the maps that have waited for that, with the number that news for them have.
    fn settle(&mut self, server: &Server, tile: Tile, from: State, to: State) -> Vec<(Tell, u64)> {
        let clients = self.clients.values_mut().filter(|c| c.server == *server);
        let waits = clients.filter_map(|client| {
            let state = client.states.get_mut(&tile).filter(|s| **s == from)?;
            *state = to;
            Some((client.tell.clone(), client.generation))
        });
        waits.collect()
    }

    /// Those that were asked for, but not answered, can be asked for again.
    fn give_back(&mut self, server: &Server, tile: Tile, was_there: bool) {
        let state = if was_there {
            State::Old
        } else {
            State::Missing
        };
        self.settle(server, tile, State::Loading, state);
    }

    /// So that other maps don't have to read it again
    fn keep(&mut self, server: &Server, tile: Tile, content: &Option<Content>) {
        if let Some(Content::Shapes(shapes)) = content {
            self.kept.retain(|_, shapes| shapes.strong_count() > 0);
            let key = (server.clone(), tile);
            self.kept.insert(key, Arc::downgrade(shapes));
        }
    }
}

fn tell_all(all: Vec<(Tell, u64)>, tile: Tile, content: &Option<Content>) {
    for (tell, generation) in all {
        tell(News::Tile {
            tile,
            generation,
            content: content.clone(),
        });
    }
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

fn lock(shared: &Shared) -> MutexGuard<'_, Queue> {
    shared.0.lock().expect("nobody panics with it")
}

/// What one map needs
pub struct Loader {
    shared: Shared,
    id: u64,
}

impl Loader {
    /// Without a cache, nothing is ever loaded, as in tests.
    pub fn new(folder: Option<PathBuf>, tell: impl Fn(News) + Send + Sync + 'static) -> Self {
        let shared = Shared::default();
        if let Some(folder) = folder {
            let (one, other, from) = (shared.clone(), shared.clone(), folder.clone());
            std::thread::spawn(move || look(&one, &from));
            std::thread::spawn(move || load(&other, &folder));
        }
        let id = lock(&shared).join(Arc::new(tell));
        Self { shared, id }
    }

    /// For another map of the same program
    pub fn another(&self, tell: impl Fn(News) + Send + Sync + 'static) -> Self {
        let id = lock(&self.shared).join(Arc::new(tell));
        Self {
            shared: self.shared.clone(),
            id,
        }
    }

    fn change<T>(&self, change: impl FnOnce(&mut Client) -> T) -> T {
        let mut queue = lock(&self.shared);
        change(queue.clients.get_mut(&self.id).expect("it has joined"))
    }

    /// Returns the number that the news about its tiles have.
    pub fn use_server(&self, server: Server) -> u64 {
        let mut queue = lock(&self.shared);
        let mut others = queue.clients.iter().filter(|(id, _)| **id != self.id);
        let is_used = others.any(|(_, c)| c.server.url == server.url);
        let client = &queue.clients[&self.id];
        if client.server == server {
            return client.generation;
        }
        // Whoever has just chosen it wants to see whether it works.
        if !is_used {
            queue.blocked.remove(&server.url);
        }
        let client = queue.clients.get_mut(&self.id).expect("it has joined");
        client.server = server;
        client.generation += 1;
        client.visible.clear();
        client.states.clear();
        client.generation
    }

    /// These can be seen now. The first ones are the most important.
    pub fn want(&self, visible: Vec<Tile>) {
        let is_other = self.change(|client| {
            let is_other = client.visible != visible;
            client.visible = visible;
            is_other
        });
        if is_other {
            self.shared.1.notify_all();
        }
    }

    /// Its picture isn't in memory any more.
    pub fn forget(&self, tile: Tile) {
        self.change(|client| client.states.remove(&tile));
    }

    /// None of the pictures is.
    pub fn forget_all(&self) {
        let is_there = |state: &State| matches!(state, State::Done | State::Old);
        self.change(|client| client.states.retain(|_, s| !is_there(s)));
        self.shared.1.notify_all();
    }

    /// For tests
    pub fn wanted(&self) -> Vec<Tile> {
        self.change(|client| client.visible.clone())
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        let mut queue = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        queue.clients.remove(&self.id);
    }
}

/// For a dark map: light is dark and dark is light, but water is still blue and forests are green.
fn darken(picture: &mut Picture) {
    for pixel in picture.rgba.chunks_exact_mut(4) {
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(i32::from);
        let light = (r * 54 + g * 183 + b * 19) / 256;
        for (i, c) in [r, g, b].into_iter().enumerate() {
            let turned = (255 - 2 * light + c).clamp(0, 255);
            // Neither black nor white, as in other windows
            pixel[i] = (28 + turned * 200 / 255) as u8;
        }
    }
}

fn decode(tile: Tile, data: &[u8], kind: &Kind) -> Option<Content> {
    match kind {
        Kind::Pictures { is_dark } => {
            let mut picture = byo_kit::icons::decode(data, 1024)?;
            if *is_dark {
                darken(&mut picture);
            }
            Some(Content::Picture(picture))
        }
        Kind::Shapes { languages } => {
            let shapes = Shapes::read(tile, data, languages)?;
            Some(Content::Shapes(shapes.into()))
        }
    }
}

/// Looks for tiles in the cache.
fn look(shared: &Shared, cache: &Path) {
    loop {
        let mut queue = lock(shared);
        let (server, tile) = loop {
            match queue.next_to_look() {
                Some(next) => break next,
                None => queue = shared.1.wait(queue).expect("nobody panics with it"),
            }
        };
        let key = (server, tile);
        let kept = queue.kept.get(&key).and_then(Weak::upgrade);
        let server = key.0;
        drop(queue);
        let (content, is_good) = match kept {
            Some(shapes) => (Some(Content::Shapes(shapes)), true),
            None => {
                let folder = cache::folder_of(cache, &server.url);
                let cached = cache::read(&cache::path(&folder, tile));
                let is_good = cached
                    .as_ref()
                    .is_some_and(|c| c.facts.until > cache::now());
                let content = cached.and_then(|c| decode(tile, &c.data, &server.kind));
                (content, is_good)
            }
        };
        let state = match (&content, is_good) {
            (None, _) => State::Missing,
            (Some(_), true) => State::Done,
            (Some(_), false) => State::Old,
        };
        let mut queue = lock(shared);
        queue.keep(&server, tile, &content);
        let waited = queue.settle(&server, tile, State::Looking, state);
        drop(queue);
        if state != State::Done {
            shared.1.notify_all();
        }
        if content.is_some() {
            tell_all(waited, tile, &content);
        }
    }
}

/// Asks servers for tiles.
fn load(shared: &Shared, cache: &Path) {
    // The servers that something was wrong with
    let mut had_trouble = HashSet::new();
    let mut known = None;
    loop {
        let mut queue = lock(shared);
        let (server, tiles) = loop {
            let now = Instant::now();
            if let Some(next) = queue.next_to_load(now) {
                break next;
            }
            let expect = "nobody panics with it";
            queue = match queue.rest(now) {
                Some(rest) => shared.1.wait_timeout(queue, rest).expect(expect).0,
                None => shared.1.wait(queue).expect(expect),
            };
        };
        drop(queue);
        let folder = cache::folder_of(cache, &server.url);
        let old: Vec<Option<Facts>> = tiles
            .iter()
            .map(|t| cache::read(&cache::path(&folder, *t)).map(|c| c.facts))
            .collect();
        let mut trouble = None;
        let mut answered = vec![false; tiles.len()];
        let mut went_well = false;
        let is_packed = matches!(server.kind, Kind::Shapes { .. });
        let mut learn = |i: usize, status: u16, place: Place| {
            let (Some(tile), Some(answered)) = (tiles.get(i), answered.get_mut(i)) else {
                return;
            };
            *answered = true;
            let mut answer = Answer::of(status);
            let content = take(&server, &folder, *tile, &answer, place);
            if answer == Answer::New && content.is_none() {
                // Such as the page of a hotel that wants a password first
                answer = Answer::Busy;
            }
            went_well |= answer.trouble().is_none();
            trouble = answer.trouble().or(trouble);
            let mut queue = lock(shared);
            if answer.trouble().is_some() {
                return queue.give_back(&server, *tile, old[i].is_some());
            }
            queue.keep(&server, *tile, &content);
            let waited = queue.settle(&server, *tile, State::Loading, State::Done);
            drop(queue);
            if content.is_some() || answer == Answer::None {
                tell_all(waited, *tile, &content);
            }
        };
        let refusal = match address(&server.url, &folder, &mut known) {
            Ok(url) => {
                let urls: Vec<String> = tiles.iter().map(|t| url_of(&url, *t)).collect();
                ask(&urls, is_packed, &folder, &old, &mut learn);
                None
            }
            Err(answer) => Some(answer),
        };
        let is_offline = refusal.is_none() && answered.contains(&false);
        if let Some(answer) = &refusal {
            trouble = answer.trouble();
        } else if is_offline {
            // There is no curl, or it has ended early.
            trouble = trouble.or(Answer::Offline.trouble());
        }
        let mut queue = lock(shared);
        for (i, tile) in tiles.iter().enumerate().filter(|(i, _)| !answered[*i]) {
            queue.give_back(&server, *tile, old[i].is_some());
        }
        // If nobody uses it any more, whoever chooses it again wants to see whether it works then.
        let clients = queue.clients.values().filter(|c| c.server == server);
        let clients: Vec<_> = clients.map(|c| (c.tell.clone(), c.generation)).collect();
        match trouble.filter(|_| !clients.is_empty()) {
            Some((time, _)) => {
                let until = Instant::now() + time;
                queue.blocked.insert(server.url.clone(), until);
            }
            None => drop(queue.blocked.remove(&server.url)),
        }
        drop(queue);
        let had_trouble = match trouble {
            Some(_) => !had_trouble.insert(server.url.clone()),
            None => had_trouble.remove(&server.url),
        };
        if trouble.is_none() && !had_trouble {
            continue;
        }
        let is_lasting = trouble.is_some_and(|(time, _)| time != OFFLINE) && !went_well;
        for (tell, generation) in clients {
            tell(News::Trouble {
                text: trouble.map_or("", |(_, text)| text),
                generation,
                is_lasting,
            });
        }
    }
}

/// Where the tiles are now
struct Address {
    server: String,
    url: String,
    until: Instant,
}

/// The first address in a TileJSON file, if it is one that can be used
fn read_address(data: &[u8]) -> Option<String> {
    let all: serde_json::Value = serde_json::from_slice(data).ok()?;
    let url = all.get("tiles")?.get(0)?.as_str()?;
    let is_whole = ["{z}", "{x}", "{y}"].iter().all(|part| url.contains(part));
    (is_whole && schemes(url).is_some()).then(|| url.to_owned())
}

/// The address of tiles, with `{z}` and so on. If it can't be looked up, an older one is still good.
fn address(server: &str, folder: &Path, known: &mut Option<Address>) -> Result<String, Answer> {
    if server.contains("{z}") {
        return Ok(server.to_owned());
    }
    let now = Instant::now();
    if let Some(known) = known
        .as_ref()
        .filter(|k| k.server == server && now < k.until)
    {
        return Ok(known.url.clone());
    }
    let path = folder.join("tiles.json");
    let cached = cache::read(&path);
    let is_good = cached
        .as_ref()
        .is_some_and(|c| c.facts.until > cache::now());
    let cached = cached.and_then(|c| read_address(&c.data));
    let mut answer = Answer::Offline;
    let mut new = None;
    if !is_good || cached.is_none() {
        ask(
            &[server.to_owned()],
            false,
            folder,
            &[None],
            |_, status, place| {
                answer = Answer::of(status);
                let data = fs::read(place.body).ok().filter(|_| answer == Answer::New);
                new = data.and_then(|data| Some((read_address(&data)?, data)));
            },
        );
        if let Some((_, data)) = &new {
            let facts = Facts {
                until: cache::now() + DAY,
                ..Facts::default()
            };
            if let Err(e) = cache::write(&path, &facts, data) {
                tracing::warn!("can't keep where the tiles are: {e}");
            }
        }
    }
    let is_new = is_good || new.is_some();
    let Some(url) = new.map(|(url, _)| url).or(cached) else {
        // It isn't what it should be.
        return Err(match answer.trouble() {
            Some(_) => answer,
            None => Answer::Refused,
        });
    };
    let time = if is_new {
        Duration::from_secs(DAY)
    } else {
        LATER
    };
    *known = Some(Address {
        server: server.to_owned(),
        url: url.clone(),
        until: now + time,
    });
    Ok(url)
}

/// Where curl puts an answer, and what it was
struct Place<'a> {
    body: &'a Path,
    headers: &'a Path,
}

/// Put an answer into the cache.
fn take(
    server: &Server,
    folder: &Path,
    tile: Tile,
    answer: &Answer,
    place: Place,
) -> Option<Content> {
    let headers = fs::read(place.headers).unwrap_or_default();
    let facts = || {
        let now = cache::now();
        let mut facts = Facts::read(&String::from_utf8_lossy(&headers), now);
        if matches!(server.kind, Kind::Shapes { .. }) {
            facts.until = facts.until.min(now + WEEK);
        }
        facts
    };
    let path = cache::path(folder, tile);
    let store = |facts: &Facts, data: &[u8]| {
        if let Err(e) = cache::write(&path, facts, data) {
            tracing::warn!("can't keep a tile: {e}");
        }
    };
    match answer {
        Answer::New => {
            let data = fs::read(place.body).ok()?;
            let content = decode(tile, &data, &server.kind)?;
            store(&facts(), &data);
            Some(content)
        }
        Answer::Same => {
            let old = cache::read(&path)?;
            let mut new = facts();
            if new.etag.is_empty() && new.modified.is_empty() {
                (new.etag, new.modified) = (old.facts.etag, old.facts.modified);
            }
            store(&new, &old.data);
            None
        }
        _ => None,
    }
}

pub fn url_of(server: &str, tile: Tile) -> String {
    server
        .replace("{z}", &tile.z.to_string())
        .replace("{x}", &tile.x.to_string())
        .replace("{y}", &tile.y.to_string())
}

/// Everything has to be encrypted, except for what is on this computer.
fn schemes(url: &str) -> Option<&'static str> {
    is_safe(url).then(|| match url.starts_with("http://") {
        true => "=http,https",
        false => "=https",
    })
}

/// What to ask for. Nothing if it isn't encrypted
fn request(url: &str, old: Option<&Facts>) -> Option<Request> {
    let old = old.cloned().unwrap_or_default();
    is_safe(url).then(|| Request {
        since: old.modified,
        etag: old.etag,
        largest: LARGEST,
        hosts: Hosts::Any,
        moves: MOVES,
        ..Request::new(url, AGENT)
    })
}

/// What curl should do, in the format of its settings. It says how each one went at once, with its
/// place in the list, on stderr, as it doesn't wait there until there is more. Nothing if one of them isn't
/// encrypted
fn config(urls: &[String], is_packed: bool, work: &Path, old: &[Option<Facts>]) -> Option<String> {
    let mut all = String::new();
    for (i, (url, old)) in urls.iter().zip(old).enumerate() {
        let scheme = schemes(url)?;
        let request = request(url, old.as_ref())?;
        if i > 0 {
            all += "next\n";
        }
        let file = |kind: &str| quoted(&work.join(format!("{i}.{kind}")).to_string_lossy());
        let lines = [
            request.settings().join("\n"),
            "location".to_owned(),
            format!("max-redirs = {MOVES}"),
            format!("proto-redir = {}", quoted(scheme)),
            format!("output = {}", file("body")),
            format!("dump-header = {}", file("head")),
            format!("write-out = \"%{{stderr}}{i} %{{http_code}}\\n\""),
        ];
        all += &lines.join("\n");
        all.push('\n');
        if is_packed {
            // They are kept as they come, so `compressed`, with which curl unpacks them, isn't the right thing.
            all += "header = \"Accept-Encoding: gzip\"\n";
        }
    }
    Some(all)
}

/// Ask for all of them, a few at once. One process for all of them has fewer connections, so that is better where there is
/// a `curl`.
fn ask(
    urls: &[String],
    is_packed: bool,
    folder: &Path,
    old: &[Option<Facts>],
    mut tell: impl FnMut(usize, u16, Place),
) {
    let work = folder.join(format!(".new-{}", std::process::id()));
    let Some(config) = config(urls, is_packed, &work, old) else {
        return tracing::warn!("the address of the map server isn't encrypted");
    };
    if let Err(e) = fs::create_dir_all(&work) {
        return tracing::warn!("can't write to {}: {e}", work.display());
    }
    if HAS_CURL {
        ask_curl(&config, &work, &mut tell);
    } else {
        ask_each(&Curl, urls, old, &work, &mut tell);
    }
    drop(fs::remove_dir_all(&work));
}

/// Ask for them one by one, as [`Curl`] can do that without a program.
fn ask_each(
    web: &(impl Fetch + Sync),
    urls: &[String],
    old: &[Option<Facts>],
    work: &Path,
    tell: &mut impl FnMut(usize, u16, Place),
) {
    let next = AtomicUsize::new(0);
    let (sender, answers) = mpsc::channel();
    let run = |sender: mpsc::Sender<_>| {
        loop {
            let i = next.fetch_add(1, Relaxed);
            let Some(url) = urls.get(i) else {
                return;
            };
            let old = old.get(i).and_then(Option::as_ref);
            let reply = request(url, old).map(|request| web.get(&request));
            if sender.send((i, reply)).is_err() {
                return;
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(urls.len()) {
            let sender = sender.clone();
            scope.spawn(|| run(sender));
        }
        drop(sender);
        for (i, reply) in answers {
            let reply = match reply {
                Some(Ok(reply)) => reply,
                // As curl says it
                _ => Reply::default(),
            };
            let (body, headers) = (work.join("body"), work.join("head"));
            let is_there =
                fs::write(&body, &reply.body).is_ok() && fs::write(&headers, reply.head()).is_ok();
            let place = Place {
                body: &body,
                headers: &headers,
            };
            tell(i, if is_there { reply.status } else { 0 }, place);
        }
    });
}

fn ask_curl(config: &str, work: &Path, tell: &mut impl FnMut(usize, u16, Place)) {
    let child = Command::new("curl")
        // First, so that nobody's settings count
        .args([
            "-q",
            "--parallel",
            "--parallel-max",
            &AT_ONCE.to_string(),
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => return tracing::warn!("can't start curl: {e}"),
    };
    if let Some(mut stdin) = child.stdin.take() {
        drop(stdin.write_all(config.as_bytes()));
    }
    if let Some(stderr) = child.stderr.take() {
        // Something that is much longer than it should be isn't from curl.
        for line in BufReader::new(stderr.take(65536)).lines() {
            let Ok(line) = line else {
                break;
            };
            let Some((i, status)) = read_status(&line) else {
                continue;
            };
            let file = |kind: &str| work.join(format!("{i}.{kind}"));
            let (body, headers) = (file("body"), file("head"));
            tell(
                i,
                status,
                Place {
                    body: &body,
                    headers: &headers,
                },
            );
        }
    }
    drop(child.wait());
}

fn read_status(line: &str) -> Option<(usize, u16)> {
    let (i, status) = line.trim().split_once(' ')?;
    Some((i.parse().ok()?, status.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use byo_kit::web::Trouble;

    use super::*;

    fn tile(x: i64) -> Tile {
        Tile { z: 4, x, y: 0 }
    }

    fn queue(count: usize) -> Queue {
        let mut queue = Queue::default();
        for _ in 0..count {
            queue.join(Arc::new(|_| ()));
        }
        queue
    }

    #[test]
    fn what_comes_next() {
        let now = Instant::now();
        let mut queue = queue(1);
        let look = |queue: &mut Queue| queue.next_to_look().map(|(_, tile)| tile);
        let load = |queue: &mut Queue, now| {
            let next = queue.next_to_load(now);
            next.map(|(_, tiles)| tiles).unwrap_or_default()
        };
        queue.clients.get_mut(&1).unwrap().visible = (0..12).map(tile).collect();
        assert_eq!(look(&mut queue), Some(tile(0)));
        assert_eq!(look(&mut queue), Some(tile(1)));
        assert!(load(&mut queue, now).is_empty(), "the cache is first");
        let states = &mut queue.clients.get_mut(&1).unwrap().states;
        states.insert(tile(0), State::Old);
        for x in 1..12 {
            states.insert(tile(x), State::Missing);
        }
        assert_eq!(look(&mut queue), None);
        let batch = load(&mut queue, now);
        assert_eq!(batch, (1..9).map(tile).collect::<Vec<_>>());
        // The others can't be seen any more.
        queue.clients.get_mut(&1).unwrap().visible = vec![tile(0), tile(3), tile(20)];
        assert_eq!(load(&mut queue, now), [tile(0)]);
        assert!(load(&mut queue, now).is_empty());

        queue.give_back(&Server::default(), tile(3), false);
        queue.blocked.insert(String::new(), now + OFFLINE);
        assert!(load(&mut queue, now).is_empty());
        assert_eq!(queue.rest(now), Some(OFFLINE));
        assert_eq!(load(&mut queue, now + OFFLINE), [tile(3)]);
    }

    #[test]
    fn several_maps() {
        let now = Instant::now();
        let mut queue = queue(3);
        let url = |url: &str| Server {
            url: url.into(),
            ..Server::default()
        };
        let servers = ["a", "a", "b"].map(url);
        for (client, server) in queue.clients.values_mut().zip(servers) {
            client.server = server;
            client.visible = vec![tile(1), tile(2)];
        }
        queue.clients.get_mut(&2).unwrap().visible = vec![tile(2), tile(1)];
        // Two of them have the same server, and both hear of it.
        assert_eq!(queue.next_to_look(), Some((url("a"), tile(1))));
        assert_eq!(queue.next_to_look(), Some((url("a"), tile(2))));
        assert_eq!(queue.next_to_look(), Some((url("b"), tile(1))));
        let settle =
            |queue: &mut Queue, x, from, to| queue.settle(&url("a"), tile(x), from, to).len();
        assert_eq!(settle(&mut queue, 1, State::Looking, State::Missing), 2);
        assert_eq!(settle(&mut queue, 1, State::Looking, State::Missing), 0);
        let wanted = Some((url("a"), vec![tile(1)]));
        assert_eq!(queue.next_to_load(now), wanted);
        assert_eq!(queue.next_to_load(now), None, "it is only asked for once");
        assert_eq!(settle(&mut queue, 1, State::Loading, State::Done), 2);

        // One that can't be reached doesn't keep others from theirs.
        queue.settle(&url("b"), tile(1), State::Looking, State::Missing);
        settle(&mut queue, 2, State::Looking, State::Missing);
        queue.blocked.insert("a".into(), now + OFFLINE);
        assert_eq!(queue.next_to_load(now), Some((url("b"), vec![tile(1)])));
        assert_eq!(queue.next_to_load(now), None);
    }

    #[test]
    fn answers() {
        assert_eq!(read_status("3 200"), Some((3, 200)));
        assert_eq!(read_status("curl: (6) no"), None);
        assert_eq!(Answer::of(304), Answer::Same);
        assert!(Answer::of(404).trouble().is_none());
        assert_eq!(Answer::of(403).trouble().unwrap().0, REFUSED);
        assert_eq!(Answer::of(503).trouble().unwrap().0, BUSY);
        assert_eq!(Answer::of(0).trouble().unwrap().0, OFFLINE);
    }

    #[test]
    fn what_curl_is_told() {
        let facts = Facts {
            etag: "\"a\\b\"".into(),
            ..Facts::default()
        };
        let work = Path::new("/tmp/a b");
        let old = [None, Some(facts)];
        let server = "https://example.org/{z}/{x}/{y}.png";
        let urls = [1, 2].map(|x| url_of(server, tile(x)));
        let packed = config(&urls, true, work, &old).unwrap();
        assert_eq!(packed.matches("Accept-Encoding: gzip").count(), 2);
        let config = config(&urls, false, work, &old).unwrap();
        let (first, second) = config.split_once("next\n").unwrap();
        assert!(first.contains("url = \"https://example.org/4/1/0.png\"\n"));
        assert!(first.contains("output = \"/tmp/a b/0.body\"\n"));
        // There also is `dump-header`, which is only where to put those of the answer.
        assert!(!first.contains("\nheader = "));
        assert!(second.contains("\nheader = "));
        assert!(second.contains(r#"header = "If-None-Match: \"a\\b\"""#));
        assert!(second.contains(r#"write-out = "%{stderr}1 %{http_code}\n""#));
        assert!(second.contains("user-agent = \"byo-maps/"));
        assert_eq!(quoted("a\nurl = b"), "\"aurl = b\"");
    }

    #[test]
    fn without_curl() {
        struct Nine;
        impl Fetch for Nine {
            fn get(&self, request: &Request) -> Result<Reply, Trouble> {
                let name = request.url.rsplit('/').next().unwrap();
                match name {
                    "3" => Err(Trouble::Offline),
                    _ if !request.etag.is_empty() => Ok(Reply::of(304, &[], b"")),
                    _ => Ok(Reply::of(200, &[("etag", name)], name.as_bytes())),
                }
            }
        }
        let work = std::env::temp_dir().join(format!("byo-maps-each-{}", std::process::id()));
        fs::create_dir_all(&work).unwrap();
        let urls: Vec<_> = (0..9).map(|i| format!("https://a.org/{i}")).collect();
        let mut old = vec![None; 9];
        old[5] = Some(Facts {
            etag: "x".into(),
            ..Facts::default()
        });
        let mut all = vec![String::new(); 9];
        ask_each(&Nine, &urls, &old, &work, &mut |i, status, place| {
            let text = |path| fs::read_to_string(path).unwrap();
            all[i] = format!("{status} {}{}", text(place.headers), text(place.body));
        });
        assert_eq!(all[0], "200 etag: 0\n0");
        assert_eq!(
            (all[3].as_str(), all[5].as_str(), all[8].as_str()),
            ("0 ", "304 ", "200 etag: 8\n8")
        );
        fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn only_encrypted() {
        assert_eq!(schemes("https://a.org/{z}"), Some("=https"));
        assert_eq!(schemes("http://localhost:8080/{z}"), Some("=http,https"));
        for wrong in [
            "http://a.org/",
            "file:///etc/passwd",
            "",
            "http://localhost.a.org/",
        ] {
            assert_eq!(schemes(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn where_the_tiles_are() {
        let file = |url: &str| format!(r#"{{"tiles":["{url}"],"maxzoom":14}}"#).into_bytes();
        let url = "https://example.org/20261220/{z}/{x}/{y}.pbf";
        assert_eq!(read_address(&file(url)).as_deref(), Some(url));
        assert_eq!(read_address(&file("http://example.org/{z}/{x}/{y}")), None);
        assert_eq!(read_address(&file("https://example.org/{z}")), None);
        assert_eq!(read_address(b"<html>"), None);

        let folder = std::env::temp_dir().join(format!("byo-maps-address-{}", std::process::id()));
        let facts = |until| Facts {
            until,
            ..Facts::default()
        };
        let path = folder.join("tiles.json");
        cache::write(&path, &facts(cache::now() + 1000), &file(url)).unwrap();
        let mut known = None;
        let server = "https://example.org/planet";
        assert_eq!(address(server, &folder, &mut known).unwrap(), url);
        // An older one is better than none. Without encryption, nobody is asked.
        let server = "http://example.org/planet";
        cache::write(&path, &facts(0), &file(url)).unwrap();
        assert_eq!(address(server, &folder, &mut known).unwrap(), url);
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(
            address(server, &folder, &mut known).unwrap(),
            url,
            "it is known"
        );
        assert_eq!(address(server, &folder, &mut None), Err(Answer::Offline));
        drop(fs::remove_dir_all(&folder));
    }

    #[test]
    fn dark() {
        let mut picture = Picture {
            width: 3,
            height: 1,
            rgba: vec![255, 255, 255, 255, 0, 0, 0, 255, 170, 211, 223, 255],
        };
        darken(&mut picture);
        let pixels: Vec<&[u8]> = picture.rgba.chunks(4).collect();
        assert_eq!(pixels[0], [28, 28, 28, 255]);
        assert_eq!(pixels[1], [228, 228, 228, 255]);
        let [r, _, b, _] = *pixels[2] else {
            panic!("it has 4 colors");
        };
        assert!(b > r && b < 120, "water is still blue, but dark");
    }
}
