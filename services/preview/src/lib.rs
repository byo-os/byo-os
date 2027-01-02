//! Shows what is in files, small as `thumbnail` and large as `file-preview`.
//! See `services/files/FILES.md`. What can be played is in a `media-view`, see
//! `services/media/MEDIA.md`.
//!
//! This is a program of its own because files can be broken in ways that nobody has thought of.
//! If it crashes, there only are icons for a moment.

#[cfg(target_os = "macos")]
mod mac;
mod make;
mod zoom;

use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};

use byo::pipes::Io;
use byo::protocol::RequestKind;
use byo::{Command, Prop};
use byo_kit::checks::{self, Checks};
use byo_kit::icons::Picture;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::props::{get, has, number};
use byo_kit::types;
use byo_kit::{tr, trn};
use zoom::Zoom;

/// The usual space at the left and right of text, in pixels
const INSET: u32 = 8;

/// So much of a text is shown.
const TEXT_LENGTH: u64 = 16 * 1024;
const TEXT_LINES: usize = 300;

/// How large a preview is made, in pixels.
const PREVIEW: u32 = 1600;

/// The same once someone has made it larger
const SHARP: u32 = 3200;

/// The largest picture that can be asked for
const MOST: u32 = 8192;

/// How wide the squares behind pictures are that one can see through, small and large
const SMALL_SQUARE: f64 = 4.0;
const SQUARE: f64 = 8.0;

/// What has to be made.
#[derive(Debug, Clone, PartialEq)]
struct Job {
    id: String,
    path: PathBuf,
    kind: Option<String>,
    /// `None` for a preview
    size: Option<u32>,
    modified: String,
    page: u32,
    /// How many pixels the longer side should have, instead of all that fits
    detail: Option<u32>,
    turn: u32,
    /// All of the square is filled, so what is longer is cut off at both ends. Only for thumbnails
    fill: bool,
    /// Whoever wants it is told what there is.
    tells: bool,
    /// How much space is at the left and right of text, in pixels
    inset: u32,
}

#[derive(Debug, PartialEq)]
enum Made {
    Picture(Picture),
    /// One that is easier to see with squares behind it
    SeeThrough(Picture),
    Text(String),
    /// What it is, for those that can't be shown
    Facts(String),
}

enum Input {
    Commands(Vec<Command>),
    Made(Job, Option<Made>),
    /// The sizes of its pages
    Pages(Job, Vec<(u32, u32)>),
    End,
}

/// The newest first: what someone has just scrolled to matters more than what they have passed.
type Queue = Arc<(Mutex<VecDeque<Job>>, Condvar)>;

struct Shown {
    job: Job,
    number: u64,
    class: String,
    content: Option<Content>,
    /// It is in a `media-view`, which can play it. This is whether it does so at once.
    plays: Option<bool>,
    /// How much space there is for a preview.
    space: (f64, f64),
    zoom: Zoom,
    /// It goes to where it should be by itself.
    is_settling: bool,
    /// Where it was when fingers came, and where they were
    held: Option<(Zoom, (f64, f64))>,
    /// Where someone holds it to move it
    grabbed: Option<(f64, f64)>,
    /// Someone has made it larger, so there should be a sharper picture.
    sharp: Option<Job>,
    /// Whether there may be squares behind it
    checks: bool,
}

impl Shown {
    /// What the content is in
    fn place(&self) -> (&'static str, String) {
        match self.plays {
            Some(_) => ("media-view", format!("p{}-media", self.number)),
            None => ("view", format!("p{}-root", self.number)),
        }
    }

    /// Whether fingers can make it larger. Who asks for pages does that in another way.
    fn can_zoom(&self) -> bool {
        let kind = quick_kind(&self.job);
        let is_picture = kind.starts_with("image/") || kind == "application/pdf";
        is_picture && self.job.size.is_none() && self.job.detail.is_none()
    }

    fn has_checks(&self) -> bool {
        self.checks && matches!(self.content, Some(Content::Picture { checks: true, .. }))
    }

