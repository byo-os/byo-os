//! Records speech and sound, and keeps it: a list of recordings, which can be listened to, cut and given to
//! others.

mod draw;
mod export;
mod library;
mod record;
mod settings;
mod undo;
mod wav;
mod wave;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use byo::{Command, Prop, mime};
use byo_capture::sound::{self, Choice};
use byo_kit::device;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::tr;
use byo_kit::{context, routes, share, trash, uri};

use crate::library::Recording;
use crate::record::{Quality, Recorder, Said};
use crate::undo::Step;
use crate::wave::{End, Selection};

const APP: &str = "org.byo.AudioRecorder";

const TYPES: [&str; 4] = [
    "audio/wav",
    "text/uri-list",
    "x-special/gnome-copied-files",
    "text/plain",
];

/// How many bars the wave of a recording has
const BARS: usize = 120;

/// What takes longer than this has a task.
const LONG: Duration = Duration::from_secs(1);

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    /// The orchestrator has gone.
    Gone,
    Said(Said),
    Inputs(Vec<sound::Input>),
    Peaks(PathBuf, Vec<f32>),
    /// The one with this path was cut to this part, and where the whole one is now. It may be done again.
    Cut(PathBuf, Selection, bool, Result<PathBuf, String>),
    /// The one with this number
    Exported(u64, Result<(), String>),
}

/// What is being recorded
struct Live {
    recorder: Recorder,
    /// The microphone has answered.
    has_begun: bool,
    is_paused: bool,
    is_silent: bool,
    /// It was stopped, and is about to be in the list.
    is_done: bool,
    seconds: f64,
    /// How many bars there were
    bars: u64,
}

/// What someone listens to, or could
#[derive(Default)]
struct Playing {
    /// In the ID of its `media-view`
    number: u64,
    is_playing: bool,
    /// In seconds
    position: f64,
    /// It isn't where it would be by itself, so nothing should move there.
    has_jumped: bool,
    /// It can't be played, and why
    error: String,
}

/// What the pointer has of the wave
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Position,
    End(End),
}

struct Export {
    number: u64,
    name: String,
    since: Instant,
    has_task: bool,
}

struct App {
    out: SharedOut,
    sender: Sender<Input>,
    /// What others know us as
    client: String,
    folder: PathBuf,
    /// The one of the app, if no other was chosen
    own_folder: PathBuf,
    settings: Settings,
    is_open: bool,
    /// The window is closed once everything is saved.
    is_closing: bool,
    recordings: Vec<Recording>,
    chosen: Option<PathBuf>,
    live: Option<Live>,
    playing: Playing,
    /// Those of what is chosen, once they are known
    peaks: Vec<f32>,
    selection: Option<Selection>,
    /// It is being cut.
    is_cutting: bool,
    held: Option<Held>,
    /// What can be undone
    history: undo::History,
    /// What went wrong, until something else is done
    problem: String,
    inputs: Vec<sound::Input>,
    exports: Vec<Export>,
    /// What each field for a title is about, by the number in its ID
    titles: HashMap<u64, PathBuf>,
    /// By the ID of the `clipboard` or `drag`
    given: HashMap<String, PathBuf>,
    /// Begin to record as soon as the settings are there.
    records: bool,
    clip: Option<String>,
    width: f64,
    wave_width: f64,
    range: (usize, usize),
    next: u64,
    now: Instant,
    bar: Parts,
    side: Parts,
    empty: Parts,
    items: Parts,
    stage: Parts,
    rows: Parts,
    wave: Parts,
    menus: Parts,
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, id)| id)
}

