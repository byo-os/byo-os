//! Takes photos and videos with a camera. See `CAMERA.md`.

mod code;
mod draw;
mod finger;
mod light;
mod photo;
mod settings;
mod video;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use byo::screens::Screens;
use byo::{Command, Prop};
use byo_cameras::effects::Effect;
use byo_cameras::frame::{Area, Shape};
use byo_cameras::grab::{Change, Grab, Report, Shot};
use byo_cameras::screen::Screen;
use byo_cameras::source::{self, Backend, Camera, Facing, Wish};
use byo_capture::{encoder, names, program, sound, videos};
use byo_kit::component::{self, Installer};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::{device, opening};
use byo_kit::{tr, tr_later};

use crate::code::Codes;
use crate::finger::Swipe;
use crate::light::Light;
use crate::video::{Options, Recorder, Said};

const APP: &str = "org.byo.Camera";

/// More would only be large pixels.
const MOST_ZOOM: f64 = 4.0;

/// If nobody could see the picture for this long, such as in a minimized window, the camera is turned off.
const UNSEEN: Duration = Duration::from_secs(2);

/// Cameras need a moment to get used to the light next to them.
const SETTLE: Duration = Duration::from_millis(700);

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    /// The orchestrator has gone.
    Gone,
    /// The cameras that there are, and why some can't be used
    Cameras(Vec<Camera>, Option<String>),
    /// One may have come or gone.
    Changed,
    /// The camera that was turned on as the one with this number
    Grab(u64, Report),
    Inputs(Vec<sound::Input>),
    Saved(Result<PathBuf, String>),
    Said(Said),
    /// The last one in a folder, when so many photos had been taken
    Newest(PathBuf, u64, Option<PathBuf>),
    /// Videos that a crash had interrupted
    Recovered(Vec<PathBuf>),
    Component(component::News),
    /// The codes in a picture of the camera that was turned on as the one with this number
    Codes(u64, Vec<byo_codes::Code>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Photo,
    Video,
}

impl Mode {
    /// In the order that they are shown in
    const ALL: [(Self, &str, &str); 2] = [
        (Self::Photo, "photo", tr_later!("Photo")),
        (Self::Video, "video", tr_later!("Video")),
    ];

    fn at(self) -> usize {
        self as usize
    }
}

/// What is being recorded
struct Live {
    recorder: Recorder,
    /// The first picture is in it.
    started: Option<Instant>,
    /// It was stopped, and is about to be a file.
    is_done: bool,
    /// The device can be turned after that, but the video can't.
    turn: u32,
}

struct App {
    out: SharedOut,
    sender: Sender<Input>,
    backends: Arc<Vec<Box<dyn Backend>>>,
    settings: Settings,
    installer: Installer,
    has_ffmpeg: bool,
    is_open: bool,
    /// Videos that weren't finished when the app ended the last time
    left: Vec<PathBuf>,
    /// The window is closed once everything is saved.
    is_closing: bool,

    /// `None` until we know
    cameras: Option<Vec<Camera>>,
    trouble: Option<String>,
    /// Someone looks which there are, and whether to do it again after that
    looks: bool,
    looks_again: bool,
    /// The ID of the one that is on, or would be
    chosen: Option<String>,
    grab: Option<Grab>,
    /// How many have been turned on, and when the last one was
    run: u64,
    since: Instant,
    /// The thread of the one before
    before: Option<JoinHandle<()>>,
    /// Why it isn't on
    ended: Option<String>,
    /// It is off because nobody sees it.
    is_asleep: bool,

    shot: Option<Shot>,
    screen: Screen,
    screens: Screens,
    /// The question for the next frame that wasn't answered yet, and since when
    asked: Option<(u64, Instant)>,
    zoom: f64,
    /// At the start of a pinch
    zoom_before: f64,

