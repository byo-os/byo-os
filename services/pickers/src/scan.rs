//! `code-scanner`: the picture of a camera, which reads the codes that someone holds in front of it. What is in one is only for the
//! app: nothing here shows or opens it.

use std::any::Any;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_cameras::frame::{Area, Frame as Picture};
use byo_cameras::grab::{Change, Grab, Report};
use byo_cameras::screen::Screen;
use byo_cameras::source::{self, Camera, Facing, Wish};
use byo_kit::device;
use byo_kit::out::{flag, val};
use byo_kit::page::Part;
use byo_kit::props::{get, number};
use byo_kit::tr;

use crate::cx::{Answer, Cx, Frame, Item};

/// Enough for codes, and quick to read
const SIZE: (u32, u32) = (1280, 720);
/// If nobody could see the picture for this long, the camera is turned off.
const UNSEEN: Duration = Duration::from_secs(2);
/// How often to look for codes
const EVERY: Duration = Duration::from_millis(120);
/// If a code was gone for this long, it counts as a new one.
const GONE: Duration = Duration::from_secs(3);
/// Before asking a compositor again that has just ended
const AGAIN: Duration = Duration::from_secs(1);
/// How much of the smaller side the frame in the middle has
const MIDDLE: f64 = 0.7;

/// What threads say. The number is that of the camera that was turned on.
enum Said {
    Cameras(Vec<Camera>, Option<String>),
    Grab(u64, Report),
    Codes(u64, Vec<String>),
    AskAgain,
}

pub struct Scanner {
    number: u64,
    object: String,
    class: String,
    label: String,
    is_phone: bool,
    size: (f64, f64),
    /// `None` until we know
    cameras: Option<Vec<Camera>>,
    chosen: Option<String>,
    /// Why there is no picture, for people. The app has heard it.
    problem: String,
    /// Someone can see it.
    is_seen: bool,
    /// The question for the next frame wasn't answered yet. Since when
    asked: Option<Instant>,
    grab: Option<Grab>,
    run: u64,
    /// The thread of the one before
    before: Option<JoinHandle<()>>,
    /// The size of the pictures that come
    picture: Option<(usize, usize)>,
    screen: Screen,
    is_reading: bool,
    looked: Option<Instant>,
    /// What the app has heard, and when it was in a picture the last time
    told: Vec<(String, Instant)>,
    frame: Frame,
}

impl Scanner {
    pub fn new(number: u64, object: &str) -> Self {
        Self {
            number,
            object: object.to_owned(),
            class: String::new(),
            label: String::new(),
            is_phone: false,
            size: (0.0, 0.0),
            cameras: None,
            chosen: None,
            problem: String::new(),
            is_seen: false,
            asked: None,
            grab: None,
            run: 0,
            before: None,
            picture: None,
            screen: Screen::default(),
            is_reading: false,
            looked: None,
            told: Vec::new(),
            frame: Frame::new("view", format!("p{number}-scan")),
        }
    }

    fn id(&self, part: &str) -> String {
        format!("p{}-{part}", self.number)
    }

    fn camera(&self) -> Option<&Camera> {
        let chosen = self.chosen.as_ref()?;
        self.cameras.as_ref()?.iter().find(|c| c.id == *chosen)
    }

    /// As in a mirror, if it looks at whoever is in front of it
    fn is_mirrored(&self) -> bool {
        self.camera().is_some_and(|c| c.facing != Facing::Back)
    }

    // -- The camera --------------------------------------------------------------------------

    fn look(&self, cx: &Cx) {
        let backends = cx.cameras.clone();
        cx.work(self.number, move |_| {
            let (cameras, trouble) = source::list(&backends);
            Said::Cameras(cameras, trouble)
        });
    }

