//! Gets the tiles that can be seen: from the cache, or else from the server.
//!
//! The main loop says which ones can be seen, and two threads look for them. What can't be seen any
//! more before its turn has come is never asked for.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use byo_kit::icons::Picture;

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
const LARGEST: &str = "2000000";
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
#[derive(Debug, Clone, PartialEq)]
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

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Server {
    /// With `{z}`, `{x}` and `{y}`, or where a file (TileJSON) is that says this
    pub url: String,
    pub kind: Kind,
}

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

/// Which tiles are to be loaded, and how far that is
#[derive(Default)]
struct Queue {
    server: Server,
    generation: u64,
    visible: Vec<Tile>,
    states: HashMap<Tile, State>,
    blocked: Option<Instant>,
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
            Self::Offline => Some((OFFLINE, "The map server can’t be reached.")),
            Self::Busy => Some((BUSY, "The map server is busy.")),
            Self::Refused => Some((REFUSED, "The map server doesn’t give maps to this app.")),
            _ => None,
        }
    }
}

impl Queue {
    fn next_to_look(&mut self) -> Option<Tile> {
        let mut visible = self.visible.iter();
        let tile = *visible.find(|t| !self.states.contains_key(*t))?;
        self.states.insert(tile, State::Looking);
        Some(tile)
    }

    /// The next to ask the server for, with those first that there is nothing of
    fn next_to_load(&mut self, now: Instant) -> Vec<Tile> {
        if self.blocked.is_some_and(|until| now < until) {
            return Vec::new();
        }
        let (visible, states) = (&self.visible, &self.states);
        let of = |state| {
            let has = move |t: &&Tile| states.get(*t) == Some(&state);
            visible.iter().filter(has)
        };
        let batch = of(State::Missing).chain(of(State::Old));
        let batch: Vec<Tile> = batch.take(BATCH).copied().collect();
        let loading = batch.iter().map(|t| (*t, State::Loading));
        self.states.extend(loading);
        batch
    }

    /// Those that were asked for, but not answered, can be asked for again.
    fn give_back(&mut self, tile: Tile, was_there: bool) {
        let state = if was_there {
            State::Old
        } else {
            State::Missing
        };
        self.states.insert(tile, state);
    }
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

fn lock(shared: &Shared) -> MutexGuard<'_, Queue> {
    shared.0.lock().expect("nobody panics with it")
}

pub struct Loader {
    shared: Shared,
}

impl Loader {
    /// Without a cache, nothing is ever loaded, as in tests.
    pub fn new(folder: Option<PathBuf>, tell: impl Fn(News) + Clone + Send + 'static) -> Self {
        let shared = Shared::default();
        if let Some(folder) = folder {
            let (one, other) = (shared.clone(), shared.clone());
            let (from, tells) = (folder.clone(), tell.clone());
            std::thread::spawn(move || look(&one, &from, tells));
            std::thread::spawn(move || load(&other, &folder, tell));
        }
        Self { shared }
    }

    /// Returns the number that the news about its tiles have.
    pub fn use_server(&self, server: Server) -> u64 {
        let mut queue = lock(&self.shared);
        if queue.server != server {
            let generation = queue.generation + 1;
            *queue = Queue {
                server,
                generation,
                ..Queue::default()
            };
        }
        queue.generation
    }

    /// These can be seen now. The first ones are the most important.
    pub fn want(&self, visible: Vec<Tile>) {
        let mut queue = lock(&self.shared);
        if queue.visible != visible {
            queue.visible = visible;
            self.shared.1.notify_all();
        }
    }

    /// Its picture isn't in memory any more.
    pub fn forget(&self, tile: Tile) {
        lock(&self.shared).states.remove(&tile);
    }

    /// None of the pictures is.
    pub fn forget_all(&self) {
        let is_there = |state: &State| matches!(state, State::Done | State::Old);
        lock(&self.shared).states.retain(|_, s| !is_there(s));
        self.shared.1.notify_all();
    }

