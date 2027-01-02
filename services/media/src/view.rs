//! One `media-view`: what its app wants, what plays in it, and what someone does to it.

use std::rc::Rc;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::tr;
use byo_kit::types;

use crate::draw;
use crate::mpv::Event;

/// How long the controls stay after the pointer was moved
pub const REST: Duration = Duration::from_millis(2500);

/// The largest video that is drawn as it is. Others are made smaller.
const MOST: f64 = 3840.0;

/// Addresses that something can be played from. Others of libmpv, such as `av://`, can do more
/// than reading.
const SCHEMES: [&str; 14] = [
    "file", "http", "https", "ftp", "ftps", "sftp", "smb", "mms", "rtsp", "rtsps", "rtmp", "rtmps",
    "rtp", "srt",
];

/// What does the work. Tests have none.
pub trait Engine {
    fn command(&self, words: &[&str]);
    fn resize(&self, size: (u32, u32));
    fn release(&self, frame: u64);
    /// How to draw what comes next: as it is in the video, with what its numbers stand for, or in sRGB
    fn show_light(&self, light: Option<Light>);
    /// If the platform plays it: what others call the `native-player`, and its props
    fn player(&self) -> Option<(String, Vec<Prop>)> {
        None
    }
    /// What the platform says about that, in the words of libmpv
    fn heard(&self, _: &[Prop]) -> Vec<Event> {
        Vec::new()
    }
}

/// What the numbers of an HDR video stand for, as `color` of a `buffer`
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    pub color: &'static str,
    /// The brightest thing in it, in cd/m², if it says that
    pub most: Option<u32>,
}

/// What libmpv counts as 1 in `sig-peak`, in cd/m²
const WHITE: f64 = 203.0;

/// Makes one for the view with this number. If that doesn't work, it says so with an event.
pub type Maker<E> = Rc<dyn Fn(u64) -> E>;

/// What the app says
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Settings {
    pub path: String,
    pub class: String,
    /// What it has on it as on any view, such as `width`
    pub layout: Vec<Prop>,
    pub has_controls: bool,
    pub shows_title: bool,
    /// The window that it is in, whose title bar has the title if there is one
    pub window: String,
    /// What else there is on the controls, by name
    pub buttons: Vec<String>,
    events: String,
    autoplay: bool,
    is_lazy: bool,
    resumes: bool,
    playing: Option<bool>,
    position: Option<f64>,
    volume: Option<f64>,
    is_mute: bool,
    speed: Option<f64>,
    repeats: bool,
}

impl Settings {
    pub fn parse(props: &[Prop]) -> Self {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let is_on = |name| has(props, name) && get(props, name) != Some("false");
        let layout = ["width", "height", "order"].into_iter();
        let layout = layout.filter_map(|name| Some(val(name, get(props, name)?)));
        Self {
            path: text("path"),
            class: text("class"),
            layout: layout.collect(),
            has_controls: is_on("controls"),
            shows_title: is_on("show-title"),
            window: text("window"),
            buttons: text("buttons")
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            events: text("events"),
            autoplay: is_on("autoplay"),
            is_lazy: is_on("lazy"),
            resumes: is_on("resume"),
            playing: has(props, "playing").then(|| is_on("playing")),
            position: number(props, "position"),
            volume: number(props, "volume"),
            is_mute: is_on("muted"),
            speed: number(props, "speed"),
            repeats: is_on("loop"),
        }
    }

    fn wants(&self, event: &str) -> bool {
        let mut all = self.events.split([',', ' ']);
        all.any(|e| e == event)
    }

    pub fn has_button(&self, name: &str) -> bool {
        self.buttons.iter().any(|b| b == name)
    }

    fn is_sound(&self) -> bool {
        let name = self.path.rsplit('/').next().unwrap_or_default();
        types::by_name(name).is_some_and(|kind| kind.starts_with("audio/"))
    }
}

/// Sound or subtitles in a language
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    kind: String,
    id: String,
    label: String,
    is_chosen: bool,
}

