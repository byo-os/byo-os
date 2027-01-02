//! Plays videos and music.
//!
//! The media daemon does the work, as `media-view`. This is the window around it, the list of
//! files, and the `media-player` object that others see, such as the menu bar and the keys of a
//! keyboard.

mod draw;
mod settings;

use std::path::{Path, PathBuf};

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::{context, device, share, types};
use byo_kit::{tr, tr_now};

const APP: &str = "org.byo.Player";

/// Of the window, until there is a video
const SIZE: (f64, f64) = (720.0, 440.0);

/// Sound or subtitles in a language
#[derive(Debug, Clone, PartialEq)]
struct Track {
    kind: String,
    id: String,
    label: String,
    is_chosen: bool,
}

/// What plays, and how, as the media daemon says it
#[derive(Debug, Clone, PartialEq)]
struct Playing {
    title: String,
    artist: String,
    album: String,
    /// In seconds
    duration: f64,
    position: f64,
    is_paused: bool,
    is_over: bool,
    /// Up to 1
    volume: f64,
    is_mute: bool,
    speed: f64,
    /// Without zoom. Zero if there is only sound.
    video: (f64, f64),
    repeats: bool,
    tracks: Vec<Track>,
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
            is_over: false,
            volume: 1.0,
            is_mute: false,
            speed: 1.0,
            video: (0.0, 0.0),
            repeats: false,
            tracks: Vec::new(),
        }
    }
}

