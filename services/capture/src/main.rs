//! Pictures and videos of the screen, as on a Mac. See `CAPTURE.md`.
//!
//! The compositor shares what is on the screen with us. Choosing what of it, saving it and all that one sees
//! meanwhile is here.

mod draw;
mod eyedropper;
mod geometry;
mod picture;
mod pixels;
mod record;
mod settings;
mod tool;
mod windows;

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use byo::screens::Screens;
use byo::{Command, Prop, memory, mime};
use byo_capture::{encoder, names, sound, videos};
use byo_kit::component;
use byo_kit::icons::Picture;
use byo_kit::opening;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::{Page, Parts, shorten};
use byo_kit::props::{get, has, number};
use byo_kit::tr;
use byo_kit::uri;

use crate::eyedropper::{Screen, hex};
use crate::geometry::{Point, Rect};
use crate::picture::Shared;
use crate::record::{Options, Recorder, Said};
use crate::settings::{Mode, Settings, store};
use crate::tool::{Tool, What};
use crate::windows::{Windows, view_of};

const APP: &str = "org.byo.Screenshot";

/// The object that others can ask to show the bar
const SELF: &str = "capture";

/// The view that fills the screen. Pictures are of that.
const SCREEN: &str = "screen";

/// With several, that is only the main one, and this is all of them.
const ALL_SCREENS: &str = "all-screens";

/// Keys that work everywhere. With Control, the picture goes to the clipboard.
const KEYS: [(&str, &str); 6] = [
    ("key-screen", "Meta+Shift+Digit3 PrintScreen"),
    ("key-screen-copy", "Ctrl+Meta+Shift+Digit3 Ctrl+PrintScreen"),
    ("key-area", "Meta+Shift+Digit4 Shift+PrintScreen"),
    (
        "key-area-copy",
        "Ctrl+Meta+Shift+Digit4 Ctrl+Shift+PrintScreen",
    ),
    ("key-bar", "Meta+Shift+Digit5"),
    ("key-stop", "Ctrl+Meta+Escape"),
];

const FILE_TYPES: [&str; 3] = [
    "text/uri-list",
    "x-special/gnome-copied-files",
    "text/plain",
];

/// How long the small picture is in the corner
const SHOWN: Duration = Duration::from_secs(6);

/// How far one has to move it until it is dragged
const FAR: f64 = 4.0;

/// How long the compositor still says that the screen is recorded after we have stopped
const AFTERWARDS: Duration = Duration::from_secs(6);

/// Someone else gets up to this much in a message, see `CLIPBOARD.md`.
const INLINE: u64 = 32 * 1024 * 1024;

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    /// The orchestrator has gone.
    End,
    Saved(Result<Saved, String>),
    /// From the recorder with this number
    Said(u64, Said),
    Inputs(Vec<sound::Input>),
    Recovered(Vec<PathBuf>),
    /// For the `?color` with this number
    Screen(u64, Result<Screen, String>),
}

/// A picture that is a file now
struct Saved {
    data: Vec<u8>,
    small: Picture,
    /// Without one, it is for the clipboard.
    path: Option<PathBuf>,
    seat: String,
}

/// What an answer is for
enum Asked {
    Picture {
        seat: String,
        is_copy: bool,
    },
    /// For the recorder with this number
    Frame(u64),
    /// Where the window is that this `window-info` is about
    Place(String),
    /// To take a color from
    Colors(u64),
    /// For the `?pixels` with this number, and how many it wants
    Pixels(u64, u32),
    /// Something that isn't about pictures, and what to say if it doesn't work
    Other(&'static str),
}

/// Someone takes a color from the screen.
struct Eyedropper {
    /// Which `?color` it is for
    number: u64,
    /// What that has to be answered with
    seq: u64,
    seat: String,
    /// Without one, nothing is shown yet.
    screen: Option<Screen>,
    at: Point,
    magnifier: Option<Image>,
}

/// What is taken once the time is over
struct Countdown {
    what: What,
    seat: String,
    is_copy: bool,
    is_video: bool,
    at: Instant,
    /// What it shows
    seconds: u64,
}

/// The small picture
struct Corner {
    path: PathBuf,
    image: Image,
    is_video: bool,
    /// While the pointer is there, it stays.
    until: Option<Instant>,
    /// Where it is pressed
    pressed: Option<Point>,
    /// It also stays while someone chooses who gets it, next to it.
    is_shared: bool,
}

impl Corner {
    /// When it goes by itself
    fn end(&self) -> Option<Instant> {
        self.until.filter(|_| !self.is_shared)
    }
}

struct Recording {
    number: u64,
    recorder: Recorder,
    area: Option<Rect>,
    /// The recorder can take another picture.
    is_ready: bool,
    is_asked: bool,
    is_paused: bool,
    /// When the last one was on the screen
    last: String,
    /// Not before that
    next: Instant,
    /// Since when it is only being saved
    stopped: Option<Instant>,
    has_task: bool,
}

/// Something that was copied, for as long as nobody copies something else
struct Clip {
    id: String,
    file: File,
}

struct Capture {
    out: SharedOut,
    sender: Sender<Input>,
    /// What others know us as
    client: String,
    settings: Settings,
    /// All screens together
    screen: Rect,
    /// The main one, which is the only one most of the time
    main: Rect,
    known: Screens,
    /// There is a view of all screens.
    has_all: bool,
    /// Which others are still to be taken, and for which seat
    waiting: Vec<(Rect, String)>,
    windows: Windows,
    tool: Option<Tool>,
    eyedropper: Option<Eyedropper>,
    parts: Parts,
    inputs: Vec<sound::Input>,
    countdown: Option<Countdown>,
    corner: Option<Corner>,
    recording: Option<Recording>,
    /// Those of the compositor that say that someone does
    signs: HashSet<String>,
    /// Until then, these may still be about us.
    quiet: Instant,
    has_others: bool,
    has_dot: bool,
    /// The picture in the menu bar, once it was needed
    sign: Option<Image>,
    /// By seat
    clips: HashMap<String, Clip>,
    /// Files that are being dragged, by the ID of the `drag`
    drags: HashMap<String, PathBuf>,
    requests: u64,
    asked: HashMap<u64, Asked>,
    next: u64,
    now: Instant,
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, id)| id)
}

fn seat_prop(seat: &str) -> Option<Prop> {
    (!seat.is_empty()).then(|| val("seat", seat))
}

fn point(props: &[Prop]) -> Point {
    Point {
        x: number(props, "client-x").unwrap_or(0.0),
        y: number(props, "client-y").unwrap_or(0.0),
    }
}

