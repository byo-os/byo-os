//! The volume of each app, where it plays to, and what is connected to what.
//!
//! `byo-hardware` knows about sound, see `HARDWARE.md`. This shows it in two ways: a list with sliders, and a
//! switchboard with cables.

mod board;
mod cables;
mod draw;
mod model;
mod settings;

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::context;
use byo_kit::keys::is_shortcut;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};

use board::{Board, Point};
use cables::{Line, Pool, Size};
use model::{Model, Wanted};

const APP: &str = "org.byo.Mixer";

const KINDS: [&str; 6] = [
    "audio-system",
    "audio-device",
    "audio-stream",
    "audio-port",
    "audio-link",
    // For their icons
    "application",
];

/// How often to ask how loud everything is
const LEVELS: Duration = Duration::from_millis(66);

/// How much of a level is left the next time, if it is quieter then
const FALL: f64 = 0.75;

/// How much the keys change the volume
const STEP: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Mixer,
    Switchboard,
}

impl Mode {
    pub const ALL: [Self; 2] = [Self::Mixer, Self::Switchboard];

    pub fn name(self) -> &'static str {
        match self {
            Self::Mixer => "mixer",
            Self::Switchboard => "switchboard",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mixer => "Mixer",
            Self::Switchboard => "Switchboard",
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// A cable that someone drags
struct Pull {
    /// The socket that it is from, whose number can change
    id: String,
    is_out: bool,
    at: Point,
    /// Where it would be plugged in now
    target: Option<usize>,
}

/// How loud everything is, and what is known about asking for that
#[derive(Default)]
struct Levels {
    now: HashMap<String, f64>,
    /// What was asked about, by the number of the question
    asked: HashMap<u64, String>,
    /// These can't be heard.
    deaf: HashSet<String>,
    /// How wide each bar is, as it was sent
    sent: HashMap<String, u32>,
    /// The question that is answered with the next frame, which doesn't happen while nobody can see the window
    frame: Option<u64>,
    /// When to ask again
    next: Option<Instant>,
}

struct App {
    out: SharedOut,
    tree: ObjectTree,
    wanted: Wanted,
    model: Model,
    settings: Settings,
    /// What someone has started this for
    first_mode: Option<Mode>,
    is_open: bool,
    pub is_full: bool,
    /// The first stream of each app whose streams are shown one by one
    open: HashSet<String>,

    board: Board,
    /// Of the table with the cards
    size: Size,
    pull: Option<Pull>,
    /// The cable that someone has clicked on: the IDs of its sockets
    picked: Option<(String, String)>,
    pool: Pool,
    /// What the picture of the cables was made for
    painted: Option<(Size, Vec<Line>)>,
    shows_buffer: bool,

    levels: Levels,
    next: u64,
    is_dirty: bool,
    drawn: draw::Drawn,
}

fn is_of_sound(kind: &str) -> bool {
    KINDS.contains(&kind)
}

/// How much of a bar is filled for a peak, in percent. It begins at -60 dB, as we hear it like that.
fn share_of(peak: f64) -> u32 {
    if peak <= 0.0 {
        return 0;
    }
    let decibels = 20.0 * peak.log10();
    (((decibels + 60.0) / 60.0).clamp(0.0, 1.0) * 100.0).round() as u32
}

impl App {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe_many(&KINDS)?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(settings::DOMAIN, APP, "Audio Mixer", &settings::CARDS);
        settings.start(&out);
        Self {
            out,
            tree: ObjectTree::new(),
            wanted: Wanted::new(),
            model: Model::default(),
            settings,
            first_mode: None,
            is_open: false,
            is_full: false,
            open: HashSet::new(),
            board: Board::default(),
            size: Size::default(),
            pull: None,
            picked: None,
            pool: Pool::default(),
            painted: None,
            shows_buffer: false,
            levels: Levels::default(),
            next: 0,
            is_dirty: false,
            drawn: draw::Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.is_dirty = true;
    }

    pub fn mode(&self) -> Mode {
        match self.settings.get("mode") {
            "switchboard" if self.model.can_link => Mode::Switchboard,
            _ => Mode::Mixer,
        }
    }

    /// Whether levels of outputs or inputs are shown
    pub fn hears(&self, is_output: bool) -> bool {
        self.model.can_hear
            && self.settings.is("levels")
            && (is_output || self.settings.is("input-level"))
    }

    fn set_mode(&mut self, mode: Mode) {
        self.settings.set("mode", mode.name(), &self.out);
        self.forget_pull();
        self.is_dirty = true;
    }

    fn message(&self, kind: &str, id: &str, props: &[Prop]) {
        let id = self.model.whole(id);
        self.page(|page| page.message(kind, &id, props));
    }

    // -- Drawing ----------------------------------------------------------------

    /// Once everything that has come is known
    fn draw(&mut self) {
        if !self.is_open || !std::mem::take(&mut self.is_dirty) {
            return;
        }
        self.model = Model::read(&self.tree, &self.wanted);
        let ids: HashSet<&String> = self.model.streams.iter().map(|s| &s.id).collect();
        self.open.retain(|id| ids.contains(id));
        let is_there =
            |id: &String| ids.contains(id) || self.model.devices.iter().any(|d| d.id == *id);
        self.levels.now.retain(|id, _| is_there(id));
        self.levels.deaf.retain(is_there);
        self.lay_out();

        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut self.drawn);
        drawn.update(self, &mut page);
        self.drawn = drawn;
        self.draw_cables(&mut page);
        if !page.commands.is_empty() {
            // Bars that were made again are empty.
            self.levels.sent.clear();
        }
        self.draw_levels(&mut page);
        page.send(&self.out);
    }

    fn lay_out(&mut self) {
        let has_channels = self.settings.is("channels");
        self.board = Board::new(&self.model, self.size.width, has_channels);
        if let Some(pull) = &mut self.pull {
            let from = self.board.socket(&pull.id, pull.is_out);
            pull.target = from.and_then(|from| self.board.target(from, pull.at));
            if from.is_none() {
                self.pull = None;
            }
        }
        if self.picked_cable().is_none() {
            self.picked = None;
        }
    }

    /// The number of the cable that someone has clicked on
    pub fn picked_cable(&self) -> Option<usize> {
        let (from, to) = self.picked.as_ref()?;
        let (from, to) = (
            self.board.socket(from, true)?,
            self.board.socket(to, false)?,
        );
        let mut cables = self.board.cables.iter();
        cables.position(|c| (c.from, c.to) == (from, to))
    }

    fn lines(&self) -> Vec<Line> {
        let board = &self.board;
        let picked = self.picked_cable();
        let cables = board.cables.iter().enumerate();
        let cables = cables.map(|(i, cable)| Line {
            curve: board.curve_of(cable),
            color: draw::color(board, cable.from),
            is_picked: picked == Some(i),
        });
        let pulled = self.pull.as_ref().and_then(|pull| {
            let from = board.socket(&pull.id, pull.is_out)?;
            let start = board.sockets[from].at;
            let end = pull.target.map_or(pull.at, |t| board.sockets[t].at);
            let (curve, source) = match pull.is_out {
                true => (board::curve(start, end), from),
                false => (board::curve(end, start), pull.target.unwrap_or(from)),
            };
            Some(Line {
                curve,
                color: draw::color(board, source),
                is_picked: false,
            })
        });
        cables.chain(pulled).collect()
    }

    fn draw_cables(&mut self, page: &mut Page) {
        let is_board = self.mode() == Mode::Switchboard;
        if !is_board || self.size.width <= 0.0 || self.size.height <= 0.0 {
            if std::mem::take(&mut self.shows_buffer) {
                page.patch("view", "cables", &[Prop::remove("background-image")]);
                page.remove("buffer", "cable-pixels");
                self.pool.leave();
                self.painted = None;
            }
            return;
        }
        let new = (self.size, self.lines());
        if self.painted.as_ref() == Some(&new) {
            return;
        }
        match self.pool.draw(self.size, &new.1) {
            Ok(Some(props)) => {
                page.put("buffer", "cable-pixels", &props);
                if !std::mem::replace(&mut self.shows_buffer, true) {
                    let image = [val("background-image", "$buf(cable-pixels)")];
                    page.patch("view", "cables", &image);
                }
                self.painted = Some(new);
            }
            // `.release` comes, and then it is drawn again.
            Ok(None) => {}
            Err(e) => {
                tracing::warn!("can't draw the cables: {e}");
                // There won't be memory for it a moment later, either.
                self.painted = Some(new);
            }
        }
    }

    // -- Levels -----------------------------------------------------------------

    fn draw_levels(&mut self, page: &mut Page) {
        for (name, ids) in draw::bars(self) {
            let level = |id: &String| self.levels.now.get(id).copied().unwrap_or(0.0);
            let share = share_of(ids.iter().map(level).fold(0.0, f64::max));
            if self.levels.sent.get(&name) != Some(&share) {
                let width = [val("width", format!("{share}%"))];
                page.patch("view", &format!("bar-{name}"), &width);
                self.levels.sent.insert(name, share);
            }
        }
    }

    /// Those that have a bar
    fn heard(&self) -> Vec<String> {
        if !self.is_open {
            return Vec::new();
        }
        let ids = draw::bars(self).into_iter().flat_map(|(_, ids)| ids);
        let ids: HashSet<String> = ids.filter(|id| !self.levels.deaf.contains(id)).collect();
        ids.into_iter().collect()
    }

    /// How long until there is something to do without being told
    fn patience(&self, now: Instant) -> Option<Duration> {
        if self.levels.frame.is_some() || self.heard().is_empty() {
            return None;
        }
        let next = self.levels.next.unwrap_or(now);
        Some(next.saturating_duration_since(now))
    }

    fn ask_levels(&mut self, now: Instant) {
        if self.patience(now) != Some(Duration::ZERO) {
            return;
        }
        // Whatever wasn't answered since isn't of interest any more.
        self.levels.asked.clear();
        let ids = self.heard();
        self.next += 1;
        let frame = self.next;
        self.levels.frame = Some(frame);
        self.levels.next = Some(now + LEVELS);
        let none = [] as [Prop; 0];
        let mut page = Page::new(());
        page.write(|em| em.request("frame", frame, "body", &none));
        for id in ids {
            self.next += 1;
            let (seq, whole) = (self.next, self.model.whole(&id));
            page.write(|em| em.request("level", seq, &whole, &none));
            self.levels.asked.insert(seq, id);
        }
        page.send(&self.out);
    }

    fn answer(&mut self, seq: u64, props: &[Prop]) {
        if self.levels.frame == Some(seq) {
            self.levels.frame = None;
            return;
        }
        let Some(id) = self.levels.asked.remove(&seq) else {
            return;
        };
        let old = self.levels.now.remove(&id).unwrap_or(0.0);
        match number(props, "peak") {
            Some(peak) => {
                self.levels.now.insert(id, peak.max(old * FALL));
            }
            None => {
                self.levels.deaf.insert(id);
            }
        }
        // All of them have come.
        if self.levels.asked.is_empty() {
            let mut page = Page::new(());
            self.draw_levels(&mut page);
            page.send(&self.out);
        }
    }

    // -- Changing something -----------------------------------------------------

    fn set_volume(&mut self, ids: &[String], volume: f64, is_over: bool) {
        for id in ids {
            self.message("set", id, &[val("volume", format!("{volume:.2}"))]);
            let whole = self.model.whole(id);
            self.wanted.insert(whole, (volume, is_over));
        }
        self.is_dirty = true;
    }

    fn toggle_mute(&self, ids: &[String]) {
        let muted = !self.model.is_muted(ids);
        for id in ids {
            self.message("set", id, &[val("muted", muted.to_string())]);
        }
    }

    fn connect(&self, a: usize, b: usize, kind: &str) {
        let (a, b) = (&self.board.sockets[a], &self.board.sockets[b]);
        let (from, to) = if a.is_out { (a, b) } else { (b, a) };
        let to = self.model.whole(&to.id);
        self.message(kind, &from.id, &[val("to", to)]);
    }

    /// Something from the menu, the toolbar or a shortcut. Returns whether there is such a thing.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !draw::can(self, name) {
            return false;
        }
        if let Some(mode) = Mode::by_name(name) {
            self.set_mode(mode);
            return true;
        }
        let output = self.model.usual(true).map(|d| {
            let wanted = self.wanted.get(&self.model.whole(&d.id));
            (d.id.clone(), wanted.map_or(d.volume, |(volume, _)| *volume))
        });
        match name {
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.is_open = false,
            "delete" => {
                if let Some(at) = self.picked_cable() {
                    let cable = &self.board.cables[at];
                    self.connect(cable.from, cable.to, "unlink");
                }
            }
            "louder" | "quieter" => {
                if let Some((id, volume)) = output {
                    let step = if name == "louder" { STEP } else { -STEP };
                    // It isn't made quieter by the key that makes it louder.
                    let volume = (volume + step).clamp(0.0, volume.max(1.0));
                    self.set_volume(&[id], volume, true);
                }
            }
            "mute" => {
                if let Some((id, _)) = output {
                    self.toggle_mute(&[id]);
                }
            }
            "channels" => {
                let has_channels = !self.settings.is("channels");
                self.settings
                    .set("channels", &has_channels.to_string(), &self.out);
                self.forget_pull();
                self.is_dirty = true;
            }
            "toolbar" => {
                let seat = (!seat.is_empty()).then(|| val("seat", seat));
                self.page(|page| page.message("customize", "bar-top", seat.as_slice()));
            }
            "full" => {
                let message = match self.is_full {
                    true => "unfullscreen",
                    false => "fullscreen",
                };
                self.page(|page| page.message(message, "w", &[]));
            }
            _ => return false,
        }
        true
    }

    // -- Events -----------------------------------------------------------------

    fn forget_pull(&mut self) {
        self.pull = None;
        self.picked = None;
    }

    /// Returns whether it was handled, and whether the pointer is needed until it is released.
    fn pointer(&mut self, kind: &str, props: &[Prop]) -> (bool, bool) {
        let at = |name| number(props, name).unwrap_or(0.0);
        let point = (at("x"), at("y"));
        match kind {
            "resize" => {
                let size = Size {
                    width: at("width"),
                    height: at("height"),
                    scale: number(props, "scale").unwrap_or(2.0),
                };
                self.is_dirty |= self.size != size;
                self.size = size;
            }
            "pointerdown" => {
                let seat = get(props, "seat").unwrap_or_default();
                self.page(|page| page.focus("body", seat));
                return (true, self.press(props, point));
            }
            "pointermove" => {
                if let Some(pull) = &mut self.pull {
                    pull.at = point;
                    self.is_dirty = true;
                }
            }
            "pointerup" => {
                if let Some(pull) = self.pull.take() {
                    self.is_dirty = true;
                    let from = self.board.socket(&pull.id, pull.is_out);
                    let ends = from.and_then(|f| Some((f, self.board.target(f, point)?)));
                    if let Some((from, to)) = ends {
                        self.connect(from, to, "link");
                    }
                }
            }
            "lostpointercapture" | "pointercancel" => {
                self.is_dirty |= self.pull.take().is_some();
            }
            _ => return (false, false),
        }
        (true, false)
    }

    /// Returns whether a cable is dragged now.
    fn press(&mut self, props: &[Prop], point: Point) -> bool {
        self.is_dirty = true;
        let button = get(props, "button").unwrap_or("0");
        self.forget_pull();
        let socket = self.board.hit(point).filter(|_| button == "0");
        if let Some(socket) = socket.map(|s| &self.board.sockets[s]) {
            self.pull = Some(Pull {
                id: socket.id.clone(),
                is_out: socket.is_out,
                at: point,
                target: None,
            });
            return true;
        }
        let Some(cable) = self.board.hit_cable(point) else {
            return false;
        };
        let cable = &self.board.cables[cable];
        let id = |socket: usize| self.board.sockets[socket].id.clone();
        self.picked = Some((id(cable.from), id(cable.to)));
        if button == "2" {
            let items = [("delete", "Disconnect", true)];
            self.page(|page| context::open("popup", props, &items, page));
        }
        false
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let found = items.find(|(_, _, keys)| !keys.is_empty() && is_shortcut(keys, props));
        if let Some((name, ..)) = found {
            return self.act(name, seat);
        }
        let mods = ["mod-ctrl", "mod-alt", "mod-meta"];
        if mods.iter().any(|m| has(props, m)) {
            return false;
        }
        match get(props, "key").unwrap_or_default() {
            "Delete" | "Backspace" => self.act("delete", seat),
            "Escape" if self.pull.is_some() || self.picked.is_some() => {
                self.forget_pull();
                self.is_dirty = true;
                true
            }
            _ => false,
        }
    }

    /// The same as for [`App::pointer`]
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> (bool, bool) {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return (true, false),
            Heard::Changed { key, is_first } => {
                self.is_dirty = true;
                // What was saved comes after what someone wants now.
                if let Some(mode) = self.first_mode.take_if(|_| is_first && key == "mode") {
                    self.set_mode(mode);
                }
                return (true, false);
            }
        }
        if id == "table" {
            return self.pointer(kind, props);
        }
        let (part, rest) = id.split_once('-').unwrap_or((id, ""));
        let is_handled = match (part, kind) {
            ("main", "activate") => {
                self.show();
                true
            }
            ("main", "action") => {
                self.show();
                self.act(get(props, "name").unwrap_or_default(), seat)
            }
            ("main", "quit") | ("w", "close") => {
                self.is_open = false;
                true
            }
            ("w", "configure") => {
                self.is_full = get(props, "mode") == Some("fullscreen");
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", "w", &size));
                }
                true
            }
            ("w", "activate") => {
                self.page(|page| page.focus("body", seat));
                true
            }
            ("body", "keydown") => self.key(props, seat),
            ("do", "press") | ("menu" | "pop", "activate") => self.act(rest, seat),
            ("popup", "close") => {
                self.page(|page| page.remove("popup", "popup"));
                true
            }
            ("mode", "change") => Mode::by_name(value).is_some_and(|mode| {
                self.set_mode(mode);
                true
            }),
            ("open", "pointerdown") => {
                if !self.open.remove(rest) {
                    self.open.insert(rest.to_owned());
                }
                self.is_dirty = true;
                true
            }
            ("choose", "change") => {
                self.message("set", value, &[val("chosen", "true")]);
                true
            }
            ("to", "change") => {
                let device = match value {
                    "mixed" => return (true, false),
                    "default" => String::new(),
                    device => self.model.whole(device),
                };
                for id in self.model.meant(rest) {
                    self.message("set", &id, &[val("device", &*device)]);
                }
                true
            }
            ("mute", "press") => {
                self.toggle_mute(&self.model.meant(rest));
                true
            }
            ("level", "input" | "change") => {
                let ids = self.model.meant(rest);
                let volume = value.parse::<f64>().ok().filter(|v| v.is_finite());
                if let Some(volume) = volume {
                    self.set_volume(&ids, volume.clamp(0.0, 1.5), kind == "change");
                }
                true
            }
            _ => false,
        };
        (is_handled, false)
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Upsert {
                ref kind, ref id, ..
            }
            | Command::Patch {
                ref kind, ref id, ..
            } if is_of_sound(kind) => {
                self.wanted
                    .retain(|w, (_, is_over)| w.as_str() != id.as_ref() || !*is_over);
                self.learn(command);
            }
            Command::Destroy { ref kind, .. } if is_of_sound(kind) => self.learn(command),
            Command::Response { seq, props, .. } => self.answer(seq, &props),
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Message { kind, props, .. } if kind.as_str() == "release" => {
                if let Some(error) = get(&props, "error") {
                    tracing::warn!("the cables can't be shown: {error}");
                }
                self.pool
                    .release(number(&props, "frame").unwrap_or(0.0) as u64);
                // Something could have waited for the memory.
                self.is_dirty |= self.shows_buffer;
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let (is_handled, captures) = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                answer.extend(captures.then(|| val("capture", "true")));
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return self.is_open;
            }
            _ => {}
        }
        true
    }

    fn learn(&mut self, command: Command) {
        self.tree.apply(&[command], str::to_owned, |_, _| ());
        self.is_dirty = true;
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        commands.into_iter().all(|c| self.command(c))
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let mut app = App::new(SharedOut::new(io::stdout()));
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    app.show();
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--settings" => {
                app.act("settings", "");
            }
            "--switchboard" => {
                app.first_mode = Some(Mode::Switchboard);
                app.set_mode(Mode::Switchboard);
            }
            _ => {}
        }
    }
    loop {
        app.draw();
        app.ask_levels(Instant::now());
        let first = match app.patience(Instant::now()) {
            Some(wait) => inputs.recv_timeout(wait),
            None => inputs.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match first {
            Ok(commands) => {
                // The pointer can be faster than the screen, so it is drawn once for all that is there.
                let mut all = std::iter::once(commands).chain(inputs.try_iter());
                if !all.all(|commands| app.commands(commands)) {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests;