    mode: Mode,
    /// The moment to take a photo or to start a video
    countdown: Option<Instant>,
    /// The first picture after that is the photo, as the light is on now.
    pending: Option<Instant>,
    light: Option<Light>,
    live: Option<Live>,
    /// How many photos are being saved
    saving: usize,
    /// How many were taken
    count: u64,
    last: Option<PathBuf>,
    /// Where videos are until they are done
    unfinished: PathBuf,
    problem: String,
    codes: Codes,
    swipe: Option<Swipe>,

    inputs: Vec<sound::Input>,
    next: u64,
    now: Instant,
    /// The size of the place for the picture
    stage_size: (f64, f64),
    /// Of the window
    size: (f64, f64),
    looks_of: HashMap<&'static str, String>,
    bar: Parts,
    tools: Parts,
    stage: Parts,
    controls: Parts,
    menus: Parts,
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, id)| id)
}

impl App {
    fn new(out: SharedOut, sender: Sender<Input>, backends: Vec<Box<dyn Backend>>) -> Self {
        Self {
            out,
            sender,
            backends: Arc::new(backends),
            settings: Settings::new(
                byo_kit::here!(),
                settings::DOMAIN,
                APP,
                byo_kit::tr_later!("Camera"),
                &settings::CARDS,
            ),
            installer: Installer::new(&program::FFMPEG, APP),
            has_ffmpeg: encoder::is_there(),
            is_open: false,
            left: Vec::new(),
            is_closing: false,
            cameras: None,
            trouble: None,
            looks: false,
            looks_again: false,
            chosen: None,
            grab: None,
            run: 0,
            since: Instant::now(),
            before: None,
            ended: None,
            is_asleep: false,
            shot: None,
            screen: Screen::default(),
            screens: Screens::default(),
            asked: None,
            zoom: 1.0,
            zoom_before: 1.0,
            mode: Mode::Photo,
            countdown: None,
            pending: None,
            light: None,
            live: None,
            saving: 0,
            count: 0,
            last: None,
            unfinished: video::unfinished(),
            problem: String::new(),
            codes: Codes::default(),
            swipe: None,
            inputs: Vec::new(),
            next: 0,
            now: Instant::now(),
            stage_size: (0.0, 0.0),
            size: (0.0, 0.0),
            looks_of: HashMap::new(),
            bar: Parts::default(),
            tools: Parts::default(),
            stage: Parts::default(),
            controls: Parts::default(),
            menus: Parts::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Do something that takes longer in another thread, which then says what it has found.
    fn away(&self, f: impl FnOnce() -> Input + Send + 'static) {
        let sender = self.sender.clone();
        std::thread::spawn(move || drop(sender.send(f())));
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.out.batch(|em| em.observe("screen"));
        self.page(|page| {
            page.put("app", "main", &[val("app-id", APP)]);
            draw::window(page);
        });
        self.settings.start(&self.out);
        byo_kit::formats::observe(&self.out);
        self.look();
        self.away(|| Input::Inputs(sound::inputs()));
        self.find_last();
        // Before anything new is there. Where they belong is only known once the settings have come.
        if self.has_ffmpeg {
            self.left = videos::unfinished(&self.unfinished);
        }
        self.draw();
    }

    /// Where photos and videos are. The name of the folder isn't translated.
    fn folder(&self) -> PathBuf {
        let chosen = self.settings.folder("folder");
        chosen.unwrap_or_else(|| names::folder("pictures").join("Camera"))
    }

    fn find_last(&self) {
        let folder = self.folder();
        let count = self.count;
        self.away(move || {
            let path = newest(&folder);
            Input::Newest(folder, count, path)
        });
    }

    // -- Cameras ------------------------------------------------------------------------------

    /// See which cameras there are.
    fn look(&mut self) {
        if self.looks {
            self.looks_again = true;
            return;
        }
        self.looks = true;
        let backends = self.backends.clone();
        self.away(move || {
            let (cameras, trouble) = source::list(&backends);
            Input::Cameras(cameras, trouble)
        });
    }

    fn found(&mut self, cameras: Vec<Camera>, trouble: Option<String>) {
        self.looks = false;
        if std::mem::take(&mut self.looks_again) {
            self.look();
        }
        let is_new = self.cameras.as_ref() != Some(&cameras);
        let is_there = |id: &str| cameras.iter().any(|c| c.id == id);
        let chosen = self.chosen.clone().filter(|id| is_there(id));
        let chosen = chosen.or_else(|| {
            let last = self.settings.get("camera");
            is_there(last).then(|| last.to_owned())
        });
        let is_phone = device::is_phone("w");
        let usual = source::usual(&cameras, is_phone).map(|c| c.id.clone());
        self.cameras = Some(cameras);
        self.trouble = trouble;
        self.choose(chosen.or(usual), is_new);
    }

    fn camera(&self) -> Option<&Camera> {
        let chosen = self.chosen.as_ref()?;
        self.cameras.as_ref()?.iter().find(|c| c.id == *chosen)
    }

    /// Have this one on, if it isn't. If it has failed, `is_again` tries once more.
    fn choose(&mut self, id: Option<String>, is_again: bool) {
        if self.chosen != id {
            self.turn_off();
            self.chosen = id;
            self.shot = None;
            self.zoom = 1.0;
            self.ended = None;
            self.is_asleep = false;
            let is_back = self.camera().is_some_and(|c| c.facing == Facing::Back);
            self.light = is_back.then(Light::find).flatten();
        } else if is_again && self.ended.take().is_some() {
            self.is_asleep = false;
        }
        self.turn_on();
        self.draw();
    }

    /// Someone wants this one from now on.
    fn prefer(&mut self, at: usize) -> bool {
        let id = self.cameras.iter().flatten().nth(at).map(|c| c.id.clone());
        let Some(id) = id.filter(|_| self.is_free()) else {
            return false;
        };
        self.settings.set("camera", &id, &self.out);
        self.choose(Some(id), true);
        true
    }

    /// The one that looks the other way, or else the next one
    fn flip(&mut self) -> bool {
        let Some(now) = self.camera() else {
            return false;
        };
        let cameras = self.cameras.as_deref().unwrap_or_default();
        let next = source::other(cameras, now).map(|next| &next.id);
        let next = next.and_then(|id| cameras.iter().position(|c| c.id == *id));
        next.is_some_and(|next| self.prefer(next))
    }

    /// Whether it should be on
    fn is_wanted(&self) -> bool {
        self.is_open && !self.is_closing && !self.is_asleep && self.ended.is_none()
    }

    fn turn_on(&mut self) {
        if self.grab.is_some() || !self.is_wanted() {
            return;
        }
        let Some(camera) = self.camera().cloned() else {
            return;
        };
        self.run += 1;
        self.since = Instant::now();
        // Nobody may ever answer what was asked about a view that is gone.
        self.asked = None;
        let run = self.run;
        let sender = self.sender.clone();
        let backends = self.backends.clone();
        let wish = Wish {
            size: settings::size(&self.settings),
        };
        // Everyone can see that it is on, as long as it is.
        let sign = [val("camera", &*camera.name), val("app-id", APP)];
        self.page(|page| page.put("camera-use", "on", &sign));
        self.grab = Some(Grab::start(
            self.before.take(),
            self.change(),
            move || source::open(&backends, &camera, wish),
            move |report| drop(sender.send(Input::Grab(run, report))),
        ));
    }

    fn turn_off(&mut self) {
        self.pending = None;
        self.codes.clear();
        let Some(grab) = self.grab.take() else {
            return;
        };
        self.before = grab.end();
        self.page(|page| page.remove("camera-use", "on"));
        if let Some(light) = &self.light {
            light.set(false);
        }
    }

    fn turn_on_again(&mut self) {
        self.turn_off();
        self.shot = None;
        self.ended = None;
        self.turn_on();
    }

    /// How its pictures are changed before anyone sees them
    fn change(&self) -> Change {
        let turn = match &self.live {
            Some(live) => live.turn,
            None => self.turn(),
        };
        Change {
            turn,
            effect: Effect::from_name(self.settings.get("effect")),
        }
    }

    /// How far to turn its pictures to the left
    fn turn(&self) -> u32 {
        self.camera().map_or(0, |c| c.turned(&self.screens))
    }

    fn update_change(&self) {
        if let Some(grab) = &self.grab {
            grab.change(self.change());
        }
    }

    fn report(&mut self, run: u64, report: Report) {
        if run != self.run || self.grab.is_none() {
            return;
        }
        match report {
            Report::New => self.new_picture(),
            Report::Ended(why) => {
                self.turn_off();
                self.shot = None;
                self.ended = Some(why);
                self.countdown = None;
                if self.live.is_some() {
                    self.stop();
                }
                // It may have been pulled out.
                self.look();
                self.draw();
            }
        }
    }

    /// Whether what one sees is the other way around, as in a mirror
    fn is_mirrored(&self) -> bool {
        let is_back = self.camera().is_some_and(|c| c.facing == Facing::Back);
        self.settings.is("mirror") && !is_back
    }

    /// The size of the pictures that come now
    fn picture_size(&self) -> Option<(usize, usize)> {
        let frame = &self.shot.as_ref()?.frame;
        Some((frame.width, frame.height))
    }

    fn new_picture(&mut self) {
        let Some(shot) = self.grab.as_ref().and_then(Grab::take) else {
            return;
        };
        if let Some(live) = self.live.as_ref().filter(|l| !l.is_done) {
            live.recorder.picture(&shot, self.video_shape(&shot));
        }
        if self.pending.is_some_and(|from| shot.time >= from) {
            self.pending = None;
            self.take(&shot);
            if let Some(light) = &self.light {
                light.set(false);
            }
        }
        let size = self.picture_size();
        let shown = self.screen.show(&shot.frame, self.is_mirrored());
        self.shot = Some(shot);
        let mut page = Page::new(());
        match shown {
            Ok(Some(props)) => page.put("buffer", "pixels", &props),
            Ok(None) => {}
            Err(e) => tracing::warn!("no memory for the picture: {e}"),
        }
        // Everything else only changes if the picture has another size.
        if self.picture_size() != size {
            draw::all(self, &mut page);
        }
        page.send(&self.out);
        self.look_for_codes();
        if self.asked.is_none() {
            self.ask_frame();
        }
    }

    fn ask_frame(&mut self) {
        let seq = self.number();
        self.asked = Some((seq, self.now));
        self.out
            .batch(|em| em.request("frame", seq, "picture", &[]));
    }

    /// Someone can see the picture.
    fn is_seen(&mut self) {
        self.asked = None;
        if std::mem::take(&mut self.is_asleep) {
            self.turn_on();
            self.draw();
        }
    }

    // -- Photos and videos -------------------------------------------------------------------

    /// Nothing is going on that needs everything to stay as it is.
    fn is_free(&self) -> bool {
        self.live.is_none() && self.countdown.is_none() && self.pending.is_none()
    }

    fn needs_ffmpeg(&self) -> bool {
        // On a Mac, it also gets us the pictures.
        !self.has_ffmpeg && (self.mode == Mode::Video || cfg!(target_os = "macos"))
    }

    /// There is something to take a picture of.
    fn is_ready(&self) -> bool {
        // Not one from before it was turned off for a while
        let is_new = self.shot.as_ref().is_some_and(|s| s.time >= self.since);
        is_new && self.grab.is_some() && !self.needs_ffmpeg()
    }

    fn video_shape(&self, shot: &Shot) -> Shape {
        Shape {
            area: Area::middle((shot.frame.width, shot.frame.height), self.zoom),
            is_mirrored: self.settings.is("save-mirrored") && self.is_mirrored(),
            // It stays that large if someone zooms in.
            size: (shot.frame.width, shot.frame.height),
        }
    }

    fn shutter(&mut self) -> bool {
        if self.live.is_some() {
            self.stop();
            return true;
        }
        if self.countdown.take().is_some() {
            return true;
        }
        if !self.is_ready() || self.pending.is_some() {
            return false;
        }
        self.problem.clear();
        match self.settings.number("timer") as u64 {
            0 => self.fire(),
            seconds => self.countdown = Some(self.now + Duration::from_secs(seconds.min(60))),
        }
        true
    }

    fn fire(&mut self) {
        match self.mode {
            Mode::Video => self.record(),
            Mode::Photo => match (&self.light, self.settings.is("flash")) {
                (Some(light), true) => {
                    light.set(true);
                    self.pending = Some(self.now + SETTLE);
                }
                _ => {
                    if let Some(shot) = self.shot.clone() {
                        self.take(&shot);
                    }
                }
            },
        }
    }

    /// Save this as a photo.
    fn take(&mut self, shot: &Shot) {
        self.count += 1;
        self.saving += 1;
        let shape = self.video_shape(shot);
        let shape = Shape {
            size: (shape.area.width, shape.area.height),
            ..shape
        };
        let (frame, folder) = (shot.frame.clone(), self.folder());
        let camera = self.camera().map(|c| c.name.clone()).unwrap_or_default();
        let time = jiff::Zoned::now();
        self.away(move || {
            Input::Saved(photo::save(&frame.shaped(&shape), &folder, &time, &camera))
        });
        self.draw();
    }

    fn record(&mut self) {
        let options = Options {
            microphone: settings::microphone(&self.settings),
            title: names::title(tr!("Video"), &jiff::Zoned::now()),
            folder: self.folder(),
            unfinished: self.unfinished.clone(),
        };
        let sender = self.sender.clone();
        let recorder = Recorder::start(options, move |said| {
            drop(sender.send(Input::Said(said)));
        });
        match recorder {
            Ok(recorder) => {
                self.live = Some(Live {
                    recorder,
                    started: None,
                    is_done: false,
                    turn: self.turn(),
                });
                if let Some(light) = self.light.as_ref().filter(|_| self.settings.is("flash")) {
                    light.set(true);
                }
            }
            Err(e) => self.problem = tr!("The recording couldn’t be started: {error}", error = e),
        }
    }

    fn stop(&mut self) {
        if let Some(live) = &mut self.live {
            live.is_done = true;
            live.recorder.stop();
        }
        if let Some(light) = &self.light {
            light.set(false);
        }
        self.draw();
    }

    fn said(&mut self, said: Said) {
        match said {
            Said::Started => {
                if let Some(live) = &mut self.live {
                    live.started = Some(self.now);
                }
            }
            Said::Warning(text) => self.problem = text,
            Said::Done(result) => {
                self.live = None;
                if let Some(light) = &self.light {
                    light.set(false);
                }
                // Someone may have turned the device while it was recorded.
                self.update_change();
                match result {
                    Ok(Some(path)) => self.last = Some(path),
                    Ok(None) => {}
                    Err(e) => self.problem = e,
                }
            }
        }
        self.draw();
    }

    fn set_mode(&mut self, mode: Mode) -> bool {
        if mode == self.mode || !self.is_free() {
            return false;
        }
        self.mode = mode;
        self.codes.clear();
        true
    }

    fn set_zoom(&mut self, zoom: f64) {
        self.zoom = zoom.clamp(1.0, MOST_ZOOM);
    }

    // -- What people do ----------------------------------------------------------------------

    /// Something is set to another value.
    fn set(&mut self, key: &str) {
        match key {
            "camera" => {
                let id = self.settings.get(key).to_owned();
                let mut all = self.cameras.iter().flatten();
                if all.any(|c| c.id == id) && self.is_free() {
                    self.choose(Some(id), false);
                }
            }
            "size" if self.live.is_none() && self.grab.is_some() => self.turn_on_again(),
            "effect" => self.update_change(),
            "folder" => {
                self.find_last();
                let left = std::mem::take(&mut self.left);
                if !left.is_empty() {
                    let folder = self.folder();
                    self.away(move || Input::Recovered(videos::recover(left, &folder)));
                }
            }
            _ => {}
        }
        self.draw();
    }

    fn toggle(&mut self, key: &'static str) {
        let new = !self.settings.is(key);
        self.settings.set(key, &new.to_string(), &self.out);
    }

    /// Something from a menu, a button or a key, and the event that it is from. Returns whether there is such a thing.
    fn act(&mut self, name: &str, event: &[Prop]) -> bool {
        let seat = get(event, "seat").unwrap_or_default();
        match name {
            "shutter" => {
                if !self.shutter() {
                    return false;
                }
            }
            "flip" => {
                if !self.flip() {
                    return false;
                }
            }
            "grid" => self.toggle("grid"),
            "mirror" => self.toggle("mirror"),
            "flash" => {
                self.toggle("flash");
                // While something is recorded, it is on or off at once.
                let is_on = self.settings.is("flash");
                if let Some(light) = self.light.as_ref().filter(|_| self.live.is_some()) {
                    light.set(is_on);
                }
            }
            "zoom-in" => self.set_zoom(self.zoom * 1.25),
            "zoom-out" => self.set_zoom(self.zoom / 1.25),
            "timer-menu" | "effect-menu" => draw::popup(self, name, seat),
            "last" | "show" => {
                let Some(path) = &self.last else {
                    return false;
                };
                let mut props = vec![val("paths", path.to_string_lossy())];
                props.extend(opening::asked_by(event));
                let (request, target) = match name {
                    "last" => ("open", "apps:opener"),
                    _ => ("launch", "apps:byo-explorer"),
                };
                let seq = self.number();
                self.out
                    .batch(|em| em.request(request, seq, target, &props));
            }
            "code" => return self.press_code(event),
            "copy-code" => self.copy_code(seat),
            "hide-problem" => self.problem.clear(),
            "get-component" | "stop-component" | "component-info" | "show-components" => {
                self.installer.act(name, &self.out);
            }
            "again" => {
                self.installer.look_again();
                self.has_ffmpeg = encoder::is_there();
                self.ended = None;
                self.is_asleep = false;
                self.look();
                self.turn_on();
            }
            "toolbar" => {
                let seat = (!seat.is_empty()).then(|| val("seat", seat));
                self.page(|page| page.message("customize", "bar-top", seat.as_slice()));
            }
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.close(),
            _ => return self.act_with(name),
        }
        self.draw();
        true
    }

    /// The same for those with a value in their name
    fn act_with(&mut self, name: &str) -> bool {
        let Some((what, value)) = name.split_once('-') else {
            return false;
        };
        match what {
            "mode" => {
                let found = Mode::ALL.into_iter().find(|(_, n, _)| *n == value);
                if !found.is_some_and(|(mode, ..)| self.set_mode(mode)) {
                    return false;
                }
            }
            "timer" => self.settings.set("timer", value, &self.out),
            "effect" => {
                self.settings.set("effect", value, &self.out);
                self.update_change();
            }
            "zoom" => match value.parse() {
                Ok(zoom) => self.set_zoom(zoom),
                Err(_) => return false,
            },
            _ => return false,
        }
        self.draw();
        true
    }

    /// Whatever is recorded is saved first.
    fn close(&mut self) {
        self.is_closing = true;
        self.countdown = None;
        if self.live.is_some() {
            self.stop();
        }
        self.turn_off();
    }

    fn is_over(&self) -> bool {
        self.is_closing && self.live.is_none() && self.saving == 0 && !self.installer.is_running()
    }

    fn key(&mut self, props: &[Prop]) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, props);
        }
        match get(props, "key").unwrap_or_default() {
            "Enter" => self.act("shutter", props),
            "Escape" if self.countdown.is_some() => self.act("shutter", props),
            _ => false,
        }
    }

    fn pinch(&mut self, props: &[Prop]) {
        if get(props, "phase") == Some("start") {
            self.zoom_before = self.zoom;
            // It isn't for changing the mode then.
            self.swipe = None;
        }
        if let Some(scale) = number(props, "scale").filter(|_| self.is_ready()) {
            self.set_zoom(self.zoom_before * scale);
        }
        self.draw();
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        let size = || Some((number(props, "width")?, number(props, "height")?));
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                self.set(key);
                return true;
            }
        }
        if self.installer.event(kind, id, &self.out) {
            self.draw();
            return true;
        }
        match (id, kind) {
            // Whether this still runs
            (_, "ping") => {}
            ("main", "activate" | "open") => self.open(),
            ("main", "action") => {
                self.open();
                return match get(props, "name") {
                    Some("photo") => self.act("mode-photo", props),
                    Some("video") => self.act("mode-video", props),
                    Some("settings") => self.act("settings", props),
                    _ => false,
                };
            }
            ("main", "quit") | ("w", "close") => self.close(),
            ("w", "configure") => {
                let is_other = device::configured("w", props);
                self.page(|page| page.resize("w", props));
                if is_other {
                    self.draw();
                }
            }
            ("w", "activate") => {
                let seat = get(props, "seat").unwrap_or_default();
                self.page(|page| page.focus("body", seat));
            }
            ("body", "keydown") => return self.key(props),
            ("body", "resize") => {
                self.size = size().unwrap_or_default();
                self.draw();
            }
            ("stage", "resize") => {
                self.stage_size = size().unwrap_or_default();
                self.draw();
            }
            ("stage", "pinch") => self.pinch(props),
            ("stage" | "modes", _) if kind.starts_with("pointer") => {
                return self.finger(id, kind, props);
            }
            ("camera", "change") => {
                return value.parse().is_ok_and(|at| self.prefer(at));
            }
            ("mode", "change") => return self.act(&format!("mode-{value}"), props),
            ("popup", "close") => {
                self.codes.is_offered = false;
                self.page(|page| page.remove("popup", "popup"));
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "pop", name)), "press" | "click" | "activate") => {
                    return self.act(name, props);
                }
                _ => return false,
            },
        }
        true
    }

    fn answer(&mut self, kind: &str, seq: u64, props: &[Prop]) {
        let is_code = self.codes.opened.remove(&seq);
        if kind == "frame" {
            // An error is that of a compositor that has ended, so the next one has to be asked.
            if self.asked.is_some_and(|(asked, _)| asked == seq) {
                self.is_seen();
            }
        } else if let Some(error) = get(props, "error") {
            self.problem = match kind {
                "open" if is_code => tr!("The link couldn’t be opened: {error}", error),
                _ if is_code => tr!("Settings couldn’t be opened: {error}", error),
                "open" => tr!("The file couldn’t be opened: {error}", error),
                _ => tr!("Files couldn’t be opened: {error}", error),
            };
            self.draw();
        }
    }

    fn command(&mut self, command: Command) {
        if self.screens.apply(&command) {
            self.update_change();
            return;
        }
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = self.codes.copied.answer(kind.as_str(), &target, &props);
                let answer = answer.unwrap_or_else(|| vec![val("error", "unhandled")]);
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
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Response {
                kind, seq, props, ..
            } => self.answer(kind.as_str(), seq, &props),
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "release" && local(&target) == "pixels" => {
                if let Some(error) = get(&props, "error") {
                    tracing::warn!("the compositor can't show the picture: {error}");
                }
                self.screen
                    .release(number(&props, "frame").unwrap_or(0.0) as u64);
            }
            _ => {}
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    self.page(|page| page.patch("app-window", "w", &[val("title", tr!("Camera"))]));
                    self.draw();
                }
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::Gone => {}
            Input::Cameras(cameras, trouble) => self.found(cameras, trouble),
            Input::Changed => self.look(),
            Input::Codes(run, codes) => self.found_codes(run, codes),
            Input::Grab(run, report) => self.report(run, report),
            Input::Inputs(inputs) => {
                self.inputs = inputs;
                let inputs = self.inputs.iter().map(|i| (&*i.id, &*i.name));
                self.settings.offer("microphone", inputs, &self.out);
            }
            Input::Saved(result) => {
                self.saving = self.saving.saturating_sub(1);
                match result {
                    Ok(path) => self.last = Some(path),
                    Err(e) => self.problem = tr!("The photo couldn’t be saved. {error}", error = e),
                }
                self.draw();
            }
            Input::Said(said) => self.said(said),
            Input::Newest(folder, count, path) => {
                if self.count == count && self.folder() == folder {
                    self.last = path;
                }
                self.draw();
            }
            Input::Recovered(paths) => {
                if let Some(path) = paths.into_iter().next_back() {
                    self.last = Some(path);
                    self.problem =
                        tr!("A video was interrupted and has been recovered.").to_owned();
                    self.draw();
                }
            }
            Input::Component(news) => {
                match self.installer.hear(news, &self.out) {
                    component::Heard::Nothing => return,
                    component::Heard::Changed => {}
                    component::Heard::Installed => {
                        self.has_ffmpeg = encoder::is_there();
                        self.look();
                    }
                }
                self.draw();
            }
        }
    }

    /// Do what it is time for. Returns how long there is nothing to do.
    fn tick(&mut self) -> Duration {
        let mut wait = Duration::from_secs(3600);
        // Until a clock with full seconds shows the next one
        let to_next =
            |time: Duration| Duration::from_nanos(1_000_000_000 - u64::from(time.subsec_nanos()));
        if let Some(end) = self.countdown {
            let left = end.saturating_duration_since(self.now);
            if left.is_zero() {
                self.countdown = None;
                if self.is_ready() {
                    self.fire();
                }
            } else {
                let rest = Duration::from_nanos(left.subsec_nanos().into());
                wait = wait.min(rest.max(Duration::from_millis(1)));
            }
            self.draw();
        }
        if let Some(live) = self.live.as_ref().filter(|l| !l.is_done)
            && let Some(started) = live.started
        {
            wait = wait.min(to_next(self.now.saturating_duration_since(started)));
            self.draw();
        }
        if let Some((_, since)) = self.asked
            && self.grab.is_some()
            && self.is_free()
        {
            let unseen = self.now.saturating_duration_since(since);
            match UNSEEN.checked_sub(unseen).filter(|left| !left.is_zero()) {
                Some(left) => wait = wait.min(left),
                None => {
                    self.is_asleep = true;
                    self.turn_off();
                }
            }
        }
        wait
    }

    fn run(&mut self, inputs: &Receiver<Input>) {
        while !self.is_over() {
            self.now = Instant::now();
            let wait = self.tick();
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
        // Its driver may want it to be turned off properly.
        if let Some(before) = self.before.take() {
            let _ = before.join();
        }
    }
}