/// Make a file of a picture, which takes a moment.
fn save(shared: &Shared, seat: String, folder: Option<&Path>) -> Result<Saved, String> {
    let failed = |e: String| tr!("The screenshot couldn’t be saved: {error}", error = e);
    let picture = shared.read().map_err(|e| failed(e.to_string()))?;
    let data = picture::to_png(&picture, shared.scale).map_err(|e| failed(e.to_string()))?;
    let path = folder.map(|folder| {
        let title = names::title(tr!("Screenshot"), &jiff::Zoned::now());
        names::save(folder, &title, "png", &data)
            .map_err(|e| failed(format!("{}: {e}", folder.display())))
    });
    Ok(Saved {
        path: path.transpose()?,
        small: picture.shrink(400),
        data,
        seat,
    })
}

impl Capture {
    fn new(out: SharedOut, sender: Sender<Input>, client: String) -> Self {
        let now = Instant::now();
        Self {
            out,
            sender,
            client,
            settings: Settings::default(),
            screen: Rect::of_screen((1280.0, 800.0)),
            main: Rect::of_screen((1280.0, 800.0)),
            known: Screens::default(),
            has_all: false,
            waiting: Vec::new(),
            windows: Windows::default(),
            tool: None,
            eyedropper: None,
            parts: Parts::default(),
            inputs: Vec::new(),
            countdown: None,
            corner: None,
            recording: None,
            signs: HashSet::new(),
            quiet: now,
            has_others: false,
            has_dot: false,
            sign: None,
            clips: HashMap::new(),
            drags: HashMap::new(),
            requests: 0,
            asked: HashMap::new(),
            next: 0,
            now,
        }
    }