    #[cfg(test)]
    pub fn wanted(&self) -> Vec<Tile> {
        lock(&self.shared).visible.clone()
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
fn look(shared: &Shared, cache: &Path, tell: impl Fn(News)) {
    loop {
        let mut queue = lock(shared);
        let tile = loop {
            match queue.next_to_look() {
                Some(tile) => break tile,
                None => queue = shared.1.wait(queue).expect("nobody panics with it"),
            }
        };
        let (server, generation) = (queue.server.clone(), queue.generation);
        drop(queue);
        let folder = cache::folder_of(cache, &server.url);
        let cached = cache::read(&cache::path(&folder, tile));
        let is_good = cached
            .as_ref()
            .is_some_and(|c| c.facts.until > cache::now());
        let content = cached.and_then(|c| decode(tile, &c.data, &server.kind));
        let mut queue = lock(shared);
        if queue.generation != generation {
            continue;
        }
        let state = match (&content, is_good) {
            (None, _) => State::Missing,
            (Some(_), true) => State::Done,
            (Some(_), false) => State::Old,
        };
        queue.states.insert(tile, state);
        drop(queue);
        if state != State::Done {
            shared.1.notify_all();
        }
        if content.is_some() {
            tell(News::Tile {
                tile,
                generation,
                content,
            });
        }
    }
}

/// Asks the server for tiles.
fn load(shared: &Shared, cache: &Path, tell: impl Fn(News)) {
    let mut had_trouble = false;
    let mut known = None;
    loop {
        let mut queue = lock(shared);
        let tiles = loop {
            let tiles = queue.next_to_load(Instant::now());
            if !tiles.is_empty() {
                break tiles;
            }
            let expect = "nobody panics with it";
            queue = match queue.blocked.take_if(|until| *until <= Instant::now()) {
                Some(_) => queue,
                None => match queue.blocked {
                    Some(until) => {
                        let rest = until.saturating_duration_since(Instant::now());
                        shared.1.wait_timeout(queue, rest).expect(expect).0
                    }
                    None => shared.1.wait(queue).expect(expect),
                },
            };
        };
        let (server, generation) = (queue.server.clone(), queue.generation);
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
            if queue.generation != generation {
                return;
            }
            match answer.trouble() {
                Some(_) => queue.give_back(*tile, old[i].is_some()),
                None => drop(queue.states.insert(*tile, State::Done)),
            }
            drop(queue);
            if content.is_some() || answer == Answer::None {
                tell(News::Tile {
                    tile: *tile,
                    generation,
                    content,
                });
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
        if queue.generation == generation {
            for (i, tile) in tiles.iter().enumerate().filter(|(i, _)| !answered[*i]) {
                queue.give_back(*tile, old[i].is_some());
            }
            queue.blocked = trouble.map(|(time, _)| Instant::now() + time);
        }
        drop(queue);
        let is_lasting = trouble.is_some_and(|(time, _)| time != OFFLINE) && !went_well;
        if trouble.is_some() || had_trouble {
            tell(News::Trouble {
                text: trouble.map_or("", |(_, text)| text),
                generation,
                is_lasting,
            });
        }
        had_trouble = trouble.is_some();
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

/// Text in quotes in a file with settings for curl
pub fn quoted(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn url_of(server: &str, tile: Tile) -> String {
    server
        .replace("{z}", &tile.z.to_string())
        .replace("{x}", &tile.x.to_string())
        .replace("{y}", &tile.y.to_string())
}

/// Everything has to be encrypted, except for what is on this computer.
pub fn schemes(url: &str) -> Option<&'static str> {
    if url.starts_with("https://") {
        return Some("=https");
    }
    let host = url.strip_prefix("http://")?.split('/').next()?;
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    ["localhost", "127.0.0.1", "[::1]"]
        .contains(&name)
        .then_some("=http,https")
}

/// What curl should do, in the format of its settings. It says how each one went at once, with its
/// place in the list, on stderr, as it doesn't wait there until there is more. Nothing if one of them isn't
/// encrypted
fn config(urls: &[String], is_packed: bool, work: &Path, old: &[Option<Facts>]) -> Option<String> {
    let mut all = String::new();
    for (i, (url, old)) in urls.iter().zip(old).enumerate() {
        let scheme = schemes(url)?;
        if i > 0 {
            all += "next\n";
        }
        let file = |kind: &str| quoted(&work.join(format!("{i}.{kind}")).to_string_lossy());
        let lines = [
            "silent".to_owned(),
            "globoff".to_owned(),
            "location".to_owned(),
            "max-redirs = 3".to_owned(),
            "connect-timeout = 10".to_owned(),
            "max-time = 30".to_owned(),
            format!("max-filesize = {LARGEST}"),
            format!("proto = {}", quoted(scheme)),
            format!("proto-redir = {}", quoted(scheme)),
            format!("user-agent = {}", quoted(AGENT)),
            format!("url = {}", quoted(url)),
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
        let facts = old.iter().flat_map(|f| {
            [
                ("If-None-Match", &f.etag),
                ("If-Modified-Since", &f.modified),
            ]
        });
        for (name, value) in facts.filter(|(_, value)| !value.is_empty()) {
            all += &format!("header = {}\n", quoted(&format!("{name}: {value}")));
        }
    }
    Some(all)
}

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
    let child = Command::new("curl")
        // First, so that nobody's settings count
        .args(["-q", "--parallel", "--parallel-max", "4", "--config", "-"])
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
    drop(fs::remove_dir_all(&work));
}

fn read_status(line: &str) -> Option<(usize, u16)> {
    let (i, status) = line.trim().split_once(' ')?;
    Some((i.parse().ok()?, status.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(x: i64) -> Tile {
        Tile { z: 4, x, y: 0 }
    }

    #[test]
    fn what_comes_next() {
        let now = Instant::now();
        let mut queue = Queue {
            visible: (0..12).map(tile).collect(),
            ..Queue::default()
        };
        assert_eq!(queue.next_to_look(), Some(tile(0)));
        assert_eq!(queue.next_to_look(), Some(tile(1)));
        assert!(queue.next_to_load(now).is_empty(), "the cache is first");
        queue.states.insert(tile(0), State::Old);
        for x in 1..12 {
            queue.states.insert(tile(x), State::Missing);
        }
        assert_eq!(queue.next_to_look(), None);
        let batch = queue.next_to_load(now);
        assert_eq!(batch, (1..9).map(tile).collect::<Vec<_>>());
        // The others can't be seen any more.
        queue.visible = vec![tile(0), tile(3), tile(20)];
        assert_eq!(queue.next_to_load(now), [tile(0)]);
        assert!(queue.next_to_load(now).is_empty());

        queue.give_back(tile(3), false);
        queue.blocked = Some(now + OFFLINE);
        assert!(queue.next_to_load(now).is_empty());
        assert_eq!(queue.next_to_load(now + OFFLINE), [tile(3)]);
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