    fn found(&mut self, cameras: Vec<Camera>, trouble: Option<String>, cx: &mut Cx) {
        let is_new = self.cameras.as_ref() != Some(&cameras);
        let is_there = |id: &String| cameras.iter().any(|c| c.id == *id);
        let chosen = self.chosen.clone().filter(is_there);
        let chosen =
            chosen.or_else(|| source::usual(&cameras, self.is_phone).map(|c| c.id.clone()));
        if chosen != self.chosen {
            self.turn_off(cx);
            self.chosen = chosen;
        }
        self.cameras = Some(cameras);
        if self.chosen.is_none() {
            let why = trouble.unwrap_or_else(|| tr!("No camera was found.").to_owned());
            self.fail(why, cx);
        } else if is_new {
            // One that didn't work may do so now.
            self.problem.clear();
        }
        self.turn_on(cx);
        self.redraw(cx);
    }

    fn fail(&mut self, why: String, cx: &mut Cx) {
        if self.problem != why {
            cx.emit("problem", &self.object, &[val("text", &*why)]);
            self.problem = why;
        }
    }

    fn change(&self, cx: &Cx) -> Change {
        Change {
            turn: self.camera().map_or(0, |c| c.turned(&cx.screens)),
            ..Change::default()
        }
    }

    fn turn_on(&mut self, cx: &mut Cx) {
        if self.grab.is_some() || !self.is_seen || !self.problem.is_empty() {
            return;
        }
        let Some(camera) = self.camera().cloned() else {
            return;
        };
        self.run += 1;
        let run = self.run;
        // Everyone can see that it is on, as long as it is.
        let mut sign = vec![val("camera", &*camera.name)];
        sign.extend(cx.windows.app(&self.object).map(|app| val("app-id", app)));
        cx.page(|page| page.put("camera-use", &self.id("on"), &sign));
        let backends = cx.cameras.clone();
        let tell = cx.teller(self.number);
        self.grab = Some(Grab::start(
            self.before.take(),
            self.change(cx),
            move || source::open(&backends, &camera, Wish { size: SIZE }),
            move |report| tell(Said::Grab(run, report)),
        ));
    }

    fn turn_off(&mut self, cx: &Cx) {
        self.picture = None;
        self.told.clear();
        if let Some(grab) = self.grab.take() {
            self.before = grab.end();
            cx.page(|page| page.remove("camera-use", &self.id("on")));
        }
    }

    fn new_picture(&mut self, cx: &mut Cx) {
        let Some(shot) = self.grab.as_ref().and_then(Grab::take) else {
            return;
        };
        let now = Instant::now();
        // The compositor only answers while someone can see it.
        match self.asked {
            Some(since) if now.saturating_duration_since(since) >= UNSEEN => {
                self.is_seen = false;
                self.turn_off(cx);
                return self.redraw(cx);
            }
            Some(_) => {}
            None => self.ask_frame(cx),
        }
        match self.screen.show(&shot.frame, self.is_mirrored()) {
            Ok(Some(props)) => cx.page(|page| page.put("buffer", &self.id("pixels"), &props)),
            Ok(None) => {}
            Err(e) => tracing::warn!("no memory for the picture: {e}"),
        }
        let size = Some((shot.frame.width, shot.frame.height));
        if self.picture != size {
            self.picture = size;
            self.redraw(cx);
        }
        let is_due = |last: Instant| now.saturating_duration_since(last) >= EVERY;
        if !self.is_reading && self.looked.is_none_or(is_due) {
            self.looked = Some(now);
            self.read(shot.frame, cx);
        }
    }

    /// Only what one sees counts.
    fn read(&mut self, frame: Arc<Picture>, cx: &Cx) {
        self.is_reading = true;
        let (run, area) = (self.run, self.area((frame.width, frame.height)));
        cx.work(self.number, move |_| {
            let part = &frame.planes()[0][area.y * frame.width + area.x..];
            let codes = byo_codes::find(part, area.width, area.height, frame.width);
            Said::Codes(run, codes.into_iter().map(|c| c.text).collect())
        });
    }

    fn codes(&mut self, texts: Vec<String>, cx: &mut Cx) {
        let now = Instant::now();
        self.told
            .retain(|(_, last)| now.saturating_duration_since(*last) < GONE);
        for text in texts {
            if let Some((_, last)) = self.told.iter_mut().find(|(t, _)| *t == text) {
                *last = now;
                continue;
            }
            cx.emit("found", &self.object, &[val("text", &*text)]);
            self.told.push((text, now));
        }
    }