impl Track {
    /// All of a file, from what `get` says about them. That isn't for videos.
    pub fn all(get: impl Fn(&str) -> Option<String>) -> Vec<Self> {
        let text = |name: &str| get(name).unwrap_or_default();
        let count = text("track-list/count").parse().unwrap_or(0);
        let tracks = (0..count).map(|i: usize| {
            let get = |name: &str| text(&format!("track-list/{i}/{name}"));
            let (id, title, language) = (get("id"), get("title"), get("lang"));
            let label = match (title.is_empty(), language.is_empty()) {
                (true, true) => tr!("Track {id}", id),
                (true, false) => byo_kit::language::shown(&language),
                (false, true) => title,
                (false, false) => format!("{title} ({})", byo_kit::language::shown(&language)),
            };
            Self {
                kind: get("type"),
                id,
                // Each is a line.
                label: label.replace(char::is_control, " "),
                is_chosen: get("selected") == "yes",
            }
        });
        tracks.filter(|t| t.kind != "video").collect()
    }
}

/// Where a part of a file begins, such as in an audiobook
#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    /// In seconds
    start: f64,
    /// Can be empty
    title: String,
}

impl Chapter {
    /// More of them can't be shown anyway.
    const MOST: usize = 2000;

    /// All of a file, from what `get` says about them
    pub fn all(get: impl Fn(&str) -> Option<String>) -> Vec<Self> {
        let text = |name: &str| get(name).unwrap_or_default();
        let count: usize = text("chapter-list/count").parse().unwrap_or(0);
        let chapters = (0..count.min(Self::MOST)).filter_map(|i| {
            let get = |name: &str| text(&format!("chapter-list/{i}/{name}"));
            Some(Self {
                start: get("time").parse().ok()?,
                // Each is a line.
                title: get("title").replace(char::is_control, " "),
            })
        });
        chapters.collect()
    }
}

/// What plays, and how
#[derive(Debug, Clone, PartialEq)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub position: f64,
    pub is_paused: bool,
    /// Up to 100
    pub volume: f64,
    pub is_mute: bool,
    pub speed: f64,
    /// Without zoom. Zero if there is only sound.
    pub video: (f64, f64),
    /// It is a picture of an album.
    pub is_cover: bool,
    repeats: bool,
    tracks: Vec<Track>,
    chapters: Vec<Chapter>,
    pub error: Option<String>,
}

impl Default for Playing {
    fn default() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            duration: 0.0,
            position: 0.0,
            is_paused: true,
            volume: 100.0,
            is_mute: false,
            speed: 1.0,
            video: (0.0, 0.0),
            is_cover: false,
            repeats: false,
            tracks: Vec::new(),
            chapters: Vec::new(),
            error: None,
        }
    }
}

/// How far it is with a file
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stage {
    /// Nobody has asked for it yet.
    Idle,
    Loading,
    /// It is known what it is.
    Loaded,
    /// There is something to see or hear.
    Shown,
    /// It has come to its end.
    Over,
}