    /// The squares stay as large as they are, however large the picture is made.
    fn square(&self) -> f64 {
        match self.job.size {
            Some(_) => SMALL_SQUARE,
            None => SQUARE / self.zoom.scale,
        }
    }

    fn picture_class(&self) -> &'static str {
        // Whoever asks for pages has paper below them, which would be seen at round corners.
        let is_page = self.job.detail.is_some() && quick_kind(&self.job) == "application/pdf";
        match self.has_checks() || is_page {
            // Squares would stick out of round corners, too.
            true => "relative shrink-0",
            false => "rounded-concentric-sm shrink-0",
        }
    }

    /// How the picture is scaled and moved
    fn transform(&self) -> [Prop; 4] {
        let class = self.picture_class();
        let class = match self.is_settling {
            true => format!("{class} transition-transform duration-200"),
            false => class.to_owned(),
        };
        [
            val("class", class),
            val("scale", format!("{:.4}", self.zoom.scale)),
            val("translate-x", format!("{:.1}", self.zoom.x)),
            val("translate-y", format!("{:.1}", self.zoom.y)),
        ]
    }

    /// How large the picture is without that
    fn size(&self) -> Option<(f64, f64)> {
        match self.content {
            Some(Content::Picture { width, height, .. }) => Some(self.fitted(width, height)),
            _ => None,
        }
    }

    /// How large a picture is shown: as large as fits, but not larger than it is.
    fn fitted(&self, width: u32, height: u32) -> (f64, f64) {
        let (width, height) = (f64::from(width), f64::from(height));
        let space = self.job.size.map_or(self.space, |s| (s.into(), s.into()));
        if self.job.fill {
            return space;
        }
        let most = match self.job.detail {
            Some(_) => f64::INFINITY,
            None => 1.0,
        };
        let scale = (space.0 / width).min(space.1 / height).min(most);
        ((width * scale).max(1.0), (height * scale).max(1.0))
    }

    fn fit(&self, width: u32, height: u32) -> [Prop; 2] {
        let (width, height) = self.fitted(width, height);
        // If it fills all that there is, it goes along when that changes, and doesn't have to wait
        // for us.
        let fills = |side: f64, space: f64| (side - space).abs() < 2.0;
        if self.job.detail.is_some() && fills(width, self.space.0) && fills(height, self.space.1) {
            return [val("width", "100%"), val("height", "100%")];
        }
        [("width", width), ("height", height)].map(|(name, side)| val(name, format!("{side:.1}")))
    }
}

enum Content {
    Picture {
        image: Image,
        width: u32,
        height: u32,
        /// One can see through it.
        checks: bool,
    },
    Text(String),
    Facts(String),
}

struct Previews {
    out: SharedOut,
    queue: Queue,
    shown: HashMap<String, Shown>,
    next: u64,
    /// The number of the next event
    events: u64,
    /// The squares that are behind some pictures
    checks: Checks,
}

/// For a thumbnail, squares are only there if it could hardly be seen otherwise, so that icons stay as they are.
fn with_checks(picture: Picture, is_small: bool) -> Made {
    let needs_checks = match is_small {
        true => checks::is_hard_to_see(&picture),
        false => checks::is_see_through(&picture),
    };
    match needs_checks {
        true => Made::SeeThrough(picture),
        false => Made::Picture(picture),
    }
}