impl App {
    fn new(out: SharedOut, sender: Sender<Input>, client: String, folder: PathBuf) -> Self {
        Self {
            out,
            sender,
            client,
            own_folder: folder.clone(),
            folder,
            settings: Settings::new(
                byo_kit::here!(),
                settings::DOMAIN,
                APP,
                byo_kit::tr_later!("Audio Recorder"),
                &settings::CARDS,
            ),
            is_open: false,
            is_closing: false,
            recordings: Vec::new(),
            chosen: None,
            live: None,
            playing: Playing::default(),
            peaks: Vec::new(),
            selection: None,
            is_cutting: false,
            held: None,
            history: undo::History::default(),
            problem: String::new(),
            inputs: Vec::new(),
            exports: Vec::new(),
            titles: HashMap::new(),
            given: HashMap::new(),
            records: false,
            clip: None,
            width: 0.0,
            wave_width: 0.0,
            range: (0, 0),
            next: 0,
            now: Instant::now(),
            bar: Parts::default(),
            side: Parts::default(),
            empty: Parts::default(),
            items: Parts::default(),
            stage: Parts::default(),
            rows: Parts::default(),
            wave: Parts::default(),
            menus: Parts::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        let recovered = library::recover(&self.folder);
        self.recordings = library::list(&self.folder);
        self.out.batch(|em| em.observe("clipboard"));
        self.page(|page| {
            page.put("app", "main", &[val("app-id", APP)]);
            draw::window(page);
        });
        self.settings.start(&self.out);
        byo_kit::formats::observe(&self.out);
        self.show_recovered(&recovered);
        let sender = self.sender.clone();
        std::thread::spawn(move || drop(sender.send(Input::Inputs(sound::inputs()))));
        self.draw();
    }

    fn show_recovered(&mut self, recovered: &[PathBuf]) {
        if let Some(path) = recovered.first() {
            self.problem = tr!(
                "This recording was interrupted and has been recovered. It includes everything \
                            up to the interruption."
            )
            .to_owned();
            self.choose(Some(path.clone()));
        }
    }

    /// Something is set to another value.
    fn set(&mut self, key: &str) {
        if key == "folder" {
            let new = self.settings.folder(key);
            let new = new.unwrap_or_else(|| self.own_folder.clone());
            // What is recorded now stays where it is, and the others come after it.
            if new != self.folder {
                self.folder = new;
                if self.live.is_none() {
                    let recovered = library::recover(&self.folder);
                    self.reload();
                    self.choose(None);
                    self.show_recovered(&recovered);
                }
            }
        }
        self.draw();
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn current(&self) -> Option<&Recording> {
        let chosen = self.chosen.as_ref()?;
        self.recordings.iter().find(|r| r.path == *chosen)
    }

    fn reload(&mut self) {
        self.recordings = library::list(&self.folder);
    }

    // -- One of them --------------------------------------------------------------------

    fn route(&self) -> String {
        let name = self.chosen.as_deref().and_then(Path::file_name);
        let name = name.map(|name| name.to_string_lossy());
        let parts = name.iter().flat_map(|name| ["recordings", name]);
        routes::of(parts)
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let path = match parts.as_slice() {
            [] => None,
            ["recordings", name] => {
                let is_it = |r: &&Recording| r.path.file_name().is_some_and(|n| n == *name);
                let Some(recording) = self.recordings.iter().find(is_it) else {
                    return false;
                };
                Some(recording.path.clone())
            }
            _ => return false,
        };
        self.choose(path);
        true
    }

    fn choose(&mut self, path: Option<PathBuf>) {
        if self.chosen != path {
            self.chosen = path;
            self.load();
        }
        self.draw();
    }

    /// Get what is chosen ready to be played and seen.
    fn load(&mut self) {
        let old = std::mem::take(&mut self.playing);
        if old.number != 0 {
            self.page(|page| page.remove("media-view", &format!("media-{}", old.number)));
        }
        self.peaks.clear();
        self.selection = None;
        self.held = None;
        let path = self.current().map(|r| r.path.clone());
        // What the window is about
        let shown = val(
            "path",
            path.as_ref()
                .map(|p| p.to_string_lossy())
                .unwrap_or_default(),
        );
        if self.is_open {
            self.page(|page| page.patch("app-window", "w", &[shown]));
        }
        let Some(path) = path else {
            return;
        };
        let number = self.number();
        self.playing.number = number;
        self.titles.insert(number, path.clone());
        // Someone may still be about to be done with the one before.
        self.titles.retain(|n, _| *n + 20 > number);
        let props = [
            val("path", path.to_string_lossy()),
            val("events", "state,position"),
            // It has nothing to show.
            val("class", "absolute left-0 top-0 w-1 h-1 overflow-clip"),
        ];
        self.page(|page| {
            page.patch_with("view", "sound", |page| {
                page.put("media-view", &format!("media-{number}"), &props);
            });
        });
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let peaks = wav::peaks(&path, BARS).unwrap_or_default();
            let _ = sender.send(Input::Peaks(path, peaks));
        });
    }