    fn start(&self) {
        byo_kit::formats::observe(&self.out);
        self.out.batch(|em| {
            em.observe_many(&[
                "window-info",
                "space",
                "screen",
                "screen-recording",
                "clipboard",
            ])
        });
        self.page(|page| {
            page.put("capture-tool", SELF, &[flag("colors"), flag("pixels")]);
            let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
            let screen = [
                val("order", "-1000"),
                val("class", class),
                val("events", "resize"),
                flag("whole-screen"),
            ];
            page.put("view", SCREEN, &screen);
            for (id, keys) in KEYS {
                page.put("shortcut", id, &[val("keys", keys)]);
            }
            Settings::ask(page);
        });
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop], asked: Asked) {
        self.requests += 1;
        let seq = self.requests;
        self.asked.insert(seq, asked);
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    /// Something that people should know, and isn't on the screen otherwise
    fn note(&mut self, title: &str, text: &str) {
        self.next += 1;
        let id = format!("note-{}", self.next);
        let props = [
            val("app", tr!("Screenshot")),
            val("app-id", APP),
            val("icon", "camera-photo"),
            val("summary", title),
            val("body", text),
        ];
        self.page(|page| page.put("notification", &id, &props));
    }

    // -- Several screens ------------------------------------------------------------------

    fn has_several(&self) -> bool {
        self.known.len() > 1
    }

    /// Screens were added, removed or moved, or one has another size.
    fn change_screens(&mut self) {
        let places = self.known.iter().map(|s| Rect::of_place(&s.whole()));
        let all = places.reduce(|all, one| all.with(&one));
        let has_several = self.has_several();
        let had_all = std::mem::replace(&mut self.has_all, has_several);
        self.screen = all.filter(|_| has_several).unwrap_or(self.main);
        if has_several {
            let all = self.screen;
            self.page(|page| draw::all_screens(ALL_SCREENS, &all, page));
        } else if had_all {
            self.page(|page| page.remove("view", ALL_SCREENS));
        }
        self.draw();
    }

    /// The one that shows a point
    fn screen_at(&self, at: Point) -> Rect {
        match self.known.at(at.x, at.y).filter(|_| self.has_several()) {
            Some(screen) => Rect::of_place(&screen.whole()),
            None => self.main,
        }
    }

    /// The one that someone uses
    fn used_screen(&self) -> Rect {
        let screen = self.windows.screen().and_then(|id| self.known.get(id));
        let screen = screen.filter(|_| self.has_several());
        screen.map_or(self.main, |s| Rect::of_place(&s.whole()))
    }

    /// What the compositor has to be asked about a part of the screens, or about all
    fn part(&self, area: Option<&Rect>) -> (&'static str, Option<Prop>) {
        if !self.has_several() {
            return (SCREEN, area.map(|a| val("area", a.write())));
        }
        let part = area.map(|a| Rect {
            x: a.x - self.screen.x,
            y: a.y - self.screen.y,
            ..*a
        });
        (ALL_SCREENS, part.map(|a| val("area", a.write())))
    }

    /// One after the other, as each gets its own file.
    fn take_next_screen(&mut self) {
        if self.waiting.is_empty() {
            return;
        }
        let (screen, seat) = self.waiting.remove(0);
        self.take_now(&What::Area(screen), seat, false, false);
    }

    /// All of the screen, or a picture of each
    fn take_screens(&mut self, seat: &str, is_copy: bool) {
        if !self.has_several() {
            return self.take_now(&What::Screen, seat.to_owned(), is_copy, false);
        }
        if is_copy || self.settings.save_to == "clipboard" {
            let screen = self.used_screen();
            return self.take_now(&What::Area(screen), seat.to_owned(), is_copy, false);
        }
        // The picture of the main one, which comes first, is what is shown in the end.
        let seen = self.known.iter().rev().filter(|s| s.of.is_none());
        let places = seen.map(|s| (Rect::of_place(&s.whole()), seat.to_owned()));
        self.waiting = places.collect();
        self.take_next_screen();
    }

    // -- Choosing what to take ----------------------------------------------------------

    fn open(&mut self, seat: &str, mode: Mode, has_bar: bool, is_copy: bool) {
        self.close();
        self.cancel();
        let mut area = self.settings.area;
        if self.has_several() {
            area = area.or_else(|| Some(geometry::suggested(&self.used_screen())));
        }
        let tool = Tool::new(seat, mode, has_bar, is_copy, area);
        self.page(|page| draw::overlay(&tool, page));
        self.tool = Some(tool);
        self.draw();
        self.page(|page| page.focus("keys", seat));
        if has_bar {
            let sender = self.sender.clone();
            std::thread::spawn(move || drop(sender.send(Input::Inputs(sound::inputs()))));
        }
        self.find_windows();
    }

    fn close(&mut self) {
        if self.tool.take().is_some() {
            self.parts.clear();
            self.page(|page| page.remove("view", "overlay"));
        }
        self.end_color(&[val("error", "cancelled")]);
    }

    fn draw(&mut self) {
        let Some(tool) = &self.tool else {
            return;
        };
        let mut parts = draw::tool(tool, &self.settings, &self.screen);
        if self.has_several() {
            parts.insert(0, draw::everywhere(&self.screen));
        }
        let mut page = Page::new(());
        self.parts.update("overlay", parts, &mut page);
        page.send(&self.out);
    }

    /// The pointer over it, and whether it is behind menus, may be different now.
    fn draw_overlay(&mut self) {
        if let Some(tool) = &self.tool {
            let props = draw::overlay_props(tool);
            self.page(|page| page.patch("view", "overlay", &props));
        }
    }

    /// Ask where the windows are, if one is to be chosen.
    fn find_windows(&mut self) {
        if self.tool.as_ref().is_none_or(|t| t.mode != Mode::Window) {
            return;
        }
        let shown: Vec<_> = self.windows.shown().cloned().collect();
        for id in shown {
            if let Some(view) = view_of(&id) {
                self.ask("measure", &view, &[], Asked::Place(id));
            }
        }
    }

    /// Show which window the pointer is on.
    fn point_at_window(&mut self) {
        let Some(tool) = self.tool.as_mut().filter(|t| t.mode == Mode::Window) else {
            return;
        };
        let window = self.windows.at(tool.pointer);
        let window = window.and_then(|id| self.windows.get(id));
        tool.window = window.and_then(|w| Some((w.rect?, w.title.clone())));
    }

    fn set_mode(&mut self, mode: Mode) {
        let Some(tool) = &mut self.tool else {
            return;
        };
        tool.set_mode(mode);
        if tool.has_bar {
            self.store("mode", mode.name());
        }
        self.find_windows();
        self.point_at_window();
        self.draw_overlay();
        self.draw();
    }

    fn store(&mut self, key: &str, value: &str) {
        // Whoever sends it isn't told about it again.
        self.settings.set(key, value);
        self.page(|page| store(key, value, page));
    }

    fn overlay_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        let screen = self.screen;
        let Some(tool) = &mut self.tool else {
            return false;
        };
        let at = point(props);
        let before = tool.cursor();
        match kind {
            "keydown" => return self.key(props),
            "keyup" => {
                if get(props, "key") == Some(" ") {
                    tool.hold_space(false);
                }
                return true;
            }
            "pointerdown" => match get(props, "button") {
                Some("0") => tool.press(at, &screen),
                _ => return true,
            },
            "pointermove" => {
                tool.moved(at, has(props, "mod-alt"), has(props, "mod-shift"));
            }
            "pointerup" => {
                if get(props, "button") != Some("0") {
                    return true;
                }
                tool.pointer = at;
                let what = match tool.mode {
                    Mode::Window => self.windows.at(at).cloned().map(What::Window),
                    _ => tool.release(&screen),
                };
                if let Some(what) = what {
                    self.take(what);
                    return true;
                }
            }
            _ => return false,
        }
        let after = tool.cursor();
        self.point_at_window();
        if before != after {
            self.draw_overlay();
        }
        self.draw();
        true
    }

    fn key(&mut self, props: &[Prop]) -> bool {
        let screen = self.screen;
        let Some(tool) = &mut self.tool else {
            return false;
        };
        match get(props, "key").unwrap_or_default() {
            "Escape" => self.close(),
            "Enter" => {
                if let Some(what) = tool.chosen(&screen) {
                    self.take(what);
                }
            }
            " " if tool.is_dragging() => tool.hold_space(true),
            // As on a Mac: from an area to a window, and back
            " " if !tool.has_bar && !has(props, "repeat") => {
                let mode = match tool.mode {
                    Mode::Window => Mode::Area,
                    _ => Mode::Window,
                };
                self.set_mode(mode);
            }
            // Tab and so on are for the bar.
            _ => return false,
        }
        true
    }

    /// Something was chosen.
    fn take(&mut self, what: What) {
        let Some(tool) = &self.tool else {
            return;
        };
        let (seat, is_copy, at) = (tool.seat.clone(), tool.is_copy, tool.pointer);
        let (is_video, has_bar) = (tool.mode.records(), tool.has_bar);
        if is_video && !encoder::is_there() {
            return;
        }
        if let What::Area(area) = &what
            && has_bar
        {
            self.store("area", &area.write());
        }
        let what = match what {
            // The one with the pointer, which is where Capture was pressed.
            What::Screen if self.has_several() => What::Area(self.screen_at(at)),
            what => what,
        };
        self.close();
        let wait = if has_bar { self.settings.timer } else { 0 };
        if wait == 0 {
            return self.take_now(&what, seat, is_copy, is_video);
        }
        let seconds = u64::from(wait);
        self.countdown = Some(Countdown {
            what,
            seat,
            is_copy,
            is_video,
            at: self.now + Duration::from_secs(seconds),
            seconds,
        });
        self.page(|page| draw::countdown(seconds, page));
    }

    fn cancel(&mut self) -> Option<Countdown> {
        let countdown = self.countdown.take()?;
        self.page(|page| page.remove("view", "countdown"));
        Some(countdown)
    }

    fn take_now(&mut self, what: &What, seat: String, is_copy: bool, is_video: bool) {
        // It isn't on the picture itself.
        self.close_corner();
        if is_video {
            return self.record(what);
        }
        let mut props = Vec::new();
        let target = match what {
            What::Window(id) => {
                props.push(flag("alone"));
                props.extend((!self.settings.has_shadow).then(|| flag("bare")));
                view_of(id).unwrap_or_default()
            }
            What::Area(area) => {
                let (target, area) = self.part(Some(area));
                props.extend(area);
                target.to_owned()
            }
            What::Screen => SCREEN.to_owned(),
        };
        // A window alone has no pointer.
        let has_pointer = self.settings.has_pointer && !matches!(what, What::Window(_));
        props.extend(has_pointer.then(|| flag("pointer")));
        let asked = Asked::Picture { seat, is_copy };
        self.ask("screenshot", &target, &props, asked);
    }

    /// The compositor has a picture for us.
    fn got_picture(&mut self, props: &[Prop], seat: String, is_copy: bool) {
        let shared = match Shared::parse(props) {
            Ok(shared) => shared,
            Err(e) => {
                self.waiting.clear();
                return self.note(tr!("The screenshot couldn’t be taken"), &e);
            }
        };
        let is_copy = is_copy || self.settings.save_to == "clipboard";
        let folder = (!is_copy).then(|| names::folder(&self.settings.save_to));
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let saved = save(&shared, seat, folder.as_deref());
            let _ = sender.send(Input::Saved(saved));
        });
    }

    fn saved(&mut self, saved: Saved) {
        match saved.path {
            None => self.copy(&saved.data, &saved.seat),
            Some(path) => self.show(path, &saved.small, false),
        }
        self.take_next_screen();
    }

    // -- Taking a color -------------------------------------------------------------------

    /// Someone may choose a color for the program that has asked.
    fn take_color(&mut self, seq: u64, seat: &str) {
        self.close();
        self.cancel();
        self.next += 1;
        self.eyedropper = Some(Eyedropper {
            number: self.next,
            seq,
            seat: seat.to_owned(),
            screen: None,
            at: Point {
                x: self.main.width / 2.0,
                y: self.main.height / 2.0,
            },
            magnifier: None,
        });
        let (target, _) = self.part(None);
        self.ask("screenshot", target, &[], Asked::Colors(self.next));
    }

    /// Answer whoever wanted a color.
    fn end_color(&mut self, answer: &[Prop]) {
        let Some(eyedropper) = self.eyedropper.take() else {
            return;
        };
        if eyedropper.screen.is_some() {
            self.page(|page| page.remove("view", "colors"));
        }
        if let Some(image) = eyedropper.magnifier {
            self.out.lock().forget(image);
        }
        self.out
            .batch(|em| em.response("color", eyedropper.seq, answer));
    }

    /// The compositor has a picture to take colors from.
    fn read_colors(&mut self, number: u64, props: &[Prop]) {
        if self.eyedropper.as_ref().is_none_or(|e| e.number != number) {
            return;
        }
        let shared = match Shared::parse(props) {
            Ok(shared) => shared,
            Err(e) => {
                tracing::warn!("no colors: {e}");
                let error = get(props, "error").unwrap_or("failed");
                return self.end_color(&[val("error", error)]);
            }
        };
        let (sender, corner) = (self.sender.clone(), self.screen.corner());
        std::thread::spawn(move || {
            let screen = Screen::read(&shared, corner).map_err(|e| e.to_string());
            let _ = sender.send(Input::Screen(number, screen));
        });
    }

    fn got_colors(&mut self, number: u64, screen: Result<Screen, String>) {
        let Some(eyedropper) = self.eyedropper.as_mut().filter(|e| e.number == number) else {
            return;
        };
        match screen {
            Ok(screen) => eyedropper.screen = Some(screen),
            Err(e) => {
                tracing::warn!("no colors: {e}");
                return self.end_color(&[val("error", "failed")]);
            }
        }
        let seat = eyedropper.seat.clone();
        let everywhere = self.has_several().then_some(self.screen);
        self.page(|page| draw::colors(everywhere.as_ref(), page));
        self.magnify();
        self.page(|page| page.focus("colors-keys", &seat));
    }

    /// Show what is around the pointer.
    fn magnify(&mut self) {
        let Some(eyedropper) = &mut self.eyedropper else {
            return;
        };
        let Some(screen) = &eyedropper.screen else {
            return;
        };
        let at = eyedropper.at;
        let color = hex(screen.color_at(at));
        let image = self.out.lock().upload(&screen.magnified(at));
        let mut page = Page::new(());
        draw::magnifier(at, &color, &image, &self.screen, &mut page);
        page.send(&self.out);
        if let Some(old) = eyedropper.magnifier.replace(image) {
            self.out.lock().forget(old);
        }
    }

    fn colors_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        let area = self.screen;
        let Some(eyedropper) = &mut self.eyedropper else {
            return false;
        };
        let Some(screen) = &eyedropper.screen else {
            return false;
        };
        let is_left = get(props, "button") == Some("0");
        let to = match kind {
            "pointerenter" | "pointermove" => point(props),
            "pointerdown" if is_left => point(props),
            "pointerup" if is_left => {
                let color = hex(screen.color_at(point(props)));
                self.end_color(&[val("value", color)]);
                return true;
            }
            "pointerdown" | "pointerup" => return true,
            "keydown" => {
                let far = if has(props, "mod-shift") { 10.0 } else { 1.0 };
                let by = match get(props, "key").unwrap_or_default() {
                    "ArrowLeft" => (-far, 0.0),
                    "ArrowRight" => (far, 0.0),
                    "ArrowUp" => (0.0, -far),
                    "ArrowDown" => (0.0, far),
                    // The key that has pressed the button may still be held.
                    "Enter" | " " if has(props, "repeat") => return true,
                    "Enter" | " " => {
                        let color = hex(screen.color_at(eyedropper.at));
                        self.end_color(&[val("value", color)]);
                        return true;
                    }
                    "Escape" => {
                        self.close();
                        return true;
                    }
                    _ => return false,
                };
                screen.step(eyedropper.at, by, &area)
            }
            _ => return false,
        };
        // Where the pointer is within a pixel makes no difference.
        let is_same = screen.pixel(to) == screen.pixel(eyedropper.at);
        eyedropper.at = to;
        if !is_same {
            self.magnify();
        }
        true
    }

    // -- The small picture in the corner --------------------------------------------------

    fn show(&mut self, path: PathBuf, picture: &Picture, is_video: bool) {
        self.close_corner();
        if !self.settings.has_thumbnail {
            return;
        }
        let image = self.out.lock().upload(picture);
        let size = (picture.width, picture.height);
        self.page(|page| draw::corner(size, image.prop("background-image"), is_video, page));
        self.corner = Some(Corner {
            path,
            image,
            is_video,
            until: Some(self.now + SHOWN),
            pressed: None,
            is_shared: false,
        });
    }

    fn close_corner(&mut self) {
        if let Some(corner) = self.corner.take() {
            self.page(|page| {
                if corner.is_shared {
                    page.remove("share", "sharing");
                }
                page.remove("view", "corner");
            });
            self.out.lock().forget(corner.image);
        }
    }

    fn corner_event(&mut self, kind: &str, props: &[Prop]) {
        let seat = get(props, "seat").unwrap_or_default();
        let at = point(props);
        let until = self.now + SHOWN;
        let Some(corner) = &mut self.corner else {
            return;
        };
        match (kind, get(props, "button")) {
            ("pointerenter", _) => corner.until = None,
            ("pointerleave", _) => corner.until = Some(until),
            ("pointerdown", Some("0")) => corner.pressed = Some(at),
            ("pointerdown", Some("2")) => {
                corner.until = None;
                self.page(|page| draw::corner_menu(seat, (at.x, at.y), page));
            }
            ("pointermove", _) => {
                let is_far = |from: Point| (at.x - from.x).hypot(at.y - from.y) >= FAR;
                if corner.pressed.is_some_and(is_far) {
                    self.drag(seat);
                }
            }
            ("pointerup", _) if corner.pressed.take().is_some() => {
                self.corner_act("open", seat, props);
            }
            _ => {}
        }
    }

    fn share_corner(&mut self, seat: &str) {
        let Some(corner) = self.corner.as_mut().filter(|c| !c.is_shared) else {
            return;
        };
        corner.is_shared = true;
        let path = corner.path.to_string_lossy().into_owned();
        let mut props = vec![val("anchor", "corner"), val("paths", path)];
        props.extend(seat_prop(seat));
        self.page(|page| page.put("share", "sharing", &props));
    }

    /// Whoever was chosen has it, or nobody.
    fn end_share(&mut self, is_done: bool) {
        if is_done {
            return self.close_corner();
        }
        let until = self.now + SHOWN;
        if let Some(corner) = self.corner.as_mut().filter(|c| c.is_shared) {
            corner.is_shared = false;
            corner.until = Some(until);
            self.page(|page| page.remove("share", "sharing"));
        }
    }

    /// Something from its menu
    fn corner_act(&mut self, name: &str, seat: &str, props: &[Prop]) {
        if name == "share" {
            return self.share_corner(seat);
        }
        let Some(corner) = &self.corner else {
            return;
        };
        let (path, is_video) = (corner.path.clone(), corner.is_video);
        let mut paths = vec![val("paths", path.to_string_lossy())];
        paths.extend(opening::asked_by(props));
        match name {
            "open" => {
                let failed = Asked::Other(tr!("No app is installed that can open this file"));
                self.ask("open", "apps:opener", &paths, failed);
            }
            "show" => {
                let failed = Asked::Other(tr!("Files couldn’t be opened"));
                self.ask("launch", "apps:byo-explorer", &paths, failed);
            }
            // As a file, it isn't read before someone needs it.
            "copy" if is_video => self.copy_file(&path, seat),
            "copy" => match std::fs::read(&path) {
                Ok(data) => self.copy(&data, seat),
                Err(e) => self.note(tr!("The screenshot couldn’t be copied"), &e.to_string()),
            },
            "delete" => {
                if let Err(e) = byo_kit::trash::put(&path) {
                    self.note(
                        tr!("The file couldn’t be moved to the Trash"),
                        &e.to_string(),
                    );
                }
            }
            _ => return,
        }
        self.close_corner();
    }

    // -- The clipboard, and dragging ------------------------------------------------------

    /// Have a picture in the clipboard.
    fn copy(&mut self, data: &[u8], seat: &str) {
        let make = || -> io::Result<File> {
            let mut file = memory::anonymous()?;
            file.write_all(data)?;
            Ok(file)
        };
        match make() {
            Ok(file) => self.offer(file, "image/png", seat),
            Err(e) => self.note(tr!("The screenshot couldn’t be copied"), &e.to_string()),
        }
    }

    fn copy_file(&mut self, path: &Path, seat: &str) {
        let make = || -> io::Result<File> {
            let mut file = memory::anonymous()?;
            file.write_all(uri::of_paths(&[path]).as_bytes())?;
            Ok(file)
        };
        match make() {
            Ok(file) => self.offer(file, "text/uri-list", seat),
            Err(e) => self.note(tr!("The recording couldn’t be copied"), &e.to_string()),
        }
    }

    fn offer(&mut self, file: File, kind: &str, seat: &str) {
        self.next += 1;
        // What it is belongs to the name, so that nothing else has to remember it.
        let id = match kind {
            "image/png" => format!("picture{}", self.next),
            _ => format!("files{}", self.next),
        };
        let mut props = vec![val("types", kind)];
        props.extend(seat_prop(seat));
        let clip = Clip {
            id: id.clone(),
            file,
        };
        let old = self.clips.insert(seat.to_owned(), clip);
        self.page(|page| {
            page.put("clipboard", &id, &props);
            if let Some(old) = old {
                page.remove("clipboard", &old.id);
            }
        });
    }

    /// Someone else has copied something. There is only one at a time.
    fn clipboard(&mut self, id: &str, props: &[Prop]) {
        let is_own = id.split_once(':').is_none_or(|(c, _)| c == self.client);
        if is_own || has(props, "primary") {
            return;
        }
        let seat = get(props, "seat").unwrap_or_default();
        // Ours may be from before anyone has said a seat.
        for seat in [seat, ""] {
            if let Some(old) = self.clips.remove(seat) {
                self.page(|page| page.remove("clipboard", &old.id));
            }
        }
    }

    fn paste(&self, id: &str, props: &[Prop]) -> Vec<Prop> {
        let wanted = get(props, "type").unwrap_or("*/*");
        if let Some(path) = self.drags.get(id) {
            return paste_file(path, wanted);
        }
        let Some(clip) = self.clips.values().find(|c| c.id == id) else {
            return vec![val("error", "unhandled")];
        };
        let kind = match id.starts_with("picture") {
            true => "image/png",
            false => "text/uri-list",
        };
        if mime::choose(&[kind], wanted).is_none() {
            return vec![val("error", "no-such-type")];
        }
        let path = memory::path_of(&clip.file);
        if !has(props, "inline") {
            return vec![val("type", kind), val("path", path)];
        }
        match memory::read(&path, INLINE) {
            Ok(data) => vec![val("type", kind), val("data", byo_kit::out::base64(&data))],
            Err(_) => vec![val("error", "too-large")],
        }
    }

    fn drag(&mut self, seat: &str) {
        let Some(corner) = &mut self.corner else {
            return;
        };
        corner.pressed = None;
        let path = corner.path.clone();
        self.next += 1;
        let id = format!("drag{}", self.next);
        let kind = if corner.is_video {
            "video/mp4"
        } else {
            "image/png"
        };
        let mut props = vec![
            val("types", format!("{kind},{}", FILE_TYPES.join(","))),
            val("actions", "copy"),
            val("x", "10"),
            val("y", "10"),
        ];
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        props.push(val("name", &*name));
        props.extend(seat_prop(seat));
        let image = corner.image.prop("background-image");
        self.page(|page| {
            page.put_with("drag", &id, &props, |page| {
                let class = "flex-row items-center gap-2 px-2 py-1 rounded-lg bg-raised border \
                             border-line shadow-lg";
                page.view(&format!("{id}-box"), class, |page| {
                    let class = val("class", "w-8 h-6 rounded-sm");
                    page.put("view", &format!("{id}-picture"), &[class, image]);
                    let class = "text-sm text-fg whitespace-nowrap";
                    page.text(&format!("{id}-name"), &shorten(&name, 34), class);
                });
            });
        });
        self.drags.insert(id, path);
    }

    fn end_drag(&mut self, id: &str) {
        if self.drags.remove(id).is_some() {
            self.page(|page| page.remove("drag", id));
        }
    }

    // -- Recording --------------------------------------------------------------------------

    fn record(&mut self, what: &What) {
        if self.recording.is_some() {
            return self.note(
                tr!("A recording is already in progress"),
                tr!("Stop it before you start a new one."),
            );
        }
        let folder = match self.settings.save_to.as_str() {
            // There is no use for a video there.
            "clipboard" => names::folder("desktop"),
            other => names::folder(other),
        };
        let options = Options {
            microphone: self.settings.microphone(),
            has_computer: self.settings.has_computer,
            title: names::title(tr!("Screen recording"), &jiff::Zoned::now()),
            folder,
        };
        self.next += 1;
        let number = self.next;
        let sender = self.sender.clone();
        let tell = move |said| drop(sender.send(Input::Said(number, said)));
        let recorder = match Recorder::start(options, tell) {
            Ok(recorder) => recorder,
            Err(e) => return self.note(tr!("The screen can’t be recorded"), &e.to_string()),
        };
        let area = match what {
            What::Area(area) => Some(*area),
            _ => None,
        };
        // There is nothing around all of a screen.
        let is_whole = area.is_some_and(|area| {
            let mut places = self.known.iter().map(|s| Rect::of_place(&s.whole()));
            places.any(|place| place == area)
        });
        self.recording = Some(Recording {
            number,
            recorder,
            area,
            is_ready: false,
            is_asked: false,
            is_paused: false,
            last: String::new(),
            next: self.now,
            stopped: None,
            has_task: false,
        });
        // Before the first picture is taken, everyone can see that.
        let icon = self.sign_icon();
        self.page(|page| {
            let props = [
                val("app-id", APP),
                val("title", tr!("Screen recording")),
                icon,
                val("status", "active"),
                val("tooltip", tr!("Stop Recording")),
                flag("has-menu"),
            ];
            page.put("tray-item", "sign", &props);
            if let Some(area) = area.as_ref().filter(|_| !is_whole) {
                draw::outline(area, page);
            }
        });
        self.update_dot();
    }

    fn sign_icon(&mut self) -> Prop {
        let upload = || self.out.lock().upload(&picture::sign());
        self.sign.get_or_insert_with(upload).prop("icon")
    }

    /// Ask for the next picture, if it is time.
    fn next_frame(&mut self) {
        let (now, rate) = (self.now, self.settings.rate);
        let has_pointer = self.settings.has_pointer;
        let Some(recording) = &mut self.recording else {
            return;
        };
        let is_due = recording.is_ready && !recording.is_asked && now >= recording.next;
        if !is_due || recording.is_paused || recording.stopped.is_some() {
            return;
        }
        recording.is_asked = true;
        recording.next = now + Duration::from_secs(1) / rate;
        let mut props = Vec::new();
        if !recording.last.is_empty() {
            props.push(val("since", recording.last.clone()));
        }
        props.extend(has_pointer.then(|| flag("pointer")));
        let (asked, area) = (Asked::Frame(recording.number), recording.area);
        let (target, area) = self.part(area.as_ref());
        props.extend(area);
        self.ask("screenshot", target, &props, asked);
    }

    fn got_frame(&mut self, number: u64, props: &[Prop]) {
        let now = self.now;
        let Some(recording) = self.recording.as_mut().filter(|r| r.number == number) else {
            return;
        };
        recording.is_asked = false;
        match Shared::parse(props) {
            Ok(_) if recording.is_paused => recording.last.clear(),
            Ok(shared) => {
                recording.last.clone_from(&shared.time);
                recording.is_ready = false;
                recording.recorder.picture(shared);
            }
            // The screen is locked, and nobody sees what is behind that. It goes on afterwards.
            Err(_) if get(props, "error") == Some("locked") => {
                recording.last.clear();
                recording.next = now + Duration::from_secs(1);
            }
            Err(e) => {
                self.note(tr!("The recording was stopped"), &e);
                self.stop();
            }
        }
    }

    fn said(&mut self, number: u64, said: Said) {
        let Some(recording) = self.recording.as_mut().filter(|r| r.number == number) else {
            return;
        };
        match said {
            Said::Next => recording.is_ready = true,
            Said::Warning(text) => self.note(tr!("Screen recording"), &text),
            Said::Done(result) => {
                self.stop();
                let has_task = self.recording.take().is_some_and(|r| r.has_task);
                if has_task {
                    self.page(|page| page.remove("task", "saving"));
                }
                match result {
                    Ok(Some((path, picture))) => self.show(path, &picture.shrink(400), true),
                    Ok(None) => {}
                    Err(e) => self.note(tr!("The recording couldn’t be saved"), &e),
                }
            }
        }
    }

    fn pause(&mut self) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        recording.is_paused = !recording.is_paused;
        recording.recorder.pause(recording.is_paused);
        // What has changed meanwhile should be on the video at once.
        recording.last.clear();
        let text = match recording.is_paused {
            true => tr!("Recording Paused"),
            false => tr!("Stop Recording"),
        };
        self.page(|page| page.patch("tray-item", "sign", &[val("tooltip", text)]));
    }

    /// Nothing is recorded any more, and the video is written.
    fn stop(&mut self) {
        let now = self.now;
        let Some(recording) = &mut self.recording else {
            return;
        };
        if recording.stopped.is_some() {
            return;
        }
        recording.stopped = Some(now);
        recording.recorder.stop();
        let has_area = recording.area.is_some();
        self.quiet = now + AFTERWARDS;
        self.page(|page| {
            page.remove("tray-item", "sign");
            if has_area {
                page.remove("view", "outline");
            }
        });
        self.update_dot();
    }

    fn sign_act(&mut self, name: &str) {
        match name {
            "stop" => self.stop(),
            "pause" => self.pause(),
            "discard" => {
                if let Some(recording) = &self.recording {
                    recording.recorder.discard();
                }
                self.stop();
            }
            _ => {}
        }
    }

    /// Where there is no menu bar, there is a red dot.
    fn update_dot(&mut self) {
        let is_recording = self.recording.as_ref().is_some_and(|r| r.stopped.is_none());
        let has_dot = is_recording && self.windows.is_full();
        if has_dot != self.has_dot {
            self.has_dot = has_dot;
            self.page(|page| match has_dot {
                true => draw::dot(page),
                false => page.remove("view", "dot"),
            });
        }
    }

    /// Another program may record the screen. Everyone should see that, too.
    fn update_others(&mut self) {
        let has_others =
            !self.signs.is_empty() && self.recording.is_none() && self.now >= self.quiet;
        if has_others == self.has_others {
            return;
        }
        self.has_others = has_others;
        if !has_others {
            return self.page(|page| page.remove("tray-item", "others"));
        }
        let icon = self.sign_icon();
        self.page(|page| {
            let text = tr!("A program sees what is on the screen");
            let props = [
                val("app-id", APP),
                val("title", text),
                icon,
                val("status", "active"),
                val("tooltip", text),
            ];
            page.put("tray-item", "others", &props);
        });
    }

    // -- What others say ----------------------------------------------------------------------

    fn choose_option(&mut self, id: &str) {
        let Some((group, value)) = id.split_once('-') else {
            return;
        };
        match (group, value) {
            ("save", "other") => {
                let props = [
                    val("mode", "folder"),
                    val(
                        "title",
                        tr!("Choose a Folder for Screenshots and Recordings"),
                    ),
                ];
                // The dialog is a window, which has to be in front.
                self.close();
                self.page(|page| page.put("file-dialog", "ask-folder", &props));
            }
            ("save", "own") => {}
            ("save", name) => self.store("save-to", name),
            ("timer", seconds) => self.store("timer", seconds),
            ("microphone", name @ ("none" | "default")) => self.store("microphone", name),
            ("microphone", number) => {
                let input = number.parse().ok().and_then(|n: usize| self.inputs.get(n));
                if let Some(id) = input.map(|i| i.id.clone()) {
                    self.store("microphone", &id);
                }
            }
            ("on", key) => {
                let is_on = match key {
                    "pointer" => self.settings.has_pointer,
                    "shadow" => self.settings.has_shadow,
                    "thumbnail" => self.settings.has_thumbnail,
                    "computer-sound" => self.settings.has_computer,
                    _ => return,
                };
                self.store(key, if is_on { "false" } else { "true" });
            }
            _ => return,
        }
        self.draw();
    }

    fn set_menu(&mut self, is_open: bool) {
        if let Some(tool) = &mut self.tool {
            tool.has_menu = is_open;
        }
        self.draw_overlay();
    }

    fn pressed(&mut self, name: &str, seat: &str) {
        match name {
            "close" => self.close(),
            "cancel" => drop(self.cancel()),
            "options" => {
                let Some(records) = self.tool.as_ref().map(|t| t.mode.records()) else {
                    return;
                };
                self.set_menu(true);
                self.page(|page| {
                    draw::options(seat, records, &self.settings, &self.inputs, page);
                });
            }
            "take" => {
                let what = self.tool.as_ref().and_then(|t| t.chosen(&self.screen));
                if let Some(what) = what {
                    self.take(what);
                }
            }
            _ => {}
        }
    }

    /// One of our keys, wherever the focus is
    fn shortcut(&mut self, name: &str, seat: &str) {
        let is_copy = name.ends_with("-copy");
        match name.trim_end_matches("-copy") {
            "screen" => {
                self.close();
                self.cancel();
                self.take_screens(seat, is_copy);
            }
            "area" => self.open(seat, Mode::Area, false, is_copy),
            "bar" => self.open(seat, self.settings.mode, true, false),
            "stop" => self.stop(),
            _ => {}
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let id = local(id);
        let seat = get(props, "seat").unwrap_or_default();
        match (id, kind) {
            // Whether this still runs
            (_, "ping") => {}
            (SCREEN, "resize") => {
                let size = (number(props, "width"), number(props, "height"));
                if let (Some(width), Some(height)) = size {
                    self.main = Rect::of_screen((width, height));
                    self.change_screens();
                }
            }
            ("overlay", _) => return self.overlay_event(kind, props),
            ("colors", _) => return self.colors_event(kind, props),
            // What is pressed in the bar isn't for the overlay.
            ("bar" | "missing", "pointerdown" | "pointerup") => {}
            // Settings would be below the overlay.
            ("missing-manage", "press") => {
                component::show("ffmpeg", &self.out);
                self.pressed("close", seat);
            }
            ("corner", _) => self.corner_event(kind, props),
            ("options", "close") => {
                self.page(|page| page.remove("popup", "options"));
                self.set_menu(false);
            }
            ("sharing", "done" | "close") => self.end_share(kind == "done"),
            ("corner-menu", "close") => {
                self.page(|page| page.remove("popup", "corner-menu"));
                if let Some(corner) = &mut self.corner {
                    corner.until = Some(self.now + SHOWN);
                }
            }
            ("ask-folder", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "ask-folder"));
                if let Some(path) = get(props, "paths").and_then(|p| p.lines().next()) {
                    self.store("save-to", path);
                }
                self.open(seat, self.settings.mode, true, false);
            }
            ("sign", "activate") => self.stop(),
            ("sign", "open-menu") => {
                let is_paused = self.recording.as_ref().is_some_and(|r| r.is_paused);
                self.page(|page| draw::sign_menu(is_paused, page));
            }
            ("sign", "close-menu") => self.page(|page| page.remove("menu", "sign-menu")),
            (_, "dragend") if get(props, "action").is_none() => self.end_drag(id),
            (_, "dragend" | "dragtarget") => {}
            (_, "change") => return self.settings.changed(id, props),
            (_, "activate" | "close") if id.starts_with("note-") => {
                self.page(|page| page.remove("notification", id));
            }
            (_, "press") => match (id.strip_prefix("do-"), id.strip_prefix("mode-")) {
                (Some(name), _) => self.pressed(name, seat),
                (_, Some(mode)) => match Mode::from_name(mode) {
                    Some(mode) => self.set_mode(mode),
                    None => return false,
                },
                _ => return false,
            },
            (_, "activate") => match id.split_once('-') {
                Some(("key", name)) => self.shortcut(name, seat),
                Some(("corner", name)) => self.corner_act(name, seat, props),
                Some(("sign", name)) => self.sign_act(name),
                Some(("save" | "timer" | "microphone" | "on", _)) => self.choose_option(id),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    fn message(&mut self, kind: &str, target: &str, props: &[Prop]) {
        let id = local(target);
        match kind {
            "dropped" => self.end_drag(id),
            "show" if id == SELF => {
                let seat = get(props, "seat").unwrap_or_default();
                let mode = get(props, "mode").and_then(Mode::from_name);
                // With the bar, so that nobody else can take a picture by themselves.
                self.open(seat, mode.unwrap_or(self.settings.mode), true, false);
            }
            _ => {}
        }
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        match asked {
            Asked::Picture { seat, is_copy } => self.got_picture(props, seat, is_copy),
            Asked::Frame(number) => self.got_frame(number, props),
            Asked::Place(id) => {
                let side = |name| number(props, name);
                let rect = || {
                    Some(Rect {
                        x: side("x")?,
                        y: side("y")?,
                        width: side("width")?,
                        height: side("height")?,
                    })
                };
                let rect = rect().map(|r| r.within(&self.screen));
                self.windows.place(&id, rect.filter(Rect::is_large_enough));
                self.point_at_window();
                self.draw();
            }
            Asked::Colors(number) => self.read_colors(number, props),
            Asked::Pixels(seq, size) => {
                let answer = pixels::answer(size, self.screen.corner(), props);
                self.out.batch(|em| em.response("pixels", seq, &answer));
            }
            Asked::Other(what) => {
                if let Some(error) = get(props, "error") {
                    self.note(what, error);
                }
            }
        }
    }

    fn command(&mut self, command: Command) {
        self.windows.command(&command);
        if self.known.apply(&command) {
            return self.change_screens();
        }
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
                ..
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                // It is answered when someone has chosen one.
                if kind.as_str() == "color" && local(&target) == SELF {
                    return self.take_color(seq, get(&props, "seat").unwrap_or_default());
                }
                if kind.as_str() == "pixels" && local(&target) == SELF {
                    // The compositor takes us for a recorder, but nobody has to be warned of so little.
                    self.quiet = self.quiet.max(self.now + AFTERWARDS);
                    let asked = Asked::Pixels(seq, pixels::size(&props));
                    let (target, _) = self.part(None);
                    return self.ask("screenshot", target, &pixels::question(&props), asked);
                }
                let answer = match kind.as_str() {
                    "paste" => self.paste(local(&target), &props),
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
                if kind.as_str() == "pointerdown"
                    && matches!(local(&id), "overlay" | "corner" | "colors")
                {
                    // It may leave the small picture before it has moved far enough, and the
                    // area may be drawn over the bar.
                    answer.push(val("capture", "true"));
                }
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
                }
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => self.message(kind.as_str(), &target, &props),
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                self.clipboard(&id, &props);
            }
            Command::Upsert { kind, id, .. } if kind == "screen-recording" => {
                self.signs.insert(id.to_string());
            }
            Command::Destroy { kind, id } if kind == "screen-recording" => {
                self.signs.remove(&*id);
            }
            _ => {}
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    self.draw();
                }
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::Saved(Ok(saved)) => self.saved(saved),
            Input::Saved(Err(e)) => {
                self.waiting.clear();
                self.note(tr!("The screenshot couldn’t be taken"), &e);
            }
            Input::Said(number, said) => self.said(number, said),
            Input::Screen(number, screen) => self.got_colors(number, screen),
            Input::Inputs(inputs) => self.inputs = inputs,
            Input::Recovered(paths) => {
                for path in paths {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let text = tr!("“{name}” contains everything up to the interruption.", name);
                    self.note(tr!("Screen recording recovered"), &text);
                }
            }
            Input::End => {}
        }
    }

    /// What there is to do by now
    fn wait(&mut self) {
        let now = self.now;
        if self.countdown.as_ref().is_some_and(|c| c.at <= now)
            && let Some(c) = self.cancel()
        {
            self.take_now(&c.what, c.seat, c.is_copy, c.is_video);
        } else if let Some(countdown) = &mut self.countdown {
            let left = countdown.at - now;
            let seconds = left.as_millis().div_ceil(1000) as u64;
            if seconds != countdown.seconds {
                countdown.seconds = seconds;
                let text = [val("content", seconds.to_string())];
                self.page(|page| page.patch("text", "countdown-text", &text));
            }
        }
        let corner = self.corner.as_ref().and_then(Corner::end);
        if corner.is_some_and(|until| until <= now) {
            self.close_corner();
        }
        if let Some(recording) = &mut self.recording
            && !recording.has_task
            && recording
                .stopped
                .is_some_and(|s| now - s >= Duration::from_secs(1))
        {
            recording.has_task = true;
            let props = [
                val("title", tr!("Saving screen recording")),
                val("app-id", APP),
            ];
            self.page(|page| page.put("task", "saving", &props));
        }
        self.next_frame();
        self.update_dot();
        self.update_others();
    }

    /// When there is something to do next
    fn deadline(&self) -> Option<Instant> {
        let countdown = self.countdown.as_ref().map(|c| {
            let before = c.seconds.saturating_sub(1);
            c.at - Duration::from_secs(before)
        });
        let corner = self.corner.as_ref().and_then(Corner::end);
        let recording = self.recording.as_ref().and_then(|r| match r.stopped {
            Some(since) if !r.has_task => Some(since + Duration::from_secs(1)),
            Some(_) => None,
            None if r.is_ready && !r.is_asked && !r.is_paused => Some(r.next),
            None => None,
        });
        let others = !self.signs.is_empty() && !self.has_others && self.recording.is_none();
        let others = others.then_some(self.quiet);
        [countdown, corner, recording, others]
            .into_iter()
            .flatten()
            .min()
    }

    fn run(&mut self, inputs: &Receiver<Input>) {
        loop {
            let wait = self.deadline().map_or(Duration::from_secs(3600), |at| {
                at.saturating_duration_since(Instant::now())
            });
            let input = match inputs.recv_timeout(wait) {
                Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(input) => Some(input),
                Err(RecvTimeoutError::Timeout) => None,
            };
            self.now = Instant::now();
            if let Some(input) = input {
                self.input(input);
            }
            self.wait();
        }
    }
}

