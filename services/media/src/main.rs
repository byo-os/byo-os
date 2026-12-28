//! Plays videos and music for everyone, as `media-view`. See `MEDIA.md`.
//!
//! libmpv does the work, see `mpv.rs`. Each view has one of its own, so that several can play,
//! and nothing is left of it when the view is gone.

mod draw;
mod mpv;
mod view;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use byo::protocol::RequestKind;
use byo::screens::Screens;
use byo::{Command, Prop};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, number};
use mpv::{Event, Mpv};
use view::{Engine, Light, Maker, Settings, View};

/// What libmpv says about these, all the time
const WATCHED: [&str; 18] = [
    "pause",
    "duration",
    "time-pos",
    "media-title",
    "metadata/by-key/artist",
    "metadata/by-key/album",
    "volume",
    "mute",
    "speed",
    "aid",
    "sid",
    "dwidth",
    "dheight",
    "video-params/sig-peak",
    "video-params/gamma",
    "current-tracks/video/albumart",
    "loop-file",
    "eof-reached",
];

const MESSAGES: [&str; 7] = ["play", "pause", "toggle", "stop", "seek", "step", "set"];

enum Input {
    Commands(Vec<Command>),
    /// From what plays in the view with this number
    Player(u64, Event),
    End,
}

impl Engine for Mpv {
    fn command(&self, words: &[&str]) {
        Mpv::command(self, words);
    }
    fn resize(&self, size: (u32, u32)) {
        self.frames().resize(size);
    }
    fn release(&self, frame: u64) {
        self.frames().release(frame);
    }
    fn show_light(&self, light: Option<Light>) {
        self.frames().show_light(light);
    }
}

struct Media<E> {
    out: SharedOut,
    make: Maker<E>,
    /// By the ID that the app gave them
    views: HashMap<String, View<E>>,
    /// By the number that is in the names of their parts
    numbers: HashMap<u64, String>,
    next: u64,
    /// The numbers of the next events, by their kind
    sequences: HashMap<&'static str, u64>,
    screens: Screens,
}

/// The number of a view, and which part of it an ID is: `m3-seek`
fn split(id: &str) -> Option<(u64, &str)> {
    let local = id.rsplit(':').next()?;
    let (number, part) = local.strip_prefix('m')?.split_once('-')?;
    Some((number.parse().ok()?, part))
}

impl<E: Engine> Media<E> {
    fn new(out: SharedOut, make: Maker<E>) -> Self {
        Self {
            out,
            make,
            views: HashMap::new(),
            numbers: HashMap::new(),
            next: 0,
            sequences: HashMap::new(),
            screens: Screens::default(),
        }
    }

    fn start(&self) {
        self.out.batch(|em| {
            em.claim("media-view")?;
            em.observe("screen")?;
            let messages = MESSAGES.map(|name| format!("media-view?{name}"));
            em.handle_many(&messages.each_ref().map(String::as_str))
        });
    }

    fn view_of(&mut self, number: u64) -> Option<&mut View<E>> {
        self.views.get_mut(self.numbers.get(&number)?)
    }

    fn has_hdr(&self) -> bool {
        self.screens.iter().any(|s| s.is_hdr)
    }

    fn command(&mut self, command: Command) {
        if self.screens.apply(&command) {
            let has_hdr = self.has_hdr();
            self.views.values_mut().for_each(|v| v.set_hdr(has_hdr));
            return;
        }
        match command {
            Command::Request {
                kind: RequestKind::Expand,
                seq,
                targets,
                props,
            } => {
                let id = targets.first().map(|t| t.to_string()).unwrap_or_default();
                self.expand(seq, id, &props);
            }
            Command::Request { kind, seq, .. } => self
                .out
                .batch(|em| em.response(kind.as_str(), seq, &[val("error", "unhandled")])),
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = split(&id).is_some_and(|(number, part)| {
                    let view = self.view_of(number);
                    view.is_some_and(|v| v.event(part, kind.as_str(), &props))
                });
                let handled = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                if let Some((number, _)) = split(&id) {
                    self.settle(number);
                }
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => self.message(kind.as_str(), &target, &props),
            Command::Destroy { id, .. } => {
                if let Some(view) = self.views.remove(id.as_ref()) {
                    view.save();
                    self.numbers.remove(&view.number);
                }
            }
            _ => {}
        }
    }