struct Player {
    out: SharedOut,
    files: Vec<String>,
    at: usize,
    playing: Playing,
    is_open: bool,
    is_asking: bool,
    /// How large the window may be
    largest: (f64, f64),
    /// The window has the size of the video, or someone has chosen another one.
    is_sized: bool,
    is_full: bool,
    is_phone: bool,
    /// Which parts there are in front of the video on a phone: the toolbar, and what is there without a file
    top: (bool, bool),
    has_list: bool,
    doing: byo_kit::activity::Activity,
    /// The one in the list that a menu is about
    asked: usize,
    range: (usize, usize),
    /// The props that the `media-view` has now
    media: Vec<Prop>,
    menus: Parts,
    items: Parts,
    list: bool,
    /// Others have to know what has changed.
    tells: bool,
    settings: Settings,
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

impl Player {
    /// The list of files is shown.
    fn has_side(&self) -> bool {
        self.has_list && self.files.len() > 1 && !self.is_full
    }

    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe("appearance")?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Player"),
            &settings::CARDS,
        );
        settings.start(&out);
        byo_kit::formats::observe(&out);
        Self {
            out,
            files: Vec::new(),
            at: 0,
            playing: Playing::default(),
            is_open: false,
            is_asking: false,
            largest: (1200.0, 680.0),
            is_sized: false,
            is_full: false,
            is_phone: false,
            top: (false, false),
            has_list: false,
            doing: Default::default(),
            asked: 0,
            range: (0, 0),
            media: Vec::new(),
            menus: Parts::default(),
            items: Parts::default(),
            list: false,
            tells: true,
            settings,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    /// Play these instead of what there is.
    fn open(&mut self, files: impl Iterator<Item = String>) {
        let files: Vec<_> = files.flat_map(|f| files_in(&f)).collect();
        if files.is_empty() {
            return;
        }
        self.open_window();
        self.has_list = files.len() > 1 && !self.is_phone;
        self.is_sized = false;
        self.items.clear();
        self.files = files;
        self.play(0);
    }

    fn open_window(&mut self) {
        if !std::mem::replace(&mut self.is_open, true) {
            self.page(draw::window);
        }
    }

    /// On a phone, there is no desktop that the dialog could be on, and nobody expects one before they have asked for it. So our window is
    /// there, which has a button for that.
    fn set_phone(&mut self, is_phone: bool) {
        if std::mem::replace(&mut self.is_phone, is_phone) == is_phone {
            return;
        }
        // There is no space for it next to the video, but there is on a monitor.
        self.has_list = self.files.len() > 1 && !is_phone;
        if is_phone && self.is_asking && !self.is_open {
            self.page(|page| page.remove("file-dialog", "ask"));
            self.is_asking = false;
            self.start();
        }
        self.draw();
    }

    fn play(&mut self, at: usize) {
        let Some(file) = self.files.get(at) else {
            return;
        };
        self.at = at;
        self.playing = Playing {
            title: name_of(file),
            volume: self.playing.volume,
            is_mute: self.playing.is_mute,
            speed: self.playing.speed,
            repeats: self.playing.repeats,
            // Until it is known, it stays how it is.
            video: self.playing.video,
            ..Playing::default()
        };
        let path = val("path", &**file);
        self.page(|page| page.patch("app-window", "w", &[path]));
        self.tells = true;
        let is_same = get(&self.media, "path") == Some(self.files[at].as_str());
        self.draw();
        if is_same {
            // For the media daemon, nothing is different then.
            self.say("seek", &[val("position", "0")]);
            self.say("play", &[]);
        }
    }

    fn share(&self, at: usize, seat: &str) -> bool {
        let Some(file) = self.files.get(at) else {
            return false;
        };
        let name = if file.contains("://") { "url" } else { "paths" };
        let what = vec![val(name, &**file)];
        self.page(|page| share::ask("share", "w", what, seat, page));
        true
    }

    /// Tell the media daemon what to do.
    fn say(&self, what: &str, props: &[Prop]) {
        self.page(|page| page.message(what, "media", props));
    }

    /// Without anything to play
    fn start(&mut self) {
        if !self.is_phone {
            return self.ask();
        }
        self.open_window();
        self.draw();
    }

    fn ask(&mut self) {
        self.is_asking = true;
        if self.is_phone {
            self.open_window();
            self.draw();
        }
        let mut props = vec![
            val("mode", "open"),
            flag("multiple"),
            val(
                "filters",
                format!(
                    "{}:*.mp4 *.mkv *.webm *.mov *.avi *.mpg *.mpeg *.ogv *.ts *.m4v \
                 *.wmv *.flv *.3gp *.mp3 *.m4a *.m4b *.flac *.ogg *.oga *.opus *.wav *.aac *.wma \
                 *.aiff *.ape *.wv;{}:*",
                    tr!("Videos and music"),
                    tr!("All files")
                ),
            ),
        ];
        props.extend(self.is_open.then(|| val("parent", "w")));
        self.page(|page| page.put("file-dialog", "ask", &props));
    }

    fn close(&mut self) {
        self.settings.close(&self.out);
        self.is_open = false;
        self.files.clear();
        let mut doing = std::mem::take(&mut self.doing);
        self.page(|page| {
            doing.end(page);
            page.remove("media-player", "player");
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        self.media.clear();
        self.top = (false, false);
        self.menus.clear();
        self.items.clear();
        self.list = false;
    }

    /// Something from the menu, the controls, a key, or another program. Returns whether there is
    /// such a thing.
    fn act(&mut self, name: &str) -> bool {
        let set = |name: &str, value: &str| self.say("set", &[val(name, value)]);
        let seek = |by: &str| self.say("seek", &[val("by", by)]);
        let p = &self.playing;
        let (speed, volume) = (p.speed, p.volume);
        match name {
            "play-pause" => self.say("toggle", &[]),
            "play" | "pause" | "stop" => self.say(name, &[]),
            "next" if self.at + 1 < self.files.len() => self.play(self.at + 1),
            // As everywhere, it goes to the beginning first.
            "previous" if p.position > 4.0 || self.at == 0 => {
                self.say("seek", &[val("position", "0")]);
            }
            "previous" => self.play(self.at - 1),
            "next" => {}
            "forward" => seek("10"),
            "back" => seek("-10"),
            "forward-short" => seek("5"),
            "back-short" => seek("-5"),
            "forward-long" => seek("60"),
            "back-long" => seek("-60"),
            "frame" => self.say("step", &[]),
            "frame-back" => self.say("step", &[val("by", "-1")]),
            "faster" => self.set_speed(speed + 0.25),
            "slower" => self.set_speed(speed - 0.25),
            "normal" => self.set_speed(1.0),
            "repeat" => set("loop", if p.repeats { "false" } else { "true" }),
            "louder" => self.set_volume(volume + 0.05),
            "quieter" => self.set_volume(volume - 0.05),
            "mute" => set("muted", if p.is_mute { "false" } else { "true" }),
            "subtitles" => set("subtitles", "next"),
            "no-subtitles" => set("subtitles", "no"),
            "full" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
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
            "settings" => self.settings.show("", &self.out),
            "close" => self.close(),
            _ => match name.split_once('-') {
                Some(("audio", id)) => set("audio", id),
                Some(("sub", id)) => set("subtitles", id),
                _ => return false,
            },
        }
        true
    }

    /// Keys come faster than what the daemon says about it, so this is already known here.
    fn set_speed(&mut self, speed: f64) {
        self.playing.speed = speed.clamp(0.25, 4.0);
        let speed = format!("{:.2}", self.playing.speed);
        self.say("set", &[val("speed", speed)]);
    }

    fn set_volume(&mut self, volume: f64) {
        self.playing.volume = volume.clamp(0.0, 1.0);
        let volume = format!("{:.2}", self.playing.volume);
        self.say("set", &[val("volume", volume)]);
    }

    /// Make the window as large as the video, or as large as fits.
    fn fit_window(&mut self, most: f64) {
        let (width, height) = self.playing.video;
        if width <= 0.0 || height <= 0.0 || self.is_phone {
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

    /// What the media daemon says about what plays
    fn changed(&mut self, props: &[Prop]) {
        let file = self.files.get(self.at).map(String::as_str);
        // It may be about the one before.
        if get(props, "path") != file {
            return;
        }
        let state = get(props, "state").unwrap_or_default();
        let has_next = self.at + 1 < self.files.len() && self.settings.is("play-next");
        if state == "ended" && has_next {
            return self.play(self.at + 1);
        }
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let amount = |name| number(props, name).unwrap_or(0.0);
        let had_video = self.playing.video;
        let is_loading = state == "loading";
        self.playing = Playing {
            title: text("title"),
            artist: text("artist"),
            album: text("album"),
            duration: amount("duration"),
            position: amount("position"),
            is_paused: matches!(state, "paused" | "idle" | "error"),
            is_over: state == "ended",
            volume: amount("volume"),
            is_mute: has(props, "muted"),
            speed: number(props, "speed").unwrap_or(1.0),
            // Until it is known, it stays how it is. A cover isn't a video.
            video: match has(props, "cover") {
                _ if is_loading => had_video,
                true => (0.0, 0.0),
                false => (amount("width"), amount("height")),
            },
            repeats: has(props, "loop"),
            tracks: std::mem::take(&mut self.playing.tracks),
        };
        self.tells = true;
        let video = self.playing.video;
        if !is_loading
            && video.0 > 0.0
            && !std::mem::replace(&mut self.is_sized, true)
            && self.settings.is("fit-window")
        {
            self.fit_window(1.5);
        }
        self.draw();
    }

    /// Sound and subtitles, one per line: `audio 1 chosen English`
    fn read_tracks(&mut self, lines: &str) {
        let tracks = lines.lines().filter_map(|line| {
            let mut words = line.splitn(4, ' ');
            Some(Track {
                kind: words.next()?.to_owned(),
                id: words.next()?.to_owned(),
                is_chosen: words.next()? == "chosen",
                label: words.next()?.to_owned(),
            })
        });
        self.playing.tracks = tracks.collect();
        self.draw();
    }

    /// Tell others what plays.
    fn tell(&self) {
        let p = &self.playing;
        let status = match p.is_paused || p.is_over {
            true => "paused",
            false => "playing",
        };
        let mut can = vec!["play", "pause", "seek", "raise", "previous"];
        can.extend((self.at + 1 < self.files.len()).then_some("next"));
        let ms = |seconds: f64| format!("{:.0}", seconds * 1000.0);
        let mut props = vec![
            val("app", tr!("Player")),
            val("app-id", APP),
            val("title", &*p.title),
            val("status", status),
            val("duration", ms(p.duration)),
            val("position", ms(p.position)),
            val("can", can.join(" ")),
            val("volume", format!("{:.2}", p.volume)),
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
            if !self.files.is_empty() && std::mem::take(&mut self.tells) {
                self.tell();
            }
        }
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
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
                    return false;
                }
                return self.is_open || self.is_asking || self.settings.is_open();
            }
            Command::Upsert { kind, props, .. } if kind == "appearance" => {
                device::expect(device::says_phone(&props));
                self.set_phone(device::is_phone("w"));
            }
            Command::Patch { kind, props, .. }
                if kind == "appearance" && props.iter().any(|p| p.key() == "device") =>
            {
                device::expect(device::says_phone(&props));
                self.set_phone(device::is_phone("w"));
            }
            _ => {}
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { .. } => return true,
        }
        match (id, kind) {
            ("main", "action") if get(props, "name") == Some("settings") => {
                return self.act("settings");
            }
            ("main", "open") => {
                let paths = get(props, "paths").unwrap_or_default().lines();
                let url = get(props, "url").map(str::to_owned);
                self.open(paths.map(str::to_owned).chain(url));
            }
            ("main", "activate") if !self.is_open => self.start(),
            ("main", _) => return false,
            ("player", "activate") => self.page(|page| page.message("activate", "w", &[])),
            ("player", "seek") => {
                let to = number(props, "position").unwrap_or(0.0) / 1000.0;
                self.say("seek", &[val("position", format!("{to:.3}"))]);
            }
            ("player", "set-volume") => {
                self.set_volume(number(props, "volume").unwrap_or(1.0));
            }
            ("player", kind) => return self.act(kind),
            ("w", "close") => self.close(),
            ("w", "configure") => {
                if device::configured("w", props) {
                    self.set_phone(device::is_phone("w"));
                }
                self.is_full = get(props, "mode") == Some("fullscreen");
                if let (Some(width), Some(height)) =
                    (number(props, "max-width"), number(props, "max-height"))
                {
                    self.largest = (width, height);
                }
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => self.page(|page| page.focus("body", seat)),
            ("media", "state") => self.changed(props),
            ("media", "position") => {
                self.playing.position = number(props, "position").unwrap_or(0.0);
            }
            ("media", "tracks") => {
                self.read_tracks(get(props, "tracks").unwrap_or_default());
            }
            ("media", "press") if get(props, "button") == Some("share") => {
                return self.share(self.at, seat);
            }
            ("menu-share", "activate") => return self.share(self.at, seat),
            ("side", "pointerdown") => {
                if !context::is_wanted(props, "item-") {
                    return false;
                }
                let target = get(props, "target").unwrap_or_default();
                let at = target.rsplit("item-").next().unwrap_or_default();
                let at = at.split('-').next().unwrap_or_default();
                self.asked = at.parse().unwrap_or(self.at);
                let items = [
                    ("play", tr!("Play"), true),
                    ("share", tr_now!(share::LABEL), true),
                ];
                self.page(|page| context::open("popup", props, &items, page));
            }
            ("pop-play", "activate") => self.play(self.asked),
            ("pop-share", "activate") => return self.share(self.asked, seat),
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("none-open", "press") => self.ask(),
            ("media", "press") => {
                return self.act(get(props, "button").unwrap_or_default());
            }
            ("body", "keydown") => return self.key(props),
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
            _ => match id.strip_prefix("menu-") {
                Some(name) if kind == "activate" => return self.act(name),
                _ => return false,
            },
        }
        true
    }

    fn key(&mut self, props: &[Prop]) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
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

pub fn run(io: Io, args: Vec<String>) -> i32 {
    let mut player = Player::new(SharedOut::new(io.output));
    let wants_settings = args.iter().any(|a| a == "--settings");
    let args = args.into_iter().filter(|a| a != "--settings");
    let files: Vec<String> = args
        .map(|arg| match arg.contains("://") {
            true => arg,
            false => std::path::absolute(&arg).map_or(arg, |p| p.to_string_lossy().into_owned()),
        })
        .collect();
    match files.is_empty() {
        true if wants_settings => drop(player.act("settings")),
        true => player.start(),
        false => player.open(files.into_iter()),
    }
    byo_kit::input::read_from(io.input, |commands| {
        if byo_kit::formats::is_new(&commands) && player.is_open {
            player.draw();
        }
        for command in commands {
            if !player.command(command) {
                byo::pipes::exit(0);
            }
        }
    });
    0
}

#[cfg(test)]
mod tests;
