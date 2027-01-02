//! What the platform plays: AVPlayer on iOS, and MediaPlayer on Android, where there is no libmpv. See “Players” in
//! `platforms/WIDGETS.md`. It gets the same words as libmpv, and what it says is turned into those of libmpv, so nothing else has to know.

use std::cell::RefCell;
use std::path::PathBuf;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::props::{get, has, number};
use byo_kit::tr;

use crate::mpv::Event;
use crate::view::{Engine, Light};

/// How many files we know a position of
const KEPT: usize = 200;
/// How far one picture is, as nobody says how many there are
const PICTURE: f64 = 1.0 / 25.0;

/// What the platform has to do
#[derive(Debug, Clone)]
struct Wanted {
    source: String,
    /// Counts what was opened, so that the same file can be opened again, and nobody is told about the one before.
    opened: u64,
    start: f64,
    is_playing: bool,
    /// Up to 1
    volume: f64,
    is_mute: bool,
    speed: f64,
    repeats: bool,
    /// How often it had to go somewhere, and where to
    seek: (u64, f64),
    /// Files go on where they were.
    resumes: bool,
    /// The platform has said what is in it.
    is_loaded: bool,
    position: f64,
}

pub struct Hosted {
    /// What the others call the object, with our name
    name: String,
    wanted: RefCell<Wanted>,
    tell: Box<dyn Fn(Event)>,
    /// Where files were, one per line: seconds, a tab, and the path
    places: PathBuf,
}

fn changed(name: &str, value: impl ToString) -> Event {
    Event::Changed(name.to_owned(), Some(value.to_string()))
}

fn yes(is_on: bool) -> &'static str {
    if is_on { "yes" } else { "no" }
}

impl Hosted {
    pub fn new(name: String, places: PathBuf, tell: impl Fn(Event) + 'static) -> Self {
        let wanted = Wanted {
            source: String::new(),
            opened: 0,
            start: 0.0,
            is_playing: false,
            volume: 1.0,
            is_mute: false,
            speed: 1.0,
            repeats: false,
            seek: (0, 0.0),
            resumes: false,
            is_loaded: false,
            position: 0.0,
        };
        Self {
            name,
            wanted: RefCell::new(wanted),
            tell: Box::new(tell),
            places,
        }
    }

    fn places(&self) -> Vec<(f64, String)> {
        let all = std::fs::read_to_string(&self.places).unwrap_or_default();
        let lines = all.lines().filter_map(|line| {
            let (position, path) = line.split_once('\t')?;
            Some((position.parse().ok()?, path.to_owned()))
        });
        lines.collect()
    }

    /// Where a file was, which is only for the next time. Without a position, it is forgotten.
    fn keep(&self, path: &str, position: Option<f64>) -> Option<f64> {
        let mut all = self.places();
        let at = all.iter().position(|(_, p)| p == path);
        let old = at.map(|at| all.remove(at).0);
        // A line can't have another one in it.
        let is_plain = !path.contains('\n');
        all.extend(position.filter(|_| is_plain).map(|p| (p, path.to_owned())));
        if old.is_none() && position.is_none() {
            return None;
        }
        let lines = all.iter().skip(all.len().saturating_sub(KEPT));
        let text: String = lines
            .map(|(at, path)| format!("{at:.3}\t{path}\n"))
            .collect();
        if let Err(e) = byo_kit::files::store(&self.places, text.as_bytes()) {
            tracing::warn!("can't write down where files were: {e}");
        }
        old
    }

    fn set(&self, name: &str, value: &str) {
        let mut wanted = self.wanted.borrow_mut();
        let number = value.parse::<f64>();
        match (name, number) {
            ("pause", _) => wanted.is_playing = value != "yes",
            ("mute", _) => wanted.is_mute = value == "yes",
            ("loop-file", _) => wanted.repeats = value != "no",
            ("resume-playback", _) => wanted.resumes = value == "yes",
            ("start", number) => wanted.start = number.unwrap_or(0.0),
            ("volume", Ok(volume)) => wanted.volume = (volume / 100.0).clamp(0.0, 1.0),
            ("speed", Ok(speed)) => wanted.speed = speed,
            // There is only one sound, and no subtitles of ours.
            _ => return,
        }
        drop(wanted);
        if !matches!(name, "resume-playback" | "start") {
            (self.tell)(changed(name, value));
        }
    }