/// Something to tell the app
pub type Told = (&'static str, Vec<Prop>);

pub struct View<E> {
    pub number: u64,
    pub settings: Settings,
    pub playing: Playing,
    pub stage: Stage,
    /// How much there is
    pub space: (f64, f64),
    pub shows_controls: bool,
    make: Maker<E>,
    engine: Option<E>,
    /// Some screen shows HDR.
    has_hdr: bool,
    /// How much earlier sound has to be played, in milliseconds, as it plays at another device
    lead: f64,
    /// What the video says about its curve and its brightest part
    curve: (String, f64),
    /// How the engine draws
    light: Option<Light>,
    /// When someone last moved the pointer
    moved: Instant,
    /// The slider is being dragged.
    is_seeking: bool,
    /// When the position was last shown
    told: f64,
    has_jumped: bool,
    parts: Parts,
    /// What the app knows
    said: Vec<Prop>,
    said_position: String,
    said_tracks: Vec<Track>,
    said_chapters: Vec<Chapter>,
    /// Buttons that were pressed and mean something to the app
    pressed: Vec<String>,
}

/// What is shown as the title if a file doesn't say it
pub fn name_of(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or(file);
    let name = name.rsplit_once('.').map_or(name, |(name, _)| name);
    match file.contains("://") {
        true => byo_kit::uri::decode(name),
        false => name.to_owned(),
    }
}

/// `1:02:03`
pub fn time(seconds: f64) -> String {
    byo_kit::formats::clock(seconds.max(0.0) as u64)
}

/// Whether it is a file or an address that may be opened
fn is_allowed(path: &str) -> bool {
    match path.split_once("://") {
        _ if path.starts_with('/') => true,
        Some((scheme, _)) => SCHEMES.contains(&scheme.to_lowercase().as_str()),
        None => false,
    }
}

const AS_IT_IS: &str = "format=gamma=srgb:primaries=bt.709";

/// How many pixels are drawn of a video that is shown at some size. Halves are enough, as
/// others would need new memory whenever a window becomes larger.
fn pixels_of(video: (f64, f64), shown: (f64, f64)) -> (u32, u32) {
    let mut scale = (MOST / video.0.max(video.1)).min(1.0);
    // Screens can have two pixels for one of ours.
    while shown.0 > 0.0 && scale > 0.2 && video.0 * scale / 2.0 >= shown.0 * 2.0 {
        scale /= 2.0;
    }
    let side = |side: f64| ((side * scale).round() as u32).max(2);
    (side(video.0), side(video.1))
}

impl<E> View<E> {
    pub fn has_video(&self) -> bool {
        let video = self.playing.video;
        video.0 > 0.0 && video.1 > 0.0 && !self.playing.is_cover
    }

    /// The size of the video, as large as fits
    pub fn fitted(&self) -> (f64, f64) {
        let (space, video) = (self.space, self.playing.video);
        let scale = (space.0 / video.0).min(space.1 / video.1);
        ((video.0 * scale).round(), (video.1 * scale).round())
    }

    pub fn is_playing(&self) -> bool {
        let is_open = matches!(self.stage, Stage::Loaded | Stage::Shown);
        is_open && !self.playing.is_paused && self.playing.error.is_none()
    }

    /// What the app has put in is still what one sees.
    pub fn has_still(&self) -> bool {
        match self.stage {
            _ if self.playing.error.is_some() => true,
            Stage::Idle | Stage::Loading => true,
            Stage::Loaded => self.has_video(),
            Stage::Shown | Stage::Over => false,
        }
    }

    /// There is something to control.
    pub fn is_open(&self) -> bool {
        self.engine.is_some()
            && !matches!(self.stage, Stage::Idle | Stage::Loading)
            && self.playing.error.is_none()
    }

    /// In the words of the app
    fn state(&self) -> &'static str {
        match self.stage {
            _ if self.playing.error.is_some() => "error",
            Stage::Idle => "idle",
            Stage::Loading => "loading",
            Stage::Over => "ended",
            _ if self.playing.is_paused => "paused",
            _ => "playing",
        }
    }
}

impl<E: Engine> View<E> {
    pub fn new(number: u64, settings: Settings, make: Maker<E>) -> Self {
        let mut view = Self {
            number,
            settings: Settings::default(),
            playing: Playing::default(),
            stage: Stage::Idle,
            space: (0.0, 0.0),
            shows_controls: true,
            make,
            engine: None,
            has_hdr: false,
            lead: 0.0,
            curve: (String::new(), 0.0),
            light: None,
            moved: Instant::now(),
            is_seeking: false,
            told: 0.0,
            has_jumped: false,
            parts: Parts::default(),
            said: Vec::new(),
            said_position: String::new(),
            said_tracks: Vec::new(),
            said_chapters: Vec::new(),
            pressed: Vec::new(),
        };
        view.set(settings);
        view
    }

