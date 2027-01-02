//! The pointer follows the head or the eyes, with an ordinary camera. Pictures are looked at here and thrown away.
//!
//! Turning the head works like a stick. Where someone looks is much harder to see, so that has to be learned first with points on the
//! screen, and is only good enough for large things.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use byo_access::face::{self, Gaze, Gesture, Head, Look, Patch, Points, Pose, pupil};
use byo_cameras::source::{self, Facing, Wish};
use byo_faces::{Face, Models, Picture};
use byo_kit::component::list;
use byo_kit::out::val;
use byo_kit::tr;

use crate::Input;
use crate::draw::{Made, Mark, Overlay};
use crate::hub::Hub;

const SIZE: (u32, u32) = (640, 480);
/// One looks at each point for so long, and the first part of that doesn't count.
const POINT: Duration = Duration::from_millis(1600);
const ARRIVES: Duration = Duration::from_millis(700);
/// How much of a new place counts, as eyes never stand still
const SMOOTH: f64 = 0.18;
const SHOWN: Duration = Duration::from_secs(6);

pub enum News {
    /// Which camera is on
    Camera(String),
    Face(Pose, Option<[f64; 2]>),
    Trouble(String),
}

/// Looks until it is dropped.
struct Watch(Arc<AtomicBool>);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn watch(camera: String, eyes: bool, sender: Sender<Input>) -> Watch {
    let stops = Arc::new(AtomicBool::new(false));
    let seen = stops.clone();
    std::thread::spawn(move || {
        if let Err(why) = look(&camera, eyes, &seen, &sender) {
            let _ = sender.send(Input::Face(News::Trouble(why)));
        }
    });
    Watch(stops)
}

fn look(
    wanted: &str,
    eyes: bool,
    stops: &AtomicBool,
    sender: &Sender<Input>,
) -> Result<(), String> {
    let entry = list::find("face-models").filter(|e| e.is_there());
    let entry = entry.ok_or(tr!("The face models aren’t installed."))?;
    let models = Models::load(&list::own_folder().join(entry.there))?;
    let (cameras, trouble) = source::list(&source::all());
    let mut cameras: Vec<_> = cameras
        .into_iter()
        .filter(|c| c.facing != Facing::Back)
        .collect();
    cameras.sort_by_key(|c| (c.id != wanted, c.facing != Facing::Front));
    let none = || trouble.unwrap_or_else(|| tr!("No camera was found.").to_owned());
    let camera = cameras.first().ok_or_else(none)?;
    let tell = |news| sender.send(Input::Face(news)).is_ok();
    if stops.load(Ordering::Relaxed) || !tell(News::Camera(camera.name.clone())) {
        return Ok(());
    }
    let mut feed = source::open(&source::all(), camera, Wish { size: SIZE })?;
    while !stops.load(Ordering::Relaxed) {
        let Some(picture) = feed.next()? else {
            continue;
        };
        let frame = picture.turned(camera.turn);
        let size = (frame.width, frame.height);
        let rgb = frame.to_rgb();
        let Some(picture) = Picture::new(rgb.clone(), size) else {
            continue;
        };
        let faces = models.find(&picture)?;
        let Some(face) = faces.iter().max_by(|a, b| a.width.total_cmp(&b.width)) else {
            continue;
        };
        let Some(pose) = face::pose(&points(face, size.0)) else {
            continue;
        };
        let eyes = eyes.then(|| both_eyes(face, &rgb, size)).flatten();
        if !tell(News::Face(pose, eyes)) {
            break;
        }
    }
    Ok(())
}

/// As in a mirror, so that the pointer goes where the head does
fn points(face: &Face, width: usize) -> Points {
    let of = |i: usize| {
        let [x, y] = face.points[i];
        [width as f64 - f64::from(x), f64::from(y)]
    };
    Points {
        eyes: [of(1), of(0)],
        nose: of(2),
        mouth: [of(4), of(3)],
    }
}