    fn message(&mut self, kind: &str, target: &str, props: &[Prop]) {
        if kind == "release" {
            let frame = number(props, "frame").unwrap_or(0.0) as u64;
            let view = split(target).and_then(|(number, _)| self.view_of(number));
            // Without the view, nobody misses it.
            if let Some(view) = view {
                if let Some(error) = get(props, "error") {
                    tracing::warn!("the compositor can't show a picture: {error}");
                }
                view.release(frame);
            }
            return;
        }
        let Some(view) = self.views.get_mut(target) else {
            return;
        };
        if view.message(kind, props) {
            let number = view.number;
            self.settle(number);
        }
    }

    fn expand(&mut self, seq: u64, id: String, props: &[Prop]) {
        let mut settings = Settings::parse(props);
        // An app means one of its own.
        if let Some((client, _)) = id.split_once(':').filter(|_| !settings.window.is_empty()) {
            if !settings.window.contains(':') {
                settings.window = format!("{client}:{}", settings.window);
            }
        }
        if let Some(view) = self.views.get_mut(&id) {
            view.set(settings);
        } else {
            self.next += 1;
            self.numbers.insert(self.next, id.clone());
            let mut view = View::new(self.next, settings, self.make.clone());
            view.set_hdr(self.has_hdr());
            self.views.insert(id.clone(), view);
        }
        let Some(view) = self.views.get_mut(&id) else {
            return;
        };
        let mut page = Page::new(());
        view.tick();
        view.expand(&mut page);
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&page.commands)));
        let number = view.number;
        self.settle(number);
    }

    fn player_event(&mut self, number: u64, event: Event) {
        if let Some(view) = self.view_of(number) {
            view.player_event(event);
            self.settle(number);
        }
    }

    /// Show what is different, and tell the app about it.
    fn settle(&mut self, number: u64) {
        let Some(id) = self.numbers.get(&number).cloned() else {
            return;
        };
        let Some(view) = self.views.get_mut(&id) else {
            return;
        };
        view.tick();
        let mut page = Page::new(());
        view.update(&mut page);
        page.send(&self.out);
        for (kind, props) in view.news() {
            let next = self.sequences.entry(kind).or_default();
            let seq = *next;
            *next += 1;
            self.out.batch(|em| em.event(kind, seq, &id, &props));
        }
    }

    /// Hide controls that nobody needs. Returns how long to wait.
    fn tick(&mut self) -> Duration {
        let mut wait = Duration::from_secs(3600);
        for view in self.views.values_mut() {
            let had_controls = view.shows_controls;
            if let Some(rest) = view.tick() {
                wait = wait.min(rest);
            }
            if view.shows_controls != had_controls {
                let mut page = Page::new(());
                view.update(&mut page);
                page.send(&self.out);
            }
        }
        wait
    }
}

/// The options of libmpv
fn options(state: &str) -> Vec<(&'static str, String)> {
    let all = [
        ("config", "no"),
        ("terminal", "no"),
        ("vo", "libmpv"),
        // With the GPU, if it can.
        ("hwdec", "auto-copy"),
        ("audio-client-name", "Media"),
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
    ];
    all.map(|(name, value)| (name, value.to_owned())).into()
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let out = SharedOut::new(io::stdout());
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state");
    let state = state.unwrap_or_else(home).join("byo-os/media");
    let (sender, inputs) = mpsc::channel();
    let make: Maker<Mpv> = {
        let (out, sender) = (out.clone(), sender.clone());
        Rc::new(move |number| {
            let sender = sender.clone();
            let tell = move |event| sender.send(Input::Player(number, event)).is_ok();
            let options = options(&state.to_string_lossy());
            let id = format!("m{number}-video");
            Mpv::new(options, &WATCHED, tell, out.clone(), id)
        })
    };
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    let mut media = Media::new(out, make);
    media.start();
    loop {
        let wait = media.tick();
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => {
                commands.into_iter().for_each(|c| media.command(c));
            }
            Ok(Input::Player(number, event)) => media.player_event(number, event),
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    media.views.values().for_each(View::save);
    // It writes down where it was.
    std::thread::sleep(Duration::from_millis(50));
    std::process::exit(0);
}

#[cfg(test)]
mod tests;