    /// Do what is different now in what the app says. The rest stays, as people can change it.
    pub fn set(&mut self, new: Settings) {
        let old = std::mem::replace(&mut self.settings, new.clone());
        let volume = new.volume.map(|v| v.clamp(0.0, 1.0) * 100.0);
        if new.volume != old.volume
            && let Some(volume) = volume
        {
            self.playing.volume = volume;
            self.put("volume", &format!("{volume:.0}"));
        }
        if new.is_mute != old.is_mute {
            self.playing.is_mute = new.is_mute;
            self.put("mute", if new.is_mute { "yes" } else { "no" });
        }
        if new.repeats != old.repeats {
            self.playing.repeats = new.repeats;
            self.put("loop-file", if new.repeats { "inf" } else { "no" });
        }
        if new.speed != old.speed
            && let Some(speed) = new.speed
        {
            self.playing.speed = speed.clamp(0.25, 4.0);
            self.put("speed", &format!("{:.2}", self.playing.speed));
        }
        if new.path != old.path {
            self.save();
            self.stage = Stage::Idle;
            self.playing.error = None;
            let plays = new.autoplay || new.playing == Some(true);
            match new.path.is_empty() || (new.is_lazy && !plays) {
                true => self.tell_engine(&["stop"]),
                false => self.open(plays),
            }
            if self.stage == Stage::Idle {
                self.playing.title = name_of(&new.path);
                self.playing.video = (0.0, 0.0);
            }
            return;
        }
        if new.position != old.position
            && let Some(position) = new.position
        {
            self.seek(position);
        }
        match new.playing {
            Some(true) if old.playing != Some(true) => self.play(),
            Some(false) if old.playing != Some(false) => self.pause(),
            _ => {}
        }
    }

    fn tell_engine(&self, words: &[&str]) {
        if let Some(engine) = &self.engine {
            engine.command(words);
        }
    }

    fn put(&self, name: &str, value: &str) {
        self.tell_engine(&["set", name, value]);
    }

    /// Write down where it is, to go on there the next time.
    pub fn save(&self) {
        // What was watched to the end begins at the start again.
        if self.settings.resumes && matches!(self.stage, Stage::Loaded | Stage::Shown) {
            self.tell_engine(&["write-watch-later-config"]);
        }
    }

    /// Open the file that the app says.
    fn open(&mut self, plays: bool) {
        let path = self.settings.path.clone();
        let old = std::mem::take(&mut self.playing);
        self.playing = Playing {
            title: name_of(&path),
            volume: old.volume,
            is_mute: old.is_mute,
            speed: old.speed,
            repeats: old.repeats,
            is_paused: !plays,
            // Until it is known, it stays how it is.
            video: old.video,
            is_cover: old.is_cover,
            ..Playing::default()
        };
        self.told = 0.0;
        // The time line goes while it loads, so nobody says when it is let go.
        self.is_seeking = false;
        self.moved = Instant::now();
        if !is_allowed(&path) {
            self.playing.error = Some(tr!("This isn’t a file or a valid address.").to_owned());
            return;
        }
        if self.engine.is_none() {
            self.engine = Some((self.make)(self.number));
            self.light = None;
            let p = &self.playing;
            self.put("volume", &format!("{:.0}", p.volume));
            self.put("mute", if p.is_mute { "yes" } else { "no" });
            self.put("speed", &format!("{:.2}", p.speed));
            self.put("loop-file", if p.repeats { "inf" } else { "no" });
            self.put("audio-delay", &format!("{:.3}", 0.0 - self.lead / 1000.0));
        }
        self.stage = Stage::Loading;
        let resumes = if self.settings.resumes { "yes" } else { "no" };
        self.put("resume-playback", resumes);
        // It is about the next file only.
        let start = self.settings.position.filter(|p| *p > 0.0);
        let start = start.map_or("none".to_owned(), |p| format!("{p:.3}"));
        self.put("start", &start);
        self.put("pause", if plays { "no" } else { "yes" });
        self.tell_engine(&["loadfile", &path, "replace"]);
    }