fn make(job: &Job) -> Option<Made> {
    let kind = match &job.kind {
        Some(kind) => kind.clone(),
        None => make::kind_of(&job.path).to_owned(),
    };
    if let Some(size) = job.size {
        // Most pictures are at most half as long again as they are wide, so these are still sharp.
        let detail = if job.fill { size * 3 } else { size * 2 };
        let picture = make::thumbnail(&job.path, &kind, detail)?;
        let picture = match job.fill {
            true => make::square(picture).shrink(size * 2),
            false => picture,
        };
        return Some(with_checks(picture, true));
    }
    let size = job.detail.unwrap_or(PREVIEW);
    if let Some(picture) = make::picture(&job.path, &kind, size, job.page) {
        return Some(with_checks(make::turn(picture, job.turn), false));
    }
    let start = make::start_of(&job.path, TEXT_LENGTH);
    if !start.is_empty() && types::is_text(&start) {
        let text = String::from_utf8_lossy(&start).replace("\r\n", "\n");
        let text = text.trim_end_matches('\u{fffd}').replace('\t', "    ");
        let is_shown = |c: &char| !c.is_control() || *c == '\n';
        let lines: Vec<&str> = text.lines().take(TEXT_LINES).collect();
        let text = lines.join("\n").chars().filter(is_shown).collect();
        return Some(Made::Text(text));
    }
    // Sounds are shown by whoever plays them.
    let is_other = !job.path.is_dir() && !kind.starts_with("audio/");
    if is_other && let Some(picture) = make::document(&job.path, size) {
        return Some(Made::Picture(picture));
    }
    let info = match std::fs::metadata(&job.path) {
        Ok(info) => info,
        Err(e) => {
            let why = match e.kind() {
                io::ErrorKind::NotFound => tr!("This file no longer exists"),
                io::ErrorKind::PermissionDenied => {
                    tr!("You don’t have permission to open this file")
                }
                _ => tr!("This file can’t be opened"),
            };
            return Some(Made::Facts(why.to_owned()));
        }
    };
    let facts = match info.is_dir() {
        true => {
            let count = std::fs::read_dir(&job.path).map_or(0, Iterator::count);
            trn!("{count} item", "{count} items", count)
        }
        false if make::is_in_cloud(&job.path) => {
            let note = tr!("Stored in the cloud. Open to download.");
            format!("{kind}\n{note}")
        }
        false => {
            let size = trn!("{count} byte", "{count} bytes", info.len());
            format!("{kind}\n{size}")
        }
    };
    Some(Made::Facts(facts))
}

/// What it is by its name only, as nothing may take long in the main loop
fn quick_kind(job: &Job) -> &str {
    let name = job.path.file_name().unwrap_or_default().to_string_lossy();
    let kind = job.kind.as_deref().or_else(|| types::by_name(&name));
    kind.unwrap_or_default()
}

/// Whether it is a preview of something that can be played
fn can_play(job: &Job) -> bool {
    let kind = quick_kind(job);
    job.size.is_none() && (kind.starts_with("video/") || kind.starts_with("audio/"))
}