    fn open(&self, path: &str) {
        let resumes = self.wanted.borrow().resumes;
        let old = resumes.then(|| self.keep(path, None)).flatten();
        let mut wanted = self.wanted.borrow_mut();
        path.clone_into(&mut wanted.source);
        wanted.opened += 1;
        if wanted.start == 0.0 {
            wanted.start = old.unwrap_or(0.0);
        }
        wanted.position = wanted.start;
        wanted.is_loaded = false;
    }

    fn go_to(&self, position: f64) {
        let mut wanted = self.wanted.borrow_mut();
        wanted.seek = (wanted.seek.0 + 1, position.max(0.0));
        wanted.position = position.max(0.0);
        drop(wanted);
        (self.tell)(changed("eof-reached", "no"));
    }
}

impl Engine for Hosted {
    fn command(&self, words: &[&str]) {
        let position = self.wanted.borrow().position;
        match words {
            ["set", name, value] => self.set(name, value),
            ["loadfile", path, ..] => self.open(path),
            ["stop"] => self.wanted.borrow_mut().source.clear(),
            ["seek", to, how] => {
                let to = to.parse().unwrap_or(0.0);
                let is_relative = how.starts_with("relative");
                self.go_to(if is_relative { position + to } else { to });
            }
            ["frame-step"] => self.go_to(position + PICTURE),
            ["frame-back-step"] => self.go_to(position - PICTURE),
            ["write-watch-later-config"] => {
                let source = self.wanted.borrow().source.clone();
                self.keep(&source, Some(position));
            }
            _ => {}
        }
    }

    // The platform draws the video by itself.
    fn resize(&self, _: (u32, u32)) {}
    fn release(&self, _: u64) {}
    fn show_light(&self, _: Option<Light>) {}

    fn player(&self) -> Option<(String, Vec<Prop>)> {
        let wanted = self.wanted.borrow();
        let mut props = vec![
            val("source", &*wanted.source),
            val("opened", wanted.opened.to_string()),
            val("start", format!("{:.3}", wanted.start)),
            val("volume", format!("{:.2}", wanted.volume)),
            val("speed", format!("{:.2}", wanted.speed)),
            val("seek", format!("{} {:.3}", wanted.seek.0, wanted.seek.1)),
        ];
        let flags = [
            ("playing", wanted.is_playing),
            ("muted", wanted.is_mute),
            ("loop", wanted.repeats),
        ];
        props.extend(flags.into_iter().filter(|f| f.1).map(|f| flag(f.0)));
        Some((self.name.clone(), props))
    }

    fn heard(&self, props: &[Prop]) -> Vec<Event> {
        let mut wanted = self.wanted.borrow_mut();
        // It was about the file before.
        if get(props, "opened") != Some(&*wanted.opened.to_string()) || wanted.source.is_empty() {
            return Vec::new();
        }
        let state = get(props, "state").unwrap_or_default();
        if state == "error" {
            let error = match get(props, "error") {
                Some("network") => tr!("no connection"),
                _ => tr!("unsupported format"),
            };
            return vec![Event::Ended(Some(error.to_string()))];
        }
        let mut events = Vec::new();
        if !std::mem::replace(&mut wanted.is_loaded, true) {
            events.push(Event::Loaded(Vec::new(), Vec::new()));
        }
        let names = [
            ("duration", "duration"),
            ("width", "dwidth"),
            ("height", "dheight"),
            ("title", "media-title"),
            ("artist", "metadata/by-key/artist"),
            ("album", "metadata/by-key/album"),
            ("position", "time-pos"),
        ];
        for (theirs, ours) in names {
            events.extend(get(props, theirs).map(|value| changed(ours, value)));
        }
        if let Some(position) = number(props, "position") {
            wanted.position = position;
        }
        // Others can pause it, too, such as a call.
        if has(props, "playing") {
            wanted.is_playing = get(props, "playing") != Some("false");
        }
        if state == "ended" {
            wanted.is_playing = false;
            events.push(changed("eof-reached", "yes"));
        }
        events.push(changed("pause", yes(!wanted.is_playing)));
        events
    }
}