    pub fn play(&mut self) {
        if self.settings.path.is_empty() {
            return;
        }
        let is_broken = self.playing.error.is_some();
        match self.stage {
            Stage::Idle => self.open(true),
            // It may work by now.
            _ if is_broken => self.open(true),
            Stage::Over => {
                self.tell_engine(&["seek", "0", "absolute"]);
                self.put("pause", "no");
            }
            _ => self.put("pause", "no"),
        }
    }

    pub fn pause(&mut self) {
        self.put("pause", "yes");
    }

    pub fn toggle(&mut self) {
        match self.is_playing() || (self.stage == Stage::Loading && !self.playing.is_paused) {
            true => self.pause(),
            false => self.play(),
        }
        self.moved = Instant::now();
    }

    fn seek(&mut self, position: f64) {
        let position = format!("{:.3}", position.max(0.0));
        self.tell_engine(&["seek", &position, "absolute+exact"]);
        self.has_jumped = true;
    }

    fn set_volume(&mut self, volume: f64) {
        self.put("volume", &format!("{:.0}", volume.clamp(0.0, 100.0)));
        self.put("mute", "no");
    }

    /// Something that the app wants. Returns whether there is such a thing.
    pub fn message(&mut self, kind: &str, props: &[Prop]) -> bool {
        match kind {
            "play" => self.play(),
            "pause" => self.pause(),
            "toggle" => self.toggle(),
            "stop" => {
                self.pause();
                self.seek(0.0);
            }
            "seek" => {
                if let Some(by) = number(props, "by") {
                    self.tell_engine(&["seek", &format!("{by:.3}"), "relative+exact"]);
                    self.has_jumped = true;
                } else if let Some(position) = number(props, "position") {
                    self.seek(position);
                }
            }
            "step" => match number(props, "by") {
                Some(by) if by < 0.0 => self.tell_engine(&["frame-back-step"]),
                _ => self.tell_engine(&["frame-step"]),
            },
            "set" => self.change(props),
            _ => return false,
        }
        self.moved = Instant::now();
        true
    }

    fn change(&mut self, props: &[Prop]) {
        let is_on = |name| has(props, name).then(|| get(props, name) != Some("false"));
        if let Some(volume) = number(props, "volume") {
            self.set_volume(volume * 100.0);
        }
        if let Some(is_mute) = is_on("muted") {
            self.put("mute", if is_mute { "yes" } else { "no" });
        }
        if let Some(repeats) = is_on("loop") {
            self.put("loop-file", if repeats { "inf" } else { "no" });
        }
        if let Some(speed) = number(props, "speed") {
            self.put("speed", &format!("{:.2}", speed.clamp(0.25, 4.0)));
        }
        for (name, kind, key) in [("audio", "audio", "aid"), ("subtitles", "sub", "sid")] {
            match get(props, name) {
                // It says which one that is a moment later.
                Some("next") => self.tell_engine(&["cycle", kind]),
                Some(id) if id == "no" || id.parse::<u32>().is_ok() => self.put(key, id),
                _ => {}
            }
        }
    }

    /// The compositor has read the picture.
    pub fn release(&self, frame: u64) {
        if let Some(engine) = &self.engine {
            engine.release(frame);
        }
    }

    /// What the engine says
    pub fn player_event(&mut self, event: Event) {
        match event {
            Event::Loaded(tracks, chapters) => {
                self.stage = Stage::Loaded;
                // It was about the one before.
                self.playing.error = None;
                self.playing.tracks = tracks;
                self.playing.chapters = chapters;
            }
            Event::Failed(error) => {
                tracing::warn!("{error}");
                // The next file gets another one, as someone may have installed it by then.
                self.engine = None;
                if self.stage == Stage::Loading {
                    self.stage = Stage::Idle;
                    self.playing.error = Some(error);
                }
            }
            Event::Ended(Some(error)) => {
                self.playing.error = Some(tr!("This file can’t be played: {error}", error));
                self.playing.video = (0.0, 0.0);
            }
            Event::Ended(None) => {}
            Event::Changed(name, value) => self.changed(&name, &value.unwrap_or_default()),
        }
    }