    fn ask_frame(&mut self, cx: &mut Cx) {
        self.asked = Some(Instant::now());
        let id = self.id("scan");
        cx.ask("frame", &id, &[], (self.number, "frame"));
    }

    fn flip(&mut self, cx: &mut Cx) {
        let cameras = self.cameras.as_deref().unwrap_or_default();
        let next = self.camera().and_then(|now| source::other(cameras, now));
        if let Some(id) = next.map(|c| c.id.clone()) {
            self.turn_off(cx);
            self.chosen = Some(id);
            self.problem.clear();
            self.turn_on(cx);
            self.redraw(cx);
        }
    }

    // -- What it looks like ------------------------------------------------------------------

    /// The part of a picture that fills the view. All numbers are even, as two pixels share a color.
    fn area(&self, (width, height): (usize, usize)) -> Area {
        let (own_width, own_height) = self.size;
        let whole = Area {
            x: 0,
            y: 0,
            width,
            height,
        };
        if own_width < 1.0 || own_height < 1.0 || width < 2 || height < 2 {
            return whole;
        }
        let scale = (width as f64 / own_width).min(height as f64 / own_height);
        let part = |own: f64, all: usize| ((own * scale / 2.0) as usize * 2).clamp(2, all);
        let (new_width, new_height) = (part(own_width, width), part(own_height, height));
        Area {
            x: (width - new_width) / 4 * 2,
            y: (height - new_height) / 4 * 2,
            width: new_width,
            height: new_height,
        }
    }

    fn props(&self) -> Vec<Prop> {
        let class = match self.class.as_str() {
            "" => "w-full h-full",
            class => class,
        };
        let class = format!("relative overflow-clip bg-black {class}");
        let label = match self.label.as_str() {
            "" => tr!("Code scanner"),
            label => label,
        };
        vec![
            val("class", class),
            val("events", "resize"),
            val("label", label),
        ]
    }

    fn parts(&self) -> Vec<Part> {
        let mut all = Vec::new();
        if let Some(size) = self.picture {
            let area = self.area(size);
            // What is mirrored is so as a whole, and the middle stays there.
            let source = format!("{} {} {} {}", area.x, area.y, area.width, area.height);
            let props = [
                val("class", "absolute inset-0 pointer-events-none"),
                val("background-image", format!("$buf({})", self.id("pixels"))),
                val("background-image-source", source),
            ];
            all.push(Part::new("view", self.id("live"), |id, page| {
                page.put("view", id, &props);
            }));
            let side = self.size.0.min(self.size.1) * MIDDLE;
            all.push(Part::new("view", self.id("middle"), |id, page| {
                let class =
                    "absolute inset-0 flex-row items-center justify-center pointer-events-none";
                page.view(id, class, |page| {
                    let props = [
                        val("class", "shrink-0 rounded-2xl border-2 border-white/60"),
                        val("width", format!("{side:.0}")),
                        val("height", format!("{side:.0}")),
                    ];
                    page.put("view", &format!("{id}-line"), &props);
                });
            }));
        }
        if !self.problem.is_empty() {
            all.push(Part::new("view", self.id("problem"), |id, page| {
                let class = "absolute inset-0 flex-col items-center justify-center gap-3 p-4 \
                             pointer-events-none";
                page.view(id, class, |page| {
                    let class = "text-sm text-white/80 text-center max-w-sm";
                    page.text(&format!("{id}-text"), &self.problem, class);
                    // Elsewhere, we hear about new ones.
                    if self.chosen.is_some() || cfg!(target_os = "macos") {
                        page.view(&format!("{id}-more"), "pointer-events-auto", |page| {
                            let props = [val("label", tr!("Try Again")), val("size", "sm")];
                            page.put("button", &self.id("again"), &props);
                        });
                    }
                });
            }));
        }
        if self.cameras.as_ref().is_some_and(|c| c.len() > 1) {
            all.push(Part::new("view", self.id("corner"), |id, page| {
                page.view(id, "absolute right-3 bottom-3", |page| {
                    let icon = "sf:arrow.triangle.2.circlepath fd:camera-switch fd:view-refresh";
                    let props = [
                        val("icon", icon),
                        val("label", tr!("Next Camera")),
                        val("variant", "bubble"),
                        flag("solid"),
                    ];
                    page.put("button", &self.id("flip"), &props);
                });
            }));
        }
        all
    }