impl Previews {
    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind: RequestKind::Expand,
                seq,
                targets,
                props,
            } => {
                let id = targets.first().map(|t| t.to_string()).unwrap_or_default();
                self.expand(seq, &id, &props);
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
                let mut handled = [false; 2];
                match kind.as_str() {
                    "resize" => self.resize(&id, &props),
                    kind => handled = self.touch(kind, &id, &props),
                }
                let answer = ["handled", "capture"].iter().zip(handled);
                let answer = answer.filter(|(name, is_so)| *is_so || **name == "handled");
                let answer = answer.map(|(name, is_so)| val(name, is_so.to_string()));
                let answer: Vec<Prop> = answer.collect();
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Destroy { id, .. } => {
                if let Some(shown) = self.shown.remove(id.as_ref()) {
                    self.forget(shown.content);
                    let mut queue = self.queue.0.lock().expect("nobody panics with it");
                    queue.retain(|job| job.id != *id);
                }
            }
            _ => {}
        }
    }

    /// The one that an event is about
    fn find(&mut self, id: &str) -> Option<&mut Shown> {
        let id = id.split_once(':').map_or(id, |(_, local)| local);
        let number = id.strip_prefix('p')?.strip_suffix("-root")?;
        let number = number.parse::<u64>().ok()?;
        self.shown.values_mut().find(|s| s.number == number)
    }

    /// Fingers and the pointer. Returns whether it was handled, and whether the pointer should go on
    /// to be ours.
    fn touch(&mut self, kind: &str, id: &str, props: &[Prop]) -> [bool; 2] {
        let Some(shown) = self.find(id) else {
            return [false, false];
        };
        let Some(size) = shown.size().filter(|_| shown.can_zoom()) else {
            return [false, false];
        };
        let at = |name| number(props, name).unwrap_or(0.0);
        let (point, space) = ((at("x"), at("y")), shown.space);
        let settle = |shown: &mut Shown| {
            shown.zoom = shown.zoom.settled(size, space);
            shown.is_settling = true;
        };
        match (kind, get(props, "phase").unwrap_or_default()) {
            ("pinch", "start") => {
                shown.held = Some((shown.zoom, point));
                shown.is_settling = false;
            }
            ("pinch", "move") => {
                let Some((old, from)) = shown.held else {
                    return [false, false];
                };
                let times = number(props, "scale").unwrap_or(1.0);
                shown.zoom = old.pinched(times, from, point, space);
                // A wheel goes in steps.
                shown.is_settling = get(props, "source") == Some("wheel");
            }
            ("pinch", "end" | "cancel") => {
                shown.held = None;
                settle(shown);
            }
            // Without fingers, a double click is for whoever opens files, unless it is larger.
            ("pinch", "double-tap") | ("dblclick", _)
                if kind == "pinch" || shown.zoom.is_larger() =>
            {
                shown.zoom = match shown.zoom.is_larger() {
                    true => Zoom::default(),
                    false => shown.zoom.pinched(2.5, point, point, space),
                };
                settle(shown);
            }
            ("pointerdown", _) if shown.zoom.is_larger() && at("button") == 0.0 => {
                shown.grabbed = Some(point);
                return [true, true];
            }
            ("pointermove", _) => {
                let Some(from) = shown.grabbed.replace(point) else {
                    shown.grabbed = None;
                    return [false, false];
                };
                shown.zoom.x += point.0 - from.0;
                shown.zoom.y += point.1 - from.1;
                shown.zoom = shown.zoom.settled(size, space);
                shown.is_settling = false;
            }
            ("pointerup" | "pointercancel", _) => {
                return [shown.grabbed.take().is_some(), false];
            }
            _ => return [false, false],
        }
        let sharper = Job {
            detail: Some(SHARP),
            tells: false,
            inset: INSET,
            ..shown.job.clone()
        };
        let Some(Content::Picture { width, height, .. }) = shown.content else {
            return [true, false];
        };
        // Smaller ones have all that there is already.
        let is_limited = width.max(height) >= PREVIEW;
        let is_new = shown.sharp.is_none() && shown.held.is_none() && shown.zoom.is_larger();
        let (id, transform) = (format!("p{}-picture", shown.number), shown.transform());
        let square = shown.has_checks().then(|| shown.square());
        if is_new && is_limited {
            shown.sharp = Some(sharper.clone());
            self.push(sharper);
        }
        let squares = square.map(|side| self.checks.props(&self.out, side));
        self.out.batch(|em| {
            em.patch("view", &id, &transform)?;
            match &squares {
                Some(squares) => em.patch("view", &format!("{id}-checks"), squares),
                None => Ok(()),
            }
        });
        [true, false]
    }

    fn push(&self, job: Job) {
        let (queue, wake) = &*self.queue;
        let mut queue = queue.lock().expect("nobody panics with it");
        queue.retain(|j| j.id != job.id);
        queue.push_front(job);
        wake.notify_one();
    }

    fn resize(&mut self, id: &str, props: &[Prop]) {
        let side = |name| get(props, name).and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let Some(shown) = self.find(id) else {
            return;
        };
        shown.space = (side("width"), side("height"));
        if let Some(Content::Picture { width, height, .. }) = shown.content {
            if let Some(size) = shown.size() {
                shown.zoom = shown.zoom.settled(size, shown.space);
            }
            let mut props = shown.fit(width, height).to_vec();
            if shown.zoom.is_larger() {
                props.extend(shown.transform());
            }
            let id = format!("p{}-picture", shown.number);
            self.out.batch(|em| em.patch("view", &id, &props));
        }
    }

    fn forget(&self, content: Option<Content>) {
        if let Some(Content::Picture { image, .. }) = content {
            self.out.lock().forget(image);
        }
    }

    fn expand(&mut self, seq: u64, id: &str, props: &[Prop]) {
        let is_thumbnail = get(props, "kind") == Some("thumbnail");
        let size = get(props, "size").and_then(|s| s.parse().ok());
        let job = Job {
            id: id.to_owned(),
            path: get(props, "path").unwrap_or_default().into(),
            kind: get(props, "type").map(str::to_owned),
            size: is_thumbnail.then(|| size.unwrap_or(64u32).clamp(8, 512)),
            modified: get(props, "modified").unwrap_or_default().to_owned(),
            page: number(props, "page").map_or(1, |p| (p as u32).max(1)),
            detail: number(props, "detail").map(|d| (d as u32).clamp(16, MOST)),
            turn: number(props, "turn").map_or(0, |t| (t as i64).rem_euclid(360) as u32),
            fill: is_thumbnail && has(props, "fill"),
            tells: get(props, "events").is_some_and(|e| e.contains("load")),
            inset: number(props, "inset").map_or(INSET, |i| (i as u32).min(64)),
        };
        let class = get(props, "class").unwrap_or_default().to_owned();
        let old = self.shown.remove(id);
        let is_new = old.as_ref().is_none_or(|o| o.job != job);
        let number = old.as_ref().map(|o| o.number).unwrap_or_else(|| {
            self.next += 1;
            self.next
        });
        // If it is the same file, the old picture stays until there is a new one.
        let is_same = old.as_ref().is_some_and(|o| o.job.path == job.path);
        let space = old.as_ref().map_or((0.0, 0.0), |o| o.space);
        let zoom = old.as_ref().filter(|_| !is_new).map(|o| o.zoom);
        let sharp = old.as_ref().filter(|_| !is_new);
        let sharp = sharp.and_then(|o| o.sharp.clone());
        let mut content = old.and_then(|o| o.content);
        if !is_same {
            self.forget(content.take());
        }
        let shown = Shown {
            plays: can_play(&job).then(|| has(props, "autoplay")),
            job: job.clone(),
            number,
            class,
            content,
            space,
            zoom: zoom.unwrap_or_default(),
            is_settling: false,
            held: None,
            grabbed: None,
            sharp,
            checks: get(props, "checks") != Some("false"),
        };
        let squares = squares(&mut self.checks, &self.out, &shown);
        self.out
            .batch(|em| em.expanded_with(seq, |em| draw(em, &shown, &squares)));
        self.shown.insert(id.to_owned(), shown);
        if is_new && job.path.is_absolute() {
            self.push(job);
        }
    }

    /// Tell whoever asked for it what there is in a file.
    fn tell(&mut self, job: &Job, pages: &[(u32, u32)]) {
        if self
            .shown
            .get(&job.id)
            .is_none_or(|s| s.job.path != job.path)
        {
            return;
        }
        let kind = job.kind.clone();
        let kind = kind.unwrap_or_else(|| make::kind_of(&job.path).to_owned());
        let sizes = pages.iter().map(|(w, h)| format!("{w}x{h}"));
        let props = [
            val("type", kind),
            val("pages", pages.len().to_string()),
            val("sizes", sizes.collect::<Vec<_>>().join(",")),
        ];
        self.out
            .batch(|em| em.event("load", self.events, &job.id, &props));
        self.events += 1;
    }

    fn made(&mut self, job: &Job, made: Option<Made>) {
        let shown = self.shown.get(&job.id);
        let is_wanted = shown.is_some_and(|s| s.job == *job);
        let sharp = shown.filter(|s| s.sharp.as_ref() == Some(job) && !is_wanted);
        let (Some(made), true) = (made, is_wanted || sharp.is_some()) else {
            return;
        };
        // It is shown in the same size, only with more pixels.
        let same = sharp.and_then(|s| match s.content {
            Some(Content::Picture { width, height, .. }) => Some((width, height)),
            _ => None,
        });
        let checks = matches!(made, Made::SeeThrough(_));
        let content = match made {
            Made::Picture(picture) | Made::SeeThrough(picture) => {
                let image = self.out.lock().upload(&picture);
                let (width, height) = same.unwrap_or((picture.width, picture.height));
                Content::Picture {
                    image,
                    width,
                    height,
                    checks,
                }
            }
            Made::Text(text) => Content::Text(text),
            Made::Facts(facts) => Content::Facts(facts),
        };
        let Some(shown) = self.shown.get_mut(&job.id) else {
            return;
        };
        let before = shown.content.replace(content);
        let shown = &self.shown[&job.id];
        let squares = squares(&mut self.checks, &self.out, shown);
        let (kind, place) = shown.place();
        self.out.batch(|em| {
            em.destroy("view", &format!("p{}", shown.number))?;
            em.patch_with(kind, &place, &[] as &[Prop], |em| {
                draw_content(em, shown, &squares)
            })
        });
        self.forget(before);
    }
}