/// What someone gets who has taken the file that is dragged
fn paste_file(path: &Path, wanted: &str) -> Vec<Prop> {
    let is_video = path.extension().is_some_and(|e| e == "mp4");
    let own = if is_video { "video/mp4" } else { "image/png" };
    let types: Vec<&str> = [own].into_iter().chain(FILE_TYPES).collect();
    let Some(kind) = mime::choose(&types, wanted) else {
        return vec![val("error", "no-such-type")];
    };
    let list = uri::of_paths(&[path]);
    let content = match kind {
        "text/uri-list" => val("text", list),
        "text/plain" => val("text", path.to_string_lossy()),
        "x-special/gnome-copied-files" => val("text", format!("copy\n{}", list.trim_end())),
        _ => val("path", path.to_string_lossy()),
    };
    vec![val("type", kind), content]
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| SELF.into());
    let (sender, inputs) = channel();
    let mut capture = Capture::new(SharedOut::new(io::stdout()), sender.clone(), client);
    capture.start();
    let commands = sender.clone();
    std::thread::spawn(move || {
        byo_kit::input::read(|all| drop(commands.send(Input::Commands(all))));
        let _ = commands.send(Input::End);
    });
    // Videos that were recorded when something crashed. Nothing new is recorded before `run`.
    let unfinished = videos::unfinished(&names::unfinished());
    std::thread::spawn(move || {
        let found = videos::recover(unfinished, &names::folder("desktop"));
        let _ = sender.send(Input::Recovered(found));
    });
    capture.run(&inputs);
}

#[cfg(test)]
mod tests;