    fn redraw(&mut self, cx: &Cx) {
        let (props, parts) = (self.props(), self.parts());
        cx.page(|page| self.frame.update(props, parts, page));
    }
}

impl Item for Scanner {
    fn language_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn expand(&mut self, props: &[Prop], _: &mut Cx) -> Vec<u8> {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        (self.class, self.label) = (text("class"), text("label"));
        self.is_phone = device::says_phone(props);
        let (props, parts) = (self.props(), self.parts());
        self.frame.whole(props, parts)
    }

    fn sent(&mut self, cx: &mut Cx) {
        if self.cameras.is_none() {
            self.look(cx);
        }
        // The camera is turned on once someone can see where its picture will be.
        if self.asked.is_none() && self.grab.is_none() {
            self.ask_frame(cx);
        }
    }

    fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        match (part, kind) {
            ("scan", "resize") => {
                let of = |name| number(props, name).unwrap_or(0.0);
                self.size = (of("width"), of("height"));
                self.redraw(cx);
            }
            ("flip", "press") => self.flip(cx),
            ("again", "press") => {
                self.problem.clear();
                self.look(cx);
                self.redraw(cx);
            }
            _ => return Answer::No,
        }
        Answer::Yes
    }

    fn answered(&mut self, _: &str, props: &[Prop], cx: &mut Cx) {
        if get(props, "error").is_some() {
            // There is no compositor now, so nobody sees anything. `asked` stays, which turns the camera off.
            cx.work(self.number, |_| {
                std::thread::sleep(AGAIN);
                Said::AskAgain
            });
            return;
        }
        self.asked = None;
        if !self.is_seen {
            self.is_seen = true;
            self.turn_on(cx);
        }
    }

    fn part_message(&mut self, kind: &str, part: &str, props: &[Prop], _: &mut Cx) {
        if (kind, part) == ("release", "pixels") {
            if let Some(error) = get(props, "error") {
                tracing::warn!("the compositor can't show the picture: {error}");
            }
            let frame = number(props, "frame").unwrap_or(0.0);
            self.screen.release(frame as u64);
        }
    }

    fn done(&mut self, said: Box<dyn Any + Send>, cx: &mut Cx) {
        let Ok(said) = said.downcast::<Said>() else {
            return;
        };
        match *said {
            Said::Cameras(cameras, trouble) => self.found(cameras, trouble, cx),
            Said::Grab(run, report) if run == self.run && self.grab.is_some() => match report {
                Report::New => self.new_picture(cx),
                Report::Ended(why) => {
                    self.turn_off(cx);
                    self.fail(why, cx);
                    // It may have been pulled out.
                    self.look(cx);
                    self.redraw(cx);
                }
            },
            Said::Grab(..) => {}
            Said::Codes(run, texts) => {
                self.is_reading = false;
                if run == self.run && self.grab.is_some() {
                    self.codes(texts, cx);
                }
            }
            Said::AskAgain => {
                let since = self.asked;
                self.ask_frame(cx);
                // It is as long ago as before.
                self.asked = since.or(self.asked);
            }
        }
    }

    fn cameras_changed(&mut self, cx: &mut Cx) {
        self.look(cx);
    }

    fn screens_changed(&mut self, cx: &mut Cx) {
        if let Some(grab) = &self.grab {
            grab.change(self.change(cx));
        }
    }

    fn end(&mut self, cx: &mut Cx) {
        self.turn_off(cx);
        if self.screen.has_shown() {
            cx.page(|page| page.remove("buffer", &self.id("pixels")));
        }
    }
}
