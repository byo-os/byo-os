//! Plays videos and music.
//!
//! libmpv does the work, see `mpv.rs`. This is the window around it, and the `media-player` object
//! that others see, such as the menu bar and the keys of a keyboard.

mod draw;
mod mpv;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::types;
use mpv::{Event, Mpv};

const APP: &str = "org.byo.Player";

/// Of the window, until there is a video
const SIZE: (f64, f64) = (720.0, 440.0);

/// How long the controls stay after the pointer was moved
const REST: Duration = Duration::from_millis(2500);

/// What is said about these, all the time
const WATCHED: [&str; 14] = [
    "pause",
    "duration",
    "time-pos",
    "media-title",
    "metadata/by-key/artist",
    "metadata/by-key/album",
    "volume",
    "mute",
    "speed",
    "playlist-pos",
    "dwidth",
    "dheight",
    "current-tracks/video/albumart",
    "loop-file",
];

/// The largest video that is drawn as it is. Others are made smaller.
const MOST: f64 = 3840.0;

enum Input {
    Commands(Vec<Command>),
    Player(Event),
    End,
}

impl From<Event> for Input {
    fn from(event: Event) -> Self {
        Self::Player(event)
    }
}

/// What does the work. Tests have none.
trait Engine {
    fn command(&self, words: &[&str]);
    fn get(&self, name: &str) -> Option<String>;
    fn resize(&self, size: (u32, u32));
    fn release(&self, frame: u64);
}

impl Engine for Arc<Mpv> {
    fn command(&self, words: &[&str]) {
        Mpv::command(self, words);
    }
    fn get(&self, name: &str) -> Option<String> {
        Mpv::get(self, name)
    }
    fn resize(&self, size: (u32, u32)) {
        self.frames().resize(size);
    }
    fn release(&self, frame: u64) {
        self.frames().release(frame);
    }
}

/// Sound or subtitles in a language
#[derive(Debug, Clone, PartialEq)]
struct Track {
    kind: String,
    id: String,
    label: String,
    is_chosen: bool,
}

/// What plays, and how
#[derive(Debug, Clone, PartialEq)]
struct Playing {
    title: String,
    artist: String,
    album: String,
    duration: f64,
    position: f64,
    is_paused: bool,
    volume: f64,
    is_mute: bool,
    speed: f64,
    /// Without zoom. Zero if there is only sound.
    video: (f64, f64),
    /// It is a picture of an album.
    is_cover: bool,
    repeats: bool,
    tracks: Vec<Track>,
    error: Option<String>,
}

impl Default for Playing {
    fn default() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            duration: 0.0,
            position: 0.0,
            is_paused: false,
            volume: 100.0,
            is_mute: false,
            speed: 1.0,
            video: (0.0, 0.0),
            is_cover: false,
            repeats: false,
            tracks: Vec::new(),
            error: None,
        }
    }
}

struct Player<E> {
    out: SharedOut,
    engine: E,
    files: Vec<String>,
    at: usize,
    playing: Playing,
    is_open: bool,
    is_asking: bool,
    /// The space for the video
    space: (f64, f64),
    /// How large the window may be
    largest: (f64, f64),
    /// The window has the size of the video, or someone has chosen another one.
    is_sized: bool,
    is_full: bool,
    has_list: bool,
    range: (usize, usize),
    /// When someone last moved the pointer, and whether the controls are there
    moved: Instant,
    is_over: bool,
    has_controls: bool,
    /// The slider is being dragged.
    is_seeking: bool,
    /// When the position was last shown
    told: f64,
    screen: Parts,
    menus: Parts,
    items: Parts,
    list: bool,
    /// Others have to know what has changed.
    tells: bool,
}

/// What is shown as the title if a file doesn't say it
fn name_of(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or(file);
    let name = name.rsplit_once('.').map_or(name, |(name, _)| name);
    match file.contains("://") {
        true => byo_kit::uri::decode(name),
        false => name.to_owned(),
    }
}