/// Where the pupils are in the eyes, on average
fn both_eyes(face: &Face, rgb: &[u8], (width, height): (usize, usize)) -> Option<[f64; 2]> {
    let [a, b] = [face.points[0], face.points[1]];
    let between = f64::from((a[0] - b[0]).hypot(a[1] - b[1]));
    let (w, h) = ((between * 0.5) as usize, (between * 0.28) as usize);
    let one = |[x, y]: [f32; 2]| {
        let left = (f64::from(x) - w as f64 / 2.0).max(0.0) as usize;
        let top = (f64::from(y) - h as f64 / 2.0).max(0.0) as usize;
        if left + w > width || top + h > height {
            return None;
        }
        let pixel = |i: usize| {
            let at = ((top + i / w) * width + left + i % w) * 3;
            let sum: u32 = rgb[at..at + 3].iter().map(|c| u32::from(*c)).sum();
            (sum / 3) as u8
        };
        // From left to right, as in a mirror
        pupil(&Patch {
            width: w,
            height: h,
            pixels: (0..w * h).map(pixel).collect(),
        })
        .map(|[x, y]| [1.0 - x, y])
    };
    let (a, b) = (one(a)?, one(b)?);
    Some([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])
}

/// Learning where someone looks
struct Learning {
    point: usize,
    since: Instant,
    seen: Vec<(Look, [f64; 2])>,
}

#[derive(Default)]
pub struct Faces {
    kind: String,
    camera: String,
    watch: Option<Watch>,
    camera_name: Option<String>,
    head: Head,
    last: Option<Instant>,
    at: (f64, f64),
    gaze: Option<Gaze>,
    learning: Option<Learning>,
    message: Option<(String, Instant)>,
}

impl Faces {
    pub fn objects(&mut self, hub: &Hub, made: &mut Made, sender: &Sender<Input>) {
        let (kind, camera) = (hub.get("head-pointer"), hub.get("head-camera"));
        if kind != self.kind || camera != self.camera {
            *self = Self {
                kind: kind.to_owned(),
                camera: camera.to_owned(),
                at: self.at,
                ..Self::default()
            };
            if matches!(kind, "head" | "eyes") {
                self.watch = Some(watch(camera.to_owned(), kind == "eyes", sender.clone()));
            }
        }
        if kind == "eyes" {
            self.gaze = Gaze::parse(hub.get("gaze"));
            if self.gaze.is_none() && self.learning.is_none() && self.camera_name.is_some() {
                self.learning = Some(Learning {
                    point: 0,
                    since: Instant::now(),
                    seen: Vec::new(),
                });
            }
        }
        let used = self
            .camera_name
            .as_ref()
            .map(|name| vec![val("camera", name.as_str())]);
        made.have("camera-use", "camera", used, &hub.out);
    }

    /// A hand moved the pointer.
    pub fn moved(&mut self, x: f64, y: f64) {
        self.at = (x, y);
    }

    pub fn heard(&mut self, hub: &mut Hub, news: News) {
        // What a thread says that was stopped doesn't count any more.
        if self.watch.is_none() {
            return;
        }
        match news {
            News::Camera(name) => {
                self.camera_name = Some(name);
                let text = tr!("Look at the middle of the screen, and hold still.");
                self.message = Some((text.to_owned(), Instant::now() + SHOWN));
            }
            News::Trouble(why) => {
                (self.watch, self.camera_name) = (None, None);
                self.message = Some((why, Instant::now() + SHOWN));
            }
            News::Face(pose, eyes) if self.kind == "eyes" => {
                if let Some([x, y]) = eyes {
                    self.looked(hub, [x, y, pose.x, pose.y]);
                }
            }
            News::Face(pose, _) => self.turned(hub, pose),
        }
    }