    /// Tell the media daemon what to do.
    fn say(&self, what: &str, props: &[Prop]) {
        if self.playing.number != 0 {
            let id = format!("media-{}", self.playing.number);
            self.page(|page| page.message(what, &id, props));
        }
    }

    fn seek(&mut self, to: f64) {
        let Some(length) = self.current().map(|r| r.seconds) else {
            return;
        };
        self.playing.position = to.clamp(0.0, length);
        self.playing.has_jumped = true;
        let position = format!("{:.2}", self.playing.position);
        self.say("seek", &[val("position", position)]);
        self.draw();
    }

    /// The media daemon says how it is.
    fn media(&mut self, kind: &str, number: &str, props: &[Prop]) {
        if number.parse() != Ok(self.playing.number) {
            return;
        }
        // While someone drags it, it is where they are.
        if self.held != Some(Held::Position)
            && let Some(position) = byo_kit::props::number(props, "position")
        {
            self.playing.has_jumped = (position - self.playing.position).abs() > 1.5;
            self.playing.position = position;
        }
        if kind == "state" {
            let state = get(props, "state").unwrap_or_default();
            self.playing.is_playing = state == "playing";
            get(props, "error")
                .unwrap_or_default()
                .clone_into(&mut self.playing.error);
        }
        // What is left after a cut is what one wants to hear.
        if let Some(selection) = self.selection
            && self.playing.is_playing
            && self.playing.position >= selection.end
        {
            self.say("pause", &[]);
            return self.seek(selection.start);
        }
        self.draw();
    }

    /// Where in the recording the pointer is, in seconds
    fn moment(&self, props: &[Prop]) -> Option<f64> {
        let length = self.current()?.seconds;
        let share = number(props, "x")? / self.wave_width.max(1.0);
        Some(share.clamp(0.0, 1.0) * length)
    }