/// `1:02:03`
fn time(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// All that can be played in a folder, or the file itself
fn files_in(path: &str) -> Vec<String> {
    let folder = Path::new(path);
    if !folder.is_dir() {
        return vec![path.to_owned()];
    }
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = entries.map(|e| e.path()).collect();
    found.retain(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let kind = types::by_name(&name).unwrap_or_default();
        kind.starts_with("video/") || kind.starts_with("audio/")
    });
    let mut found: Vec<String> = found
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    found.sort_by(|a, b| byo_kit::find::compare_names(a, b));
    found
}

impl<E> Player<E> {
    /// The list of files is shown.
    fn has_side(&self) -> bool {
        self.has_list && self.files.len() > 1 && !self.is_full
    }

    fn has_video(&self) -> bool {
        let video = self.playing.video;
        video.0 > 0.0 && video.1 > 0.0 && !self.playing.is_cover
    }
}

impl<E: Engine> Player<E> {
    fn new(out: SharedOut, engine: E) -> Self {
        out.batch(|em| em.upsert("app", "main", &[val("app-id", APP)]));
        Self {
            out,
            engine,
            files: Vec::new(),
            at: 0,
            playing: Playing::default(),
            is_open: false,
            is_asking: false,
            space: (0.0, 0.0),
            largest: (1200.0, 680.0),
            is_sized: false,
            is_full: false,
            has_list: false,
            range: (0, 0),
            moved: Instant::now(),
            is_over: false,
            has_controls: true,
            is_seeking: false,
            told: 0.0,
            screen: Parts::default(),
            menus: Parts::default(),
            items: Parts::default(),
            list: false,
            tells: true,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    /// Play these instead of what there is.
    fn open(&mut self, files: impl Iterator<Item = String>) {
        let files: Vec<_> = files.flat_map(|f| files_in(&f)).collect();
        if files.is_empty() {
            return;
        }
        if !self.is_open {
            self.is_open = true;
            self.page(draw::window);
        }
        self.has_list = files.len() > 1;
        self.is_sized = false;
        self.items.clear();
        self.files = files;
        self.play(0);
    }

    fn play(&mut self, at: usize) {
        let Some(file) = self.files.get(at) else {
            return;
        };
        self.at = at;
        self.told = 0.0;
        self.playing = Playing {
            title: name_of(file),
            volume: self.playing.volume,
            is_mute: self.playing.is_mute,
            speed: self.playing.speed,
            repeats: self.playing.repeats,
            // Until it is known, it stays how it is.
            video: self.playing.video,
            is_cover: self.playing.is_cover,
            ..Playing::default()
        };
        self.engine.command(&["write-watch-later-config"]);
        self.engine.command(&["loadfile", file, "replace"]);
        self.engine.command(&["set", "pause", "no"]);
        self.moved = Instant::now();
        let path = val("path", &**file);
        self.page(|page| page.patch("app-window", "w", &[path]));
        self.draw();
    }

    fn ask(&mut self) {
        self.is_asking = true;
        let mut props = vec![
            val("mode", "open"),
            flag("multiple"),
            val(
                "filters",
                "Videos and music:*.mp4 *.mkv *.webm *.mov *.avi *.mpg *.mpeg *.ogv *.ts *.m4v \
                 *.wmv *.flv *.3gp *.mp3 *.m4a *.m4b *.flac *.ogg *.oga *.opus *.wav *.aac *.wma \
                 *.aiff *.ape *.wv;All:*",
            ),
        ];
        props.extend(self.is_open.then(|| val("parent", "w")));
        self.page(|page| page.put("file-dialog", "ask", &props));
    }

    fn close(&mut self) {
        // So that it goes on there the next time.
        self.engine.command(&["write-watch-later-config"]);
        self.engine.command(&["stop"]);
        self.is_open = false;
        self.files.clear();
        self.page(|page| {
            page.remove("media-player", "player");
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        self.screen.clear();
        self.menus.clear();
        self.items.clear();
        self.list = false;
    }

    /// Something from the menu, the controls, a key, or another program. Returns whether there is
    /// such a thing.
    fn act(&mut self, name: &str) -> bool {
        let set = |name: &str, value: &str| self.engine.command(&["set", name, value]);
        let seek = |by: &str| self.engine.command(&["seek", by, "relative+exact"]);
        let p = &self.playing;
        match name {
            "play-pause" if self.is_over => {
                self.play(self.at);
            }
            "play-pause" => set("pause", if p.is_paused { "no" } else { "yes" }),
            "play" => set("pause", "no"),
            "pause" => set("pause", "yes"),
            "stop" => {
                set("pause", "yes");
                self.engine.command(&["seek", "0", "absolute"]);
            }
            "next" if self.at + 1 < self.files.len() => self.play(self.at + 1),
            // As everywhere, it goes to the beginning first.
            "previous" if p.position > 4.0 || self.at == 0 => {
                self.engine.command(&["seek", "0", "absolute"]);
            }
            "previous" => self.play(self.at - 1),
            "next" => {}
            "forward" => seek("10"),
            "back" => seek("-10"),
            "forward-short" => seek("5"),
            "back-short" => seek("-5"),
            "forward-long" => seek("60"),
            "back-long" => seek("-60"),
            "frame" => self.engine.command(&["frame-step"]),
            "frame-back" => self.engine.command(&["frame-back-step"]),
            "faster" => set("speed", &format!("{:.2}", (p.speed + 0.25).min(4.0))),
            "slower" => set("speed", &format!("{:.2}", (p.speed - 0.25).max(0.25))),
            "normal" => set("speed", "1"),
            "repeat" => set("loop-file", if p.repeats { "no" } else { "inf" }),
            "louder" => self.set_volume(p.volume + 5.0),
            "quieter" => self.set_volume(p.volume - 5.0),
            "mute" => set("mute", if p.is_mute { "no" } else { "yes" }),
            "subtitles" => self.engine.command(&["cycle", "sub"]),
            "no-subtitles" => set("sid", "no"),
            "full" => {
                let message = if self.is_full {
                    "unfullscreen"
                } else {
                    "fullscreen"
                };
                self.page(|page| page.message(message, "w", &[]));
            }
            "size" => {
                if self.is_full {
                    self.page(|page| page.message("unfullscreen", "w", &[]));
                }
                self.fit_window(1.0);
            }
            "list" => {
                self.has_list = !self.has_list;
                self.draw();
            }
            "open" => self.ask(),
            "close" => self.close(),
            _ => match name.split_once('-') {
                Some(("audio", id)) => set("aid", id),
                Some(("sub", id)) => set("sid", id),
                _ => return false,
            },
        }
        self.moved = Instant::now();
        true
    }

    fn set_volume(&self, volume: f64) {
        let volume = format!("{:.0}", volume.clamp(0.0, 100.0));
        self.engine.command(&["set", "volume", &volume]);
        self.engine.command(&["set", "mute", "no"]);
    }

    /// Make the window as large as the video, or as large as fits.
    fn fit_window(&mut self, most: f64) {
        let (width, height) = self.playing.video;
        if !self.has_video() {
            return;
        }
        let list = if self.has_list { draw::LIST } else { 0.0 };
        // Leave a bit of the desktop around it.
        let (space_width, space_height) = (self.largest.0 * 0.9 - list, self.largest.1 * 0.9);
        let scale = (space_width / width).min(space_height / height).min(most);
        let size = [
            val("width", format!("{:.0}", (width * scale + list).max(420.0))),
            val("height", format!("{:.0}", (height * scale).max(240.0))),
        ];
        self.page(|page| page.patch("app-window", "w", &size));
    }

    fn player_event(&mut self, event: Event) {
        if !self.is_open {
            return;
        }
        match event {
            Event::Loaded => {
                self.is_over = false;
                self.read_tracks();
            }
            Event::Ended(Some(error)) => {
                self.playing.error = Some(error);
                self.playing.video = (0.0, 0.0);
            }
            Event::Ended(None) => return,
            Event::Changed(name, value) => {
                if !self.changed(&name, value) {
                    return;
                }
            }
        }
        self.draw();
    }

    /// Returns whether to show it.
    fn changed(&mut self, name: &str, value: Option<String>) -> bool {
        let text = value.unwrap_or_default();
        let number: f64 = text.parse().unwrap_or(0.0);
        let is_on = text == "yes";
        let p = &mut self.playing;
        let before = p.clone();
        match name {
            "pause" => p.is_paused = is_on,
            "duration" => p.duration = number,
            "time-pos" => {
                p.position = number;
                // It changes with every frame.
                let has_moved = (number - self.told).abs() >= 0.5;
                if !has_moved || self.is_seeking {
                    return false;
                }
                let has_jumped = (number - self.told).abs() > 2.0;
                self.told = number;
                self.tells |= has_jumped;
                return true;
            }
            "media-title" if !text.is_empty() => {
                let file = self.files.get(self.at).map_or("", String::as_str);
                // Without a title, it is the name of the file.
                let is_name = file.ends_with(&text);
                p.title = if is_name { name_of(file) } else { text };
            }
            "metadata/by-key/artist" => p.artist = text,
            "metadata/by-key/album" => p.album = text,
            "volume" => p.volume = number,
            "mute" => p.is_mute = is_on,
            "speed" => p.speed = number,
            "loop-file" => p.repeats = !text.is_empty() && text != "no",
            "dwidth" => p.video.0 = number,
            "dheight" => p.video.1 = number,
            "current-tracks/video/albumart" => p.is_cover = is_on,
            "eof-reached" => {
                if is_on && self.at + 1 < self.files.len() {
                    self.play(self.at + 1);
                    return false;
                }
                self.is_over = is_on;
                self.tells = true;
                return true;
            }
            _ => return false,
        }
        if *p == before {
            return false;
        }
        self.tells = true;
        if p.video != before.video && p.video.0 > 0.0 && p.video.1 > 0.0 {
            let scale = (MOST / p.video.0.max(p.video.1)).min(1.0);
            let side = |side: f64| ((side * scale).round() as u32).max(2);
            self.engine.resize((side(p.video.0), side(p.video.1)));
            if !std::mem::replace(&mut self.is_sized, true) {
                self.fit_window(f64::INFINITY.min(1.5));
            }
        }
        true
    }

    fn read_tracks(&mut self) {
        let get = |name: String| self.engine.get(&name).unwrap_or_default();
        let count = get("track-list/count".into()).parse().unwrap_or(0);
        let tracks = (0..count).map(|i| {
            let get = |name: &str| get(format!("track-list/{i}/{name}"));
            let (id, title, language) = (get("id"), get("title"), get("lang"));
            let label = match (title.is_empty(), language.is_empty()) {
                (true, true) => format!("Track {id}"),
                (true, false) => language,
                (false, true) => title,
                (false, false) => format!("{title} ({language})"),
            };
            Track {
                kind: get("type"),
                id,
                label,
                is_chosen: get("selected") == "yes",
            }
        });
        self.playing.tracks = tracks.filter(|t| t.kind != "video").collect();
    }

    /// Tell others what plays.
    fn tell(&self) {
        let p = &self.playing;
        let status = match p.is_paused || self.is_over {
            true => "paused",
            false => "playing",
        };
        let mut can = vec!["play", "pause", "seek", "raise", "previous"];
        can.extend((self.at + 1 < self.files.len()).then_some("next"));
        let ms = |seconds: f64| format!("{:.0}", seconds * 1000.0);
        let mut props = vec![
            val("app", "Player"),
            val("app-id", APP),
            val("title", &*p.title),
            val("status", status),
            val("duration", ms(p.duration)),
            val("position", ms(p.position)),
            val("can", can.join(" ")),
            val("volume", format!("{:.2}", p.volume / 100.0)),
        ];
        for (name, text) in [("artist", &p.artist), ("album", &p.album)] {
            props.extend((!text.is_empty()).then(|| val(name, &**text)));
        }
        if p.speed != 1.0 {
            props.push(val("rate", p.speed.to_string()));
        }
        self.out
            .batch(|em| em.upsert("media-player", "player", &props));
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
            if std::mem::take(&mut self.tells) {
                self.tell();
            }
        }
    }

    /// Hide the controls once nobody has moved the pointer for a while. Returns how long to wait.
    fn tick(&mut self) -> Duration {
        let is_quiet = self.has_video() && !self.playing.is_paused && !self.is_over;
        let rest = self.moved.elapsed();
        let has_controls = !is_quiet || self.is_seeking || rest < REST;
        if has_controls != self.has_controls {
            self.has_controls = has_controls;
            self.draw();
        }
        match has_controls && is_quiet && self.is_open {
            true => REST.saturating_sub(rest).max(Duration::from_millis(50)),
            false => Duration::from_secs(3600),
        }
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Message { kind, props, .. } if kind.as_str() == "release" => {
                let frame = number(&props, "frame").unwrap_or(0.0);
                self.engine.release(frame as u64);
            }
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                if kind.as_str() == "quit" && id == "main" {
                    self.engine.command(&["write-watch-later-config"]);
                    return false;
                }
                return self.is_open || self.is_asking;
            }
            _ => {}
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match (id, kind) {
            ("main", "open") => {
                let paths = get(props, "paths").unwrap_or_default().lines();
                let url = get(props, "url").map(str::to_owned);
                self.open(paths.map(str::to_owned).chain(url));
            }
            ("main", "activate") if !self.is_open => self.ask(),
            ("main", _) => return false,
            ("player", "activate") => self.page(|page| page.message("activate", "w", &[])),
            ("player", "seek") => {
                let to = number(props, "position").unwrap_or(0.0) / 1000.0;
                self.engine
                    .command(&["seek", &format!("{to:.3}"), "absolute"]);
            }
            ("player", "set-volume") => {
                self.set_volume(number(props, "volume").unwrap_or(1.0) * 100.0);
            }
            ("player", kind) => return self.act(kind),
            ("w", "close") => self.close(),
            ("w", "configure") => {
                self.is_full = get(props, "mode") == Some("fullscreen");
                if let (Some(width), Some(height)) =
                    (number(props, "max-width"), number(props, "max-height"))
                {
                    self.largest = (width, height);
                }
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", "w", &size));
                }
            }
            ("w", "activate") => self.page(|page| page.focus("body", seat)),
            ("stage", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                self.space = (side("width"), side("height"));
                self.draw();
            }
            ("stage", "pointermove") => self.moved = Instant::now(),
            ("stage", "pointerleave") => {
                self.moved = Instant::now().checked_sub(REST).unwrap_or(self.moved);
            }
            ("stage", "click") => {
                self.act("play-pause");
                self.page(|page| page.focus("body", seat));
            }
            ("stage", "dblclick") => {
                // The first click has already changed that.
                self.act("play-pause");
                self.act("full");
            }
            ("body", "keydown") => return self.key(props),
            ("seek", "input") => {
                self.is_seeking = true;
                let to = number(props, "value").unwrap_or(0.0);
                self.playing.position = to;
                self.engine
                    .command(&["seek", &format!("{to:.2}"), "absolute+keyframes"]);
                self.draw();
            }
            ("seek", "change") => {
                self.is_seeking = false;
                self.moved = Instant::now();
                let to = number(props, "value").unwrap_or(0.0);
                self.engine
                    .command(&["seek", &format!("{to:.2}"), "absolute+exact"]);
            }
            ("loud", _) => self.set_volume(number(props, "value").unwrap_or(100.0)),
            ("list", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("list", "open") => self.play(number(props, "index").unwrap_or(0.0) as usize),
            ("ask", "select" | "close") => {
                self.is_asking = false;
                self.page(|page| page.remove("file-dialog", "ask"));
                let paths = get(props, "paths").unwrap_or_default().lines();
                self.open(paths.map(str::to_owned));
            }
            _ => match (id.strip_prefix("do-"), id.strip_prefix("menu-"), kind) {
                (Some(name), _, "pointerdown") => {
                    let name = name.to_owned();
                    return self.act(&name);
                }
                (_, Some(name), "activate") => {
                    let name = name.to_owned();
                    let is_track = name.starts_with("audio-") || name.contains("sub");
                    let was_there = self.act(&name);
                    if is_track {
                        self.choose_track(&name);
                    }
                    return was_there;
                }
                _ => return false,
            },
        }
        true
    }

    /// Show what was chosen in the menu, which is only read anew for the next file.
    fn choose_track(&mut self, name: &str) {
        let (kind, id) = name.split_once('-').unwrap_or((name, ""));
        let kind = if name == "no-subtitles" { "sub" } else { kind };
        let tracks = self.playing.tracks.iter_mut();
        tracks
            .filter(|t| t.kind == kind)
            .for_each(|t| t.is_chosen = t.id == id);
        self.draw();
    }

    fn key(&mut self, props: &[Prop]) -> bool {
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let found =
            items.find(|(_, _, keys)| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props));
        if let Some((name, ..)) = found {
            return self.act(name);
        }
        if ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        let is_long = has(props, "mod-shift");
        let name = match get(props, "key").unwrap_or_default() {
            "k" | "Enter" => "play-pause",
            "ArrowRight" if is_long => "forward-long",
            "ArrowLeft" if is_long => "back-long",
            "ArrowRight" => "forward-short",
            "ArrowLeft" => "back-short",
            "l" => "forward",
            "j" => "back",
            "ArrowUp" => "louder",
            "ArrowDown" => "quieter",
            "m" => "mute",
            "f" | "F11" => "full",
            "s" => "subtitles",
            "n" => "next",
            "p" => "previous",
            "." => "frame",
            "," => "frame-back",
            "]" => "faster",
            "[" => "slower",
            "Escape" if self.is_full => "full",
            _ => return false,
        };
        self.act(name)
    }
}

/// The options of libmpv
fn options(state: &str) -> Vec<(&'static str, &str)> {
    vec![
        ("config", "no"),
        ("terminal", "no"),
        ("vo", "libmpv"),
        // With the GPU, if it can.
        ("hwdec", "auto-copy"),
        ("audio-client-name", "Player"),
        ("audio-fallback-to-null", "yes"),
        ("keep-open", "yes"),
        ("idle", "yes"),
        ("osd-level", "0"),
        ("osc", "no"),
        ("ytdl", "no"),
        ("sub-auto", "fuzzy"),
        ("audio-display", "embedded-first"),
        ("watch-later-dir", state),
        ("watch-later-options", "start,aid,sid"),
    ]
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let out = SharedOut::new(io::stdout());
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state");
    let state = state.unwrap_or_else(home).join("byo-os/player");
    let mpv = match Mpv::new(&options(&state.to_string_lossy())) {
        Ok(mpv) => Arc::new(mpv),
        Err(e) => {
            tracing::error!("{e}");
            let props = [
                val("app", "Player"),
                val("summary", "Nothing can be played"),
                val("body", &*e),
            ];
            out.batch(|em| em.upsert("notification", "note", &props));
            // Those who show it need the object for a while.
            std::thread::sleep(Duration::from_secs(8));
            std::process::exit(1);
        }
    };
    let (sender, inputs) = mpsc::channel();
    let mut watched = WATCHED.to_vec();
    watched.push("eof-reached");
    mpv.listen(&watched, sender.clone());
    mpv.draw(out.clone(), "video");
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    let mut player = Player::new(out, mpv);
    let args = std::env::args().skip(1);
    let files: Vec<String> = args
        .map(|arg| match arg.contains("://") {
            true => arg,
            false => std::path::absolute(&arg).map_or(arg, |p| p.to_string_lossy().into_owned()),
        })
        .collect();
    match files.is_empty() {
        true => player.ask(),
        false => player.open(files.into_iter()),
    }
    loop {
        let wait = player.tick();
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => {
                if !commands.into_iter().all(|c| player.command(c)) {
                    break;
                }
            }
            Ok(Input::Player(event)) => player.player_event(event),
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // It writes down where it was.
    std::thread::sleep(Duration::from_millis(50));
    std::process::exit(0);
}

#[cfg(test)]
mod tests;