/// What the view behind a picture has, if there is one
fn squares(checks: &mut Checks, out: &SharedOut, shown: &Shown) -> Vec<Prop> {
    match shown.has_checks() {
        true => checks.props(out, shown.square()).to_vec(),
        false => Vec::new(),
    }
}

type Em<'a, W> = &'a mut byo::emitter::Emitter<W>;

fn draw<W: Write>(em: Em<W>, shown: &Shown, squares: &[Prop]) -> io::Result<()> {
    let class = match shown.job.size {
        Some(_) => "relative items-center justify-center shrink-0".to_owned(),
        None => format!(
            "relative items-center justify-center overflow-clip {}",
            shown.class
        ),
    };
    let mut props = vec![val("class", class)];
    if let Some(size) = shown.job.size {
        props.push(val("width", size.to_string()));
        props.push(val("height", size.to_string()));
    } else {
        let more = match shown.can_zoom() {
            true => ",pinch,dblclick,pointerdown,pointermove,pointerup,pointercancel",
            false => "",
        };
        props.push(val("events", format!("resize{more}")));
    }
    em.upsert_with("view", &format!("p{}-root", shown.number), &props, |em| {
        let Some(is_at_once) = shown.plays else {
            return draw_content(em, shown, squares);
        };
        let mut props = vec![
            val("path", shown.job.path.to_string_lossy()),
            val("class", "w-full h-full rounded-concentric"),
            flag("controls"),
        ];
        if is_at_once {
            props.push(flag("autoplay"));
        } else if quick_kind(&shown.job).starts_with("video/") {
            // The picture that we make is enough until someone wants to see more.
            props.push(flag("lazy"));
        }
        let (kind, id) = shown.place();
        // The content is what one sees until it plays, or if nobody can play it.
        em.upsert_with(kind, &id, &props, |em| draw_content(em, shown, squares))
    })
}