    fn wave_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        if kind == "resize" {
            self.wave_width = number(props, "width").unwrap_or(0.0);
            return true;
        }
        let Some(at) = self.moment(props) else {
            return false;
        };
        match kind {
            "pointerdown" if get(props, "button") == Some("0") => {
                let held = self.selection.map(|s| Held::End(s.closer(at)));
                self.held = Some(held.unwrap_or(Held::Position));
            }
            "pointermove" if self.held.is_some() => {}
            "pointerup" => {
                self.held = None;
                return true;
            }
            _ => return false,
        }
        match self.held {
            Some(Held::End(end)) => {
                if let Some(selection) = &mut self.selection {
                    selection.set(end, at);
                    let to = match end {
                        End::Start => selection.start,
                        End::End => selection.end,
                    };
                    self.seek(to);
                }
            }
            _ => self.seek(at),
        }
        true
    }

    fn rename(&mut self, number: u64, title: &str) {
        let Some(path) = self.titles.get(&number).cloned() else {
            return;
        };
        let is_same = path.file_stem().is_some_and(|s| *s == *title);
        if is_same || library::clean(title).is_empty() {
            return self.draw();
        }
        match library::rename(&path, title) {
            Ok(new) => {
                for old in self.titles.values_mut().filter(|p| **p == path) {
                    old.clone_from(&new);
                }
                self.history.moved(&path, &new);
                for given in self.given.values_mut().filter(|p| **p == path) {
                    given.clone_from(&new);
                }
                self.reload();
                if self.chosen.as_ref() == Some(&path) {
                    self.choose(Some(new));
                }
            }
            Err(e) => self.problem = tr!("Couldn’t rename the recording: {error}", error = e),
        }
        self.draw();
    }

    fn cut(&mut self) {
        let (Some(selection), Some(path)) = (self.selection, self.chosen.clone()) else {
            return;
        };
        if selection.is_all() || self.is_cutting {
            self.selection = None;
            return;
        }
        self.trim(path, selection, false);
    }

    /// `is_again` if that was undone before.
    fn trim(&mut self, path: PathBuf, part: Selection, is_again: bool) {
        self.say("pause", &[]);
        self.is_cutting = true;
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            // The whole one can still be had from there.
            let mut whole = PathBuf::new();
            let keep = |path: &Path| {
                whole = undo::keep(path)?;
                Ok(())
            };
            let result = library::cut(&path, part.start, part.end, keep);
            let result = result.map(|()| whole).map_err(|e| e.to_string());
            let _ = sender.send(Input::Cut(path, part, is_again, result));
        });
    }

    /// Move what is chosen to the trash.
    fn put_away(&mut self, is_again: bool) {
        let Some(path) = self.chosen.clone() else {
            return;
        };
        let at = self.recordings.iter().position(|r| r.path == path);
        let trashed = match trash::put(&path) {
            Ok(trashed) => trashed,
            Err(e) => {
                self.problem = tr!(
                    "Couldn’t move the recording to the trash: {error}",
                    error = e
                );
                return;
            }
        };
        let part = self.selection;
        let step = Step::Deleted {
            path,
            trashed,
            part,
        };
        match is_again {
            true => self.history.undo.push(step),
            false => self.history.done(step),
        }
        self.reload();
        // The one after it is there now.
        let last = self.recordings.len().saturating_sub(1);
        let next = at.and_then(|at| self.recordings.get(at.min(last)));
        let next = next.map(|r| r.path.clone()).filter(|_| !self.is_narrow());
        self.choose(next);
    }

    // -- For others -----------------------------------------------------------------------

    fn ask_export(&mut self) {
        let Some(title) = self.current().map(|r| r.title.clone()) else {
            return;
        };
        let props = [
            val("mode", "save"),
            val("title", tr!("Export Recording")),
            val("name", format!("{title}.wav")),
            val("filters", export::filters()),
            val("parent", "w"),
        ];
        self.page(|page| page.put("file-dialog", "ask", &props));
    }

    fn share(&self, seat: &str) {
        let Some(path) = &self.chosen else {
            return;
        };
        let what = vec![val("paths", path.to_string_lossy())];
        self.page(|page| share::ask("share", "w", what, seat, page));
    }

    fn export(&mut self, to: &str, filter: &str) {
        let Some(from) = self.chosen.clone() else {
            return;
        };
        let to = export_path(Path::new(to), filter);
        let number = self.number();
        self.exports.push(Export {
            number,
            name: to.file_name().unwrap_or_default().to_string_lossy().into(),
            since: self.now,
            has_task: false,
        });
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let result = export::export(&from, &to);
            let _ = sender.send(Input::Exported(number, result));
        });
    }

    fn exported(&mut self, number: u64, result: Result<(), String>) {
        if let Some(at) = self.exports.iter().position(|e| e.number == number) {
            let export = self.exports.remove(at);
            if export.has_task {
                self.page(|page| page.remove("task", &format!("export-{number}")));
            }
            if let Err(e) = result {
                self.problem = tr!(
                    "Couldn’t export “{name}”. {error}",
                    name = export.name,
                    error = e
                );
            }
        }
        self.draw();
    }

    fn copy(&mut self, seat: &str) {
        let Some(path) = self.chosen.clone() else {
            return;
        };
        let id = format!("copy{}", self.number());
        let mut props = vec![val("types", TYPES.join(","))];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let old = self.clip.replace(id.clone());
        self.page(|page| {
            page.put("clipboard", &id, &props);
            if let Some(old) = &old {
                page.remove("clipboard", old);
            }
        });
        if let Some(old) = old {
            self.given.remove(&old);
        }
        self.given.insert(id, path);
    }

    /// Someone else has copied something. There is only one at a time.
    fn clipboard(&mut self, id: &str, props: &[Prop]) {
        let is_own = id.split_once(':').is_none_or(|(c, _)| c == self.client);
        if is_own || has(props, "primary") {
            return;
        }
        if let Some(old) = self.clip.take() {
            self.given.remove(&old);
            self.page(|page| page.remove("clipboard", &old));
        }
    }

    fn drag(&mut self, at: usize, seat: &str) {
        let Some(recording) = self.recordings.get(at).cloned() else {
            return;
        };
        let id = format!("drag{}", self.number());
        self.page(|page| draw::dragged(&id, &recording.title, seat, page));
        self.given.insert(id, recording.path);
    }

    fn end_drag(&mut self, id: &str) {
        if self.given.remove(id).is_some() {
            self.page(|page| page.remove("drag", id));
        }
    }

    fn paste(&self, target: &str, wanted: &str) -> Vec<Prop> {
        let Some(path) = self.given.get(local(target)) else {
            return vec![val("error", "unhandled")];
        };
        let Some(kind) = mime::choose(&TYPES, wanted) else {
            return vec![val("error", "no-such-type")];
        };
        let list = uri::of_paths(&[path]);
        let content = match kind {
            "audio/wav" => val("path", path.to_string_lossy()),
            "text/uri-list" => val("text", list),
            "text/plain" => val("text", path.to_string_lossy()),
            _ => val("text", format!("copy\n{}", list.trim_end())),
        };
        vec![val("type", kind), content]
    }

    // -- Recording --------------------------------------------------------------------------

    fn record(&mut self) {
        if self.live.is_some() {
            return self.stop();
        }
        self.say("pause", &[]);
        self.problem.clear();
        self.selection = None;
        let choice = match self.settings.get("input") {
            "default" => Choice::Default,
            id => Choice::Input(id.to_owned()),
        };
        let title = jiff::Zoned::now();
        // It is the name of a file, so the numbers are the same everywhere.
        let title = tr!(
            "Recording {date} at {time}",
            date = title.strftime("%Y-%m-%d"),
            time = title.strftime("%H.%M")
        );
        let sender = self.sender.clone();
        let recorder = Recorder::start(
            self.folder.clone(),
            title,
            choice,
            Quality::from_name(self.settings.get("quality")),
            move |said| drop(sender.send(Input::Said(said))),
        );
        match recorder {
            Ok(recorder) => {
                self.live = Some(Live {
                    recorder,
                    has_begun: false,
                    is_paused: false,
                    is_silent: false,
                    is_done: false,
                    seconds: 0.0,
                    bars: 0,
                });
            }
            Err(e) => self.problem = tr!("Couldn’t start recording: {error}", error = e),
        }
        self.draw();
    }

    fn pause(&mut self) {
        if let Some(live) = self.live.as_mut().filter(|l| l.has_begun && !l.is_done) {
            live.is_paused = !live.is_paused;
            live.recorder.pause(live.is_paused);
        }
        self.draw();
    }

    fn stop(&mut self) {
        if let Some(live) = &mut self.live {
            live.is_done = true;
            live.recorder.stop();
        }
        self.draw();
    }

    fn said(&mut self, said: Said) {
        let Some(live) = &mut self.live else {
            return;
        };
        match said {
            Said::Started => live.has_begun = true,
            Said::Silent => live.is_silent = true,
            Said::Heard(bars, seconds) => {
                live.is_silent &= bars.iter().all(|b| *b == 0.0);
                live.seconds = seconds;
                let first = live.bars;
                live.bars += bars.len() as u64;
                if self.is_open {
                    self.page(|page| draw::heard(first, &bars, seconds, page));
                }
            }
            Said::Done(path, problem) => {
                self.live = None;
                if let Some(problem) = problem {
                    self.problem = problem;
                }
                self.reload();
                if path.is_some() {
                    self.choose(path);
                }
            }
        }
        self.draw();
    }

    // -- What people do ----------------------------------------------------------------------

    /// Something from the menu, a button or a key. Returns whether there is such a thing.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        let position = self.playing.position;
        let is_possible = self.current().is_some() && self.live.is_none();
        match name {
            // Keys come here even if the buttons and menus are disabled.
            "cut" | "rename" | "export" | "share" | "show" | "copy" | "delete" if !is_possible => {
                return false;
            }
            "record" => self.record(),
            "done" => self.stop(),
            "pause" => self.pause(),
            "play" if self.live.is_some() => self.pause(),
            "play" => {
                // Only the part that would be left
                if let Some(s) = self.selection
                    && !(s.start..s.end).contains(&position)
                {
                    self.seek(s.start);
                }
                self.say("toggle", &[]);
            }
            "back" => self.seek(position - 10.0),
            "forward" => self.seek(position + 10.0),
            "start" => self.seek(0.0),
            "cut" => {
                self.selection = match self.selection {
                    None => self.current().map(|r| Selection::all(r.seconds)),
                    Some(_) => None,
                };
            }
            "cut-done" => self.cut(),
            "cut-cancel" => self.selection = None,
            "rename" => {
                let id = format!("title-{}", self.playing.number);
                self.page(|page| {
                    page.focus(&id, seat);
                    page.message("select", &id, &[val("by", "all")]);
                });
            }
            "export" => self.ask_export(),
            "share" => self.share(seat),
            "show" => {
                let Some(path) = self.chosen.clone() else {
                    return false;
                };
                let seq = self.number();
                let paths = [val("paths", path.to_string_lossy())];
                self.out
                    .batch(|em| em.request("launch", seq, "apps:byo-explorer", &paths));
            }
            "copy" => self.copy(seat),
            "delete" => self.put_away(false),
            "undo" | "redo" if !self.can_undo(name) => return false,
            "undo" => self.undo(),
            "redo" => self.redo(),
            "return" => self.choose(None),
            "hide-problem" => self.problem.clear(),
            "toolbar" => {
                let seat = (!seat.is_empty()).then(|| val("seat", seat));
                self.page(|page| page.message("customize", "bar-top", seat.as_slice()));
            }
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.close(),
            _ => return false,
        }
        self.draw();
        true
    }

    /// Whatever is recorded is saved first.
    fn close(&mut self) {
        self.is_closing = true;
        if self.live.is_some() {
            self.stop();
        }
    }

    fn is_over(&self) -> bool {
        self.is_closing && self.live.is_none() && self.exports.is_empty() && !self.is_cutting
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let target = get(props, "target").map(local).unwrap_or_default();
        // There, these are for the text.
        let is_in_field = target.starts_with("title-");
        let is_plain = !has(props, "mod-ctrl") && !has(props, "mod-meta");
        let is_text = |name: &str| is_plain || ["delete", "undo", "redo"].contains(&name);
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props)
            && !(is_in_field && is_text(name))
        {
            return self.act(name, seat);
        }
        match get(props, "key").unwrap_or_default() {
            _ if is_in_field => false,
            "Escape" if self.selection.is_some() => self.act("cut-cancel", seat),
            "Escape" if self.is_narrow() && self.chosen.is_some() => self.act("return", seat),
            "Delete" | "Backspace" => self.act("delete", seat),
            _ => false,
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
                self.set(key);
                // Only now it is known where to, and from which microphone.
                if self.settings.is_known() && std::mem::take(&mut self.records) {
                    self.record();
                }
                return true;
            }
        }
        match (id, kind) {
            // Whether this still runs
            (_, "ping") => {}
            ("main", "activate" | "open") => self.open(),
            ("main", "action") => {
                self.open();
                match get(props, "name") {
                    Some("record") if self.live.is_none() => self.record(),
                    Some("settings") => return self.act("settings", seat),
                    _ => {}
                }
            }
            ("main", "quit") | ("w", "close") => self.close(),
            ("w", "configure") => {
                if device::configured("w", props) {
                    self.draw();
                }
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => self.page(|page| page.focus("body", seat)),
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("split", "back") => return self.act("return", seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("wave", _) => return self.wave_event(kind, props),
            ("list", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("list", "select") => {
                let at = get(props, "selected").and_then(|s| s.parse().ok());
                let path = at.and_then(|i: usize| Some(self.recordings.get(i)?.path.clone()));
                self.choose(path);
            }
            ("list", "open") => return self.act("play", seat),
            // The list has chosen it already.
            ("list-box", "pointerdown") => {
                if !context::is_wanted(props, "item-") || self.current().is_none() {
                    return false;
                }
                let can = self.live.is_none();
                self.page(|page| {
                    let all = [
                        ("rename", tr!("Rename"), can),
                        ("export", tr!("Export…"), can),
                        ("share", share::LABEL, can),
                        ("show", tr!("Show in Files"), can),
                        ("-", "", true),
                        ("delete", tr!("Move to Trash"), can),
                    ];
                    context::open("popup", props, &all, page);
                });
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("list", "dragstart") => {
                self.drag(number(props, "index").unwrap_or(0.0) as usize, seat);
            }
            (_, "dragend") if get(props, "action").is_none() => self.end_drag(id),
            (_, "dragend" | "dragtarget") => {}
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("ask", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "ask"));
                if let Some(path) = get(props, "paths").and_then(|p| p.lines().next()) {
                    self.export(path, get(props, "filter").unwrap_or_default());
                }
            }
            ("input", "change") => {
                let id = match value.parse::<usize>() {
                    Ok(i) => self.inputs.get(i).map(|input| input.id.clone()),
                    Err(_) => None,
                };
                let id = id.unwrap_or_else(|| "default".to_owned());
                self.settings.set("input", &id, &self.out);
                self.draw();
            }
            ("quality", "change") => {
                self.settings.set("quality", value, &self.out);
                self.draw();
            }
            // The round one of a phone
            ("do-record", "click") => {
                if self.live.as_ref().is_none_or(|l| !l.is_done) {
                    return self.act("record", seat);
                }
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("title", number)), "change") => {
                    if let Ok(number) = number.parse() {
                        self.rename(number, value);
                    }
                    if has(props, "entered") {
                        self.page(|page| page.focus("body", seat));
                    }
                }
                (Some(("media", number)), "state" | "position") => {
                    self.media(kind, number, props);
                }
                _ => return false,
            },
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
                let answer = match kind.as_str() {
                    "paste" => self.paste(&target, get(&props, "type").unwrap_or("*/*")),
                    _ => vec![val("error", "unhandled")],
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
                let is_handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                if id == "wave" && kind.as_str() == "pointerdown" && self.held.is_some() {
                    answer.push(val("capture", "true"));
                }
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Response { props, .. } => {
                if let Some(error) = get(&props, "error") {
                    self.problem = tr!("Couldn’t open Files: {error}", error);
                    self.draw();
                }
            }
            Command::Message { kind, target, .. } if kind.as_str() == "dropped" => {
                self.end_drag(local(&target));
            }
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                self.clipboard(&id, &props);
            }
            _ => {}
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    self.page(|page| {
                        page.patch("app-window", "w", &[val("title", tr!("Audio Recorder"))]);
                        byo_kit::split::phone_bar(page, "w", tr!("Audio Recorder"));
                    });
                    self.draw();
                }
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::Gone => {}
            Input::Said(said) => self.said(said),
            Input::Inputs(inputs) => {
                self.inputs = inputs;
                let inputs = self.inputs.iter().map(|i| (&*i.id, &*i.name));
                self.settings.offer("input", inputs, &self.out);
                self.draw();
            }
            Input::Peaks(path, peaks) => {
                if self.chosen.as_ref() == Some(&path) {
                    self.peaks = peaks;
                    self.draw();
                }
            }
            Input::Cut(path, part, is_again, result) => {
                self.is_cutting = false;
                self.reload();
                match result {
                    Err(e) => self.problem = tr!("Couldn’t trim the recording: {error}", error = e),
                    Ok(whole) => {
                        if self.chosen.as_ref() == Some(&path) {
                            self.load();
                        }
                        let step = Step::Trimmed { path, whole, part };
                        match is_again {
                            true => self.history.undo.push(step),
                            false => self.history.done(step),
                        }
                    }
                }
                self.draw();
            }
            Input::Exported(number, result) => self.exported(number, result),
        }
    }

    /// Show what takes longer. Returns whether to come back soon.
    fn tick(&mut self) -> bool {
        let now = self.now;
        let mut waits = false;
        let mut page = Page::new(());
        for export in self.exports.iter_mut().filter(|e| !e.has_task) {
            if now.saturating_duration_since(export.since) < LONG {
                waits = true;
                continue;
            }
            export.has_task = true;
            let props = [
                val("title", tr!("Exporting “{name}”", name = export.name)),
                val("app-id", APP),
            ];
            page.put("task", &format!("export-{}", export.number), &props);
        }
        page.send(&self.out);
        waits
    }

    fn run(&mut self, inputs: &Receiver<Input>) {
        while !self.is_over() {
            let wait = match self.tick() {
                true => LONG,
                false => Duration::from_secs(3600),
            };
            let input = match inputs.recv_timeout(wait) {
                // What is recorded is saved, as if someone had closed the window.
                Ok(Input::Gone) | Err(RecvTimeoutError::Disconnected) => {
                    self.is_open = false;
                    self.close();
                    continue;
                }
                Ok(input) => Some(input),
                Err(RecvTimeoutError::Timeout) => None,
            };
            self.now = Instant::now();
            if let Some(input) = input {
                self.input(input);
            }
        }
    }
}