    fn changed(&mut self, name: &str, text: &str) {
        let number: f64 = text.parse().unwrap_or(0.0);
        let is_on = text == "yes";
        let p = &mut self.playing;
        let video = p.video;
        match name {
            "pause" => p.is_paused = is_on,
            "duration" => p.duration = number,
            "time-pos" if !text.is_empty() => {
                if self.stage == Stage::Loaded {
                    self.stage = Stage::Shown;
                }
                // It changes with every frame.
                let by = (number - self.told).abs();
                if by >= 0.5 && !self.is_seeking {
                    self.told = number;
                    p.position = number;
                    self.has_jumped |= by > 2.0;
                }
            }
            "media-title" if !text.is_empty() => {
                // Without a title, it is the name of the file.
                let is_name = self.settings.path.ends_with(text);
                p.title = match is_name {
                    true => name_of(&self.settings.path),
                    false => text.to_owned(),
                };
            }
            "metadata/by-key/artist" => text.clone_into(&mut p.artist),
            "metadata/by-key/album" => text.clone_into(&mut p.album),
            "volume" => p.volume = number,
            "mute" => p.is_mute = is_on,
            "speed" if number > 0.0 => p.speed = number,
            "loop-file" => p.repeats = !text.is_empty() && text != "no",
            "dwidth" => p.video.0 = number,
            "dheight" => p.video.1 = number,
            "current-tracks/video/albumart" => p.is_cover = is_on,
            "video-params/gamma" => {
                text.clone_into(&mut self.curve.0);
                self.follow_light();
            }
            "video-params/sig-peak" => {
                self.curve.1 = number;
                self.follow_light();
            }
            "aid" | "sid" => {
                let kind = if name == "aid" { "audio" } else { "sub" };
                let tracks = p.tracks.iter_mut().filter(|t| t.kind == kind);
                tracks.for_each(|t| t.is_chosen = t.id == text);
            }
            "eof-reached" => match (self.stage, is_on) {
                (Stage::Loaded | Stage::Shown, true) => self.stage = Stage::Over,
                (Stage::Over, false) => self.stage = Stage::Shown,
                _ => {}
            },
            _ => {}
        }
        if self.playing.video != video {
            self.resize();
        }
    }

    /// Sound needs so many milliseconds until one hears it, and the picture doesn't.
    pub fn set_lead(&mut self, lead: f64) {
        if lead == self.lead {
            return;
        }
        self.lead = lead;
        self.put("audio-delay", &format!("{:.3}", 0.0 - lead / 1000.0));
    }

    /// Whether some screen shows HDR
    pub fn set_hdr(&mut self, has_hdr: bool) {
        self.has_hdr = has_hdr;
        self.follow_light();
    }

    /// Have an HDR video drawn as it is if a screen can show that. libmpv would convert it to sRGB on the way, so a filter
    /// says that it is that already, and the compositor hears the truth.
    fn follow_light(&mut self) {
        let color = match self.curve.0.as_str() {
            "pq" => "bt2020-pq",
            "hlg" => "bt2020-hlg",
            // Between two files, it isn't known for a moment.
            "" => return,
            _ => "",
        };
        // Without anything about it, it is the most that PQ can say.
        let most = Some((self.curve.1 * WHITE).round() as u32);
        let light = Light {
            color,
            most: most.filter(|m| (100..9_900).contains(m)),
        };
        let light = Some(light).filter(|l| self.has_hdr && !l.color.is_empty());
        if self.engine.is_none() || self.light == light {
            return;
        }
        let was = self.light.map(|l| l.color);
        self.light = light;
        if was != light.map(|l| l.color) {
            let (filter, white) = match light.map(|l| l.color) {
                None => ("", "#FFFFFF"),
                // White of 203 cd/m² for subtitles
                Some("bt2020-hlg") => (AS_IT_IS, "#BFBFBF"),
                Some(_) => (AS_IT_IS, "#949494"),
            };
            self.tell_engine(&["vf", "set", filter]);
            self.put("sub-color", white);
        }
        if let Some(engine) = &self.engine {
            engine.show_light(light);
        }
    }