/// `squares` is what is behind a picture that one can see through.
fn draw_content<W: Write>(em: Em<W>, shown: &Shown, squares: &[Prop]) -> io::Result<()> {
    let id = format!("p{}", shown.number);
    let center = [val("class", "items-center justify-center w-full h-full")];
    match &shown.content {
        // The icon that whoever wants it has put there
        None => em.upsert_with("view", &id, &center, |em| {
            em.slot_push("_")?;
            em.pop()
        }),
        Some(Content::Picture {
            image,
            width,
            height,
            ..
        }) => {
            let image = image.prop("background-image");
            let mut props = shown.fit(*width, *height).to_vec();
            match shown.zoom.is_larger() {
                true => props.extend(shown.transform()),
                false => props.push(val("class", shown.picture_class())),
            }
            let id_of_picture = format!("{id}-picture");
            em.upsert_with("view", &id, &center, |em| {
                if squares.is_empty() {
                    props.insert(0, image);
                    return em.upsert("view", &id_of_picture, &props);
                }
                // Both are as large as the picture, one on top of the other.
                let class = |more: &str| {
                    val(
                        "class",
                        format!("absolute left-0 top-0 w-full h-full {more}"),
                    )
                };
                em.upsert_with("view", &id_of_picture, &props, |em| {
                    let mut behind = vec![class(checks::CLASS)];
                    behind.extend_from_slice(squares);
                    em.upsert("view", &format!("{id_of_picture}-checks"), &behind)?;
                    let props = [class(""), image];
                    em.upsert("view", &format!("{id_of_picture}-front"), &props)
                })
            })
        }
        Some(Content::Text(text)) => {
            em.upsert_with("view", &id, &[val("class", "w-full h-full")], |em| {
                let class = [val("class", "w-full h-full")];
                em.upsert_with("scroll-view", &format!("{id}-scroll"), &class, |em| {
                    let inset = shown.job.inset;
                    let class = format!("text-xs font-mono text-fg py-2 px-[{inset}px]");
                    let props = [val("content", &**text), val("class", class)];
                    em.upsert("text", &format!("{id}-text"), &props)
                })
            })
        }
        Some(Content::Facts(facts)) => {
            let class = "flex-col items-center justify-center gap-2 w-full h-full";
            em.upsert_with("view", &id, &[val("class", class)], |em| {
                em.upsert_with("view", &format!("{id}-slot"), &[] as &[Prop], |em| {
                    em.slot_push("_")?;
                    em.pop()
                })?;
                let class = "text-xs text-center text-fg-muted";
                let props = [val("content", &**facts), val("class", class)];
                em.upsert("text", &format!("{id}-facts"), &props)
            })
        }
    }
}