/// The last photo or video in a folder
fn newest(folder: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(folder).ok()?.flatten();
    let files = entries.filter_map(|entry| {
        let path = entry.path();
        let kind = path.extension()?.to_str()?;
        let is_hidden = entry.file_name().as_encoded_bytes().starts_with(b".");
        let is_one = ["jpg", "mp4", "mkv"].contains(&kind) && !is_hidden;
        let time = is_one.then(|| entry.metadata().ok()?.modified().ok())??;
        Some((time, path))
    });
    files.max().map(|(_, path)| path)
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = channel();
    let commands = sender.clone();
    let (news, changes) = (sender.clone(), sender.clone());
    let mut app = App::new(SharedOut::new(io::stdout()), sender, source::all());
    app.installer
        .tell(move |said| drop(news.send(Input::Component(said))));
    source::watch(move || changes.send(Input::Changed).is_ok());
    std::thread::spawn(move || {
        byo_kit::input::read(|all| drop(commands.send(Input::Commands(all))));
        let _ = commands.send(Input::Gone);
    });
    app.open();
    for (argument, name) in [
        ("--photo", "mode-photo"),
        ("--video", "mode-video"),
        ("--settings", "settings"),
    ] {
        if std::env::args().any(|a| a == argument) {
            app.act(name, &[]);
        }
    }
    app.run(&inputs);
}

#[cfg(test)]
mod tests;