/// Where to export to. If someone has chosen another format than the name says, the format counts.
fn export_path(path: &Path, filter: &str) -> PathBuf {
    let filters = export::filters();
    let mut formats = filters.split(';').filter_map(|f| f.split_once(":*."));
    let wanted = formats.find(|(name, _)| *name == filter).map(|f| f.1);
    let has = path.extension().unwrap_or_default().to_string_lossy();
    let is_known = filters.contains(&format!("*.{}", has.to_lowercase())) && !has.is_empty();
    let path = match wanted {
        Some(wanted) if is_known && !has.eq_ignore_ascii_case(wanted) => {
            path.with_extension(wanted)
        }
        // A title can have a dot in it.
        _ if !is_known => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            path.with_file_name(format!("{name}.{}", wanted.unwrap_or("wav")))
        }
        _ => return path.to_owned(),
    };
    // Nobody was asked whether this one may be replaced.
    let folder = path.parent().unwrap_or(Path::new("/"));
    byo_kit::files::free(folder, path.file_name().unwrap_or_default())
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "audio-recorder".into());
    let (sender, inputs) = channel();
    let commands = sender.clone();
    let mut app = App::new(
        SharedOut::new(io::stdout()),
        sender,
        client,
        library::folder(),
    );
    std::thread::spawn(move || {
        byo_kit::input::read(|all| drop(commands.send(Input::Commands(all))));
        let _ = commands.send(Input::Gone);
    });
    app.open();
    app.records = std::env::args().any(|a| a == "--record");
    if std::env::args().any(|a| a == "--settings") {
        app.act("settings", "");
    }
    app.run(&inputs);
}

#[cfg(test)]
mod tests;