    fn turned(&mut self, hub: &mut Hub, pose: Pose) {
        let now = Instant::now();
        let speed = hub.number("head-speed").clamp(100.0, 4000.0);
        let ([dx, dy], gesture) = self.head.update(pose, speed);
        let before = self.last.replace(now);
        let dt = before.map_or(0.0, |b| (now - b).as_secs_f64().min(0.2));
        if (dx, dy) != (0.0, 0.0) {
            let by = [
                val("dx", format!("{:.2}", dx * dt)),
                val("dy", format!("{:.2}", dy * dt)),
                byo_kit::out::flag("shown"),
            ];
            hub.message("point", crate::hub::POINTER, &by);
        }
        if let Some(gesture) = gesture.filter(|_| hub.is("head-gestures")) {
            let button = match gesture {
                Gesture::Smile => return hub.click(self.at, "left", 1),
                Gesture::TiltLeft => "left",
                Gesture::TiltRight => "right",
            };
            match button {
                "right" => hub.click(self.at, "right", 1),
                _ => hub.click(self.at, "left", 2),
            }
        }
    }

    fn looked(&mut self, hub: &mut Hub, look: Look) {
        if let Some(learning) = &mut self.learning {
            let Some(screen) = hub.screens.main().map(|s| s.whole()) else {
                return;
            };
            if learning.since.elapsed() >= ARRIVES {
                let place = point_at(learning.point);
                let at = [
                    screen.x + place[0] * screen.width,
                    screen.y + place[1] * screen.height,
                ];
                learning.seen.push((look, at));
            }
            return;
        }
        let Some(gaze) = &self.gaze else {
            return;
        };
        let [x, y] = gaze.place(&look);
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        self.at.0 += (x - self.at.0) * SMOOTH;
        self.at.1 += (y - self.at.1) * SMOOTH;
        let to = [
            val("x", format!("{:.1}", self.at.0)),
            val("y", format!("{:.1}", self.at.1)),
            byo_kit::out::flag("shown"),
        ];
        hub.message("point", crate::hub::POINTER, &to);
    }

    pub fn next(&self) -> Option<Instant> {
        let learning = self.learning.as_ref().map(|l| l.since + POINT);
        let message = self.message.as_ref().map(|(_, until)| *until);
        learning.into_iter().chain(message).min()
    }

    pub fn wait(&mut self, hub: &mut Hub, now: Instant) {
        self.message.take_if(|(_, until)| *until <= now);
        let Some(learning) = self.learning.as_mut().filter(|l| l.since + POINT <= now) else {
            return;
        };
        (learning.point, learning.since) = (learning.point + 1, now);
        if learning.point < 9 {
            return;
        }
        let seen = self.learning.take().map(|l| l.seen).unwrap_or_default();
        let learned = Gaze::learn(&seen).filter(|_| seen.len() >= 30);
        let text = match &learned {
            Some(gaze) => {
                hub.set("gaze", &gaze.to_text());
                tr!("The pointer follows your eyes now.")
            }
            None => {
                hub.set("head-pointer", "");
                tr!("Your eyes couldn’t be seen well enough. Try again with more light.")
            }
        };
        self.gaze = learned;
        self.message = Some((text.to_owned(), now + SHOWN));
    }

    pub fn draw(&self, hub: &Hub, overlay: &mut Overlay) {
        let screen = hub.screens.main().map(|s| s.whole());
        let mut marks = Vec::new();
        if let Some((learning, s)) = self.learning.as_ref().zip(screen) {
            let [x, y] = point_at(learning.point.min(8));
            let (x, y) = (s.x + x * s.width, s.y + y * s.height);
            for (size, class) in [(28.0, "bg-accent"), (8.0, "bg-white")] {
                marks.push(Mark {
                    place: [x - size / 2.0, y - size / 2.0, size, size],
                    class: format!("rounded-full {class}"),
                    text: String::new(),
                    text_class: "",
                });
            }
        }
        if let Some(((text, _), s)) = self.message.as_ref().zip(screen) {
            marks.push(Mark {
                place: [s.x + s.width / 2.0 - 220.0, s.y + s.height * 0.3, 440.0, 56.0],
                class: "flex-row items-center justify-center rounded-xl bg-surface border border-line shadow-lg px-4"
                    .to_owned(),
                text: text.clone(),
                text_class: "text-sm text-fg",
            });
        }
        overlay.set("head", marks);
    }
}

/// Nine points, in parts of the screen
fn point_at(i: usize) -> [f64; 2] {
    let of = |i: usize| [0.1, 0.5, 0.9][i.min(2)];
    [of(i % 3), of(i / 3)]
}