    /// Have pictures of the right size.
    fn resize(&self) {
        let video = self.playing.video;
        if let Some(engine) = self
            .engine
            .as_ref()
            .filter(|_| video.0 > 0.0 && video.1 > 0.0)
        {
            engine.resize(pixels_of(video, self.fitted()));
        }
    }

    /// The `native-player`, if the platform plays it
    pub fn player(&self) -> Option<(String, Vec<Prop>)> {
        self.engine.as_ref()?.player()
    }

    /// Something else plays from now on, such as the platform. It goes on where it was.
    pub fn change_engine(&mut self) {
        let was_opened = self.engine.take().is_some() || self.playing.error.is_some();
        if was_opened && !self.settings.path.is_empty() {
            let (position, plays) = (self.playing.position, !self.playing.is_paused);
            self.open(plays);
            if position > 0.0 {
                self.seek(position);
            }
        }
    }

    /// Something that happened to a part of it. Returns whether it was handled.
    pub fn event(&mut self, part: &str, kind: &str, props: &[Prop]) -> bool {
        // The window can be moved there, like next to the buttons of any other.
        let target = get(props, "target").unwrap_or_default();
        // The window daemon draws the title of a file.
        let is_title = target.starts_with("windows:");
        let is_at_bar = is_title || target.rsplit(':').next() == Some(&*self.id("bar"));
        match (part, kind) {
            ("root", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                self.space = (side("width"), side("height"));
                self.resize();
            }
            ("player", "playing") => {
                let events = self.engine.as_ref().map(|e| e.heard(props));
                let events = events.into_iter().flatten();
                events.for_each(|event| self.player_event(event));
            }
            ("root", "pointermove") => self.moved = Instant::now(),
            ("root", "pointerleave") => {
                self.moved = Instant::now().checked_sub(REST).unwrap_or(self.moved);
            }
            ("root", _) if is_at_bar => return false,
            ("root", "click") => self.toggle(),
            ("root", "dblclick") => {
                // The first click has already changed that.
                self.toggle();
                self.press("full");
            }
            // It isn't for what is behind it.
            ("root" | "panel", _) => {}
            ("seek", "input") => {
                self.is_seeking = true;
                let to = number(props, "value").unwrap_or(0.0);
                self.playing.position = to;
                self.tell_engine(&["seek", &format!("{to:.2}"), "absolute+keyframes"]);
            }
            ("seek", "change") => {
                self.is_seeking = false;
                self.moved = Instant::now();
                self.seek(number(props, "value").unwrap_or(0.0));
            }
            ("loud", _) => self.set_volume(number(props, "value").unwrap_or(100.0)),
            (_, "pointerdown") => match part.strip_prefix("do-") {
                Some("play-pause") => self.toggle(),
                Some("mute") => {
                    self.moved = Instant::now();
                    self.put("mute", if self.playing.is_mute { "no" } else { "yes" });
                }
                Some(name) => {
                    self.moved = Instant::now();
                    self.press(name);
                }
                None => return false,
            },
            _ => return false,
        }
        true
    }

    /// Tell the app, if it wanted such a button.
    fn press(&mut self, name: &str) {
        if self.settings.has_button(name) {
            self.pressed.push(name.to_owned());
        }
    }

    /// Hide the controls once nobody has moved the pointer for a while. Returns how long to wait
    /// until the next time.
    pub fn tick(&mut self) -> Option<Duration> {
        let is_quiet = self.has_video() && self.is_playing() && self.settings.has_controls;
        let rest = self.moved.elapsed();
        self.shows_controls = !is_quiet || self.is_seeking || rest < REST;
        (self.shows_controls && is_quiet)
            .then(|| REST.saturating_sub(rest).max(Duration::from_millis(50)))
    }