fn work(queue: &Queue, sender: &Sender<Input>) {
    loop {
        let job = {
            let (queue, wake) = &**queue;
            let mut queue = queue.lock().expect("nobody panics with it");
            loop {
                match queue.pop_front() {
                    Some(job) => break job,
                    None => queue = wake.wait(queue).expect("nobody panics with it"),
                }
            }
        };
        if job.tells {
            let pages = std::panic::catch_unwind(|| {
                let kind = job.kind.as_deref();
                make::pages(&job.path, kind.unwrap_or_else(|| make::kind_of(&job.path)))
            });
            let _ = sender.send(Input::Pages(job.clone(), pages.unwrap_or_default()));
        }
        // Decoders shouldn't panic, but the others can go on if one does.
        let made = std::panic::catch_unwind(|| make(&job)).unwrap_or(None);
        if sender.send(Input::Made(job, made)).is_err() {
            break;
        }
    }
}

/// Until the input ends
pub fn run(io: Io, _args: Vec<String>) -> i32 {
    #[cfg(target_os = "macos")]
    mac::never_download();
    let (sender, inputs) = mpsc::channel();
    let queue = Queue::default();
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().div_ceil(2).min(4));
    for _ in 0..threads {
        let (queue, sender) = (queue.clone(), sender.clone());
        std::thread::spawn(move || work(&queue, &sender));
    }
    let mut previews = Previews {
        out: SharedOut::new(io.output),
        queue,
        shown: HashMap::new(),
        next: 0,
        events: 0,
        checks: Checks::default(),
    };
    previews
        .out
        .batch(|em| em.claim_many(&["thumbnail", "file-preview"]));
    byo_kit::formats::observe(&previews.out);
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)));
        });
        let _ = sender.send(Input::End);
    });
    for input in inputs {
        match input {
            Input::Commands(commands) => {
                commands.into_iter().for_each(|c| previews.command(c));
            }
            Input::Made(job, made) => previews.made(&job, made),
            Input::Pages(job, pages) => previews.tell(&job, &pages),
            Input::End => break,
        }
    }
    0
}

#[cfg(test)]
mod tests;