    /// All of it, for the answer to `?expand`
    pub fn expand(&mut self, page: &mut Page) {
        let (root, parts) = (self.id("root"), draw::parts(self));
        // They are in there now, so only what changes later has to be sent.
        self.parts.clear();
        let mut unused = Page::new(());
        self.parts.update(&root, parts.clone(), &mut unused);
        page.put_with("view", &root, &draw::root(self), |page| {
            parts.into_iter().for_each(|part| part.draw(page));
        });
    }

    /// What is different
    pub fn update(&mut self, page: &mut Page) {
        let (root, parts) = (self.id("root"), draw::parts(self));
        self.parts.update(&root, parts, page);
    }

    pub fn id(&self, part: &str) -> String {
        format!("m{}-{part}", self.number)
    }

    /// What the app has to know, if it wants to
    pub fn news(&mut self) -> Vec<Told> {
        let mut told = Vec::new();
        let position = format!("{:.2}", self.playing.position);
        if self.settings.wants("state") {
            let state = self.report();
            let has_jumped = std::mem::take(&mut self.has_jumped);
            if self.said != state || has_jumped {
                self.said.clone_from(&state);
                let mut props = vec![state[0].clone(), val("position", &*position)];
                props.extend_from_slice(&state[1..]);
                told.push(("state", props));
            }
        }
        if self.settings.wants("position") && self.said_position != position {
            self.said_position.clone_from(&position);
            told.push(("position", vec![val("position", position)]));
        }
        if self.settings.wants("tracks") && self.said_tracks != self.playing.tracks {
            self.said_tracks.clone_from(&self.playing.tracks);
            let lines = self.said_tracks.iter().map(|t| {
                let chosen = if t.is_chosen { "chosen" } else { "-" };
                format!("{} {} {chosen} {}", t.kind, t.id, t.label)
            });
            let lines = lines.collect::<Vec<_>>().join("\n");
            told.push(("tracks", vec![val("tracks", lines)]));
        }
        if self.settings.wants("chapters") && self.said_chapters != self.playing.chapters {
            self.said_chapters.clone_from(&self.playing.chapters);
            let lines = self.said_chapters.iter();
            let lines = lines.map(|c| format!("{:.2} {}", c.start, c.title));
            let lines = lines.collect::<Vec<_>>().join("\n");
            told.push(("chapters", vec![val("chapters", lines)]));
        }
        let pressed = std::mem::take(&mut self.pressed);
        told.extend(
            pressed
                .into_iter()
                .map(|b| ("press", vec![val("button", b)])),
        );
        told
    }

    /// All that isn't different the whole time. The state comes first.
    fn report(&self) -> Vec<Prop> {
        let p = &self.playing;
        let mut props = vec![
            val("state", self.state()),
            val("path", &*self.settings.path),
            val("title", &*p.title),
            val("duration", format!("{:.2}", p.duration)),
            val("volume", format!("{:.2}", p.volume / 100.0)),
            val("speed", p.speed.to_string()),
        ];
        for (name, text) in [("artist", &p.artist), ("album", &p.album)] {
            props.extend((!text.is_empty()).then(|| val(name, &**text)));
        }
        if p.video.0 > 0.0 && p.video.1 > 0.0 {
            props.push(val("width", p.video.0.to_string()));
            props.push(val("height", p.video.1.to_string()));
        }
        for (name, is_set) in [
            ("cover", p.is_cover),
            ("muted", p.is_mute),
            ("loop", p.repeats),
        ] {
            props.extend(is_set.then(|| flag(name)));
        }
        props.extend(p.error.as_ref().map(|e| val("error", &**e)));
        props
    }

    /// Whether it shows itself without a video, instead of what the app has put in
    pub fn is_sound(&self) -> bool {
        let is_known = !matches!(self.stage, Stage::Idle | Stage::Loading);
        !self.has_video() && (is_known || self.settings.is_sound())
    }
}
