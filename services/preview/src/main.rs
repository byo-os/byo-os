//! Shows what is in files, small as `thumbnail` and large as `file-preview`.
//! See `services/files/FILES.md`. What can be played is in a `media-view`, see
//! `services/media/MEDIA.md`.
//!
//! This is a program of its own because files can be broken in ways that nobody has thought of.
//! If it crashes, there only are icons for a moment.

#[cfg(target_os = "macos")]
mod mac;
mod make;

use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};

use byo::protocol::RequestKind;
use byo::{Command, Prop};
use byo_kit::icons::Picture;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::props::{get, has, number};
use byo_kit::types;

/// So much of a text is shown.
const TEXT_LENGTH: u64 = 16 * 1024;
const TEXT_LINES: usize = 300;

/// How large a preview is made, in pixels.
const PREVIEW: u32 = 1600;

/// The largest picture that can be asked for
const MOST: u32 = 8192;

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
    /// Whoever wants it is told what there is.
    tells: bool,
}

#[derive(Debug, PartialEq)]
enum Made {
    Picture(Picture),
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
}

impl Shown {
    /// What the content is in
    fn place(&self) -> (&'static str, String) {
        match self.plays {
            Some(_) => ("media-view", format!("p{}-media", self.number)),
            None => ("view", format!("p{}-root", self.number)),
        }
    }

    /// How large a picture is shown: as large as fits, but not larger than it is.
    fn fit(&self, width: u32, height: u32) -> [Prop; 2] {
        let (width, height) = (f64::from(width), f64::from(height));
        let space = self.job.size.map_or(self.space, |s| (s.into(), s.into()));
        let most = match self.job.detail {
            Some(_) => f64::INFINITY,
            None => 1.0,
        };
        let scale = (space.0 / width).min(space.1 / height).min(most);
        [("width", width), ("height", height)]
            .map(|(name, side)| val(name, format!("{:.1}", (side * scale).max(1.0))))
    }
}

enum Content {
    Picture(Image, u32, u32),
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
}

fn make(job: &Job) -> Option<Made> {
    let kind = match &job.kind {
        Some(kind) => kind.clone(),
        None => make::kind_of(&job.path).to_owned(),
    };
    if let Some(size) = job.size {
        return make::thumbnail(&job.path, &kind, size * 2).map(Made::Picture);
    }
    let size = job.detail.unwrap_or(PREVIEW);
    if let Some(picture) = make::picture(&job.path, &kind, size, job.page) {
        return Some(Made::Picture(make::turn(picture, job.turn)));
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
    let info = std::fs::metadata(&job.path).ok()?;
    let facts = match info.is_dir() {
        true => {
            let count = std::fs::read_dir(&job.path).map_or(0, Iterator::count);
            format!("{count} items")
        }
        false if make::is_in_cloud(&job.path) => {
            format!("{kind}\nOnly in the cloud. Open it to have it here.")
        }
        false => format!("{kind}\n{} bytes", info.len()),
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
                if kind.as_str() == "resize" {
                    self.resize(&id, &props);
                }
                let handled = [val("handled", "false")];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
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

    fn resize(&mut self, id: &str, props: &[Prop]) {
        let id = id.split_once(':').map_or(id, |(_, local)| local);
        let number = id.strip_prefix('p').and_then(|i| i.strip_suffix("-root"));
        let number = number.and_then(|n| n.parse::<u64>().ok());
        let side = |name| get(props, name).and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let shown = self.shown.values_mut().find(|s| Some(s.number) == number);
        let Some(shown) = shown else {
            return;
        };
        shown.space = (side("width"), side("height"));
        if let Some(Content::Picture(_, width, height)) = shown.content {
            let size = shown.fit(width, height);
            let id = format!("p{}-picture", shown.number);
            self.out.batch(|em| em.patch("view", &id, &size));
        }
    }

    fn forget(&self, content: Option<Content>) {
        if let Some(Content::Picture(image, ..)) = content {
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
            tells: get(props, "events").is_some_and(|e| e.contains("load")),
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
        };
        self.out
            .batch(|em| em.expanded_with(seq, |em| draw(em, &shown)));
        self.shown.insert(id.to_owned(), shown);
        if is_new && job.path.is_absolute() {
            let (queue, wake) = &*self.queue;
            let mut queue = queue.lock().expect("nobody panics with it");
            queue.retain(|j| j.id != job.id);
            queue.push_front(job);
            wake.notify_one();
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
        let is_wanted = self.shown.get(&job.id).is_some_and(|s| s.job == *job);
        let (Some(made), true) = (made, is_wanted) else {
            return;
        };
        let content = match made {
            Made::Picture(picture) => {
                let image = self.out.lock().upload(&picture);
                Content::Picture(image, picture.width, picture.height)
            }
            Made::Text(text) => Content::Text(text),
            Made::Facts(facts) => Content::Facts(facts),
        };
        let Some(shown) = self.shown.get_mut(&job.id) else {
            return;
        };
        let before = shown.content.replace(content);
        let shown = &self.shown[&job.id];
        let (kind, place) = shown.place();
        self.out.batch(|em| {
            em.destroy("view", &format!("p{}", shown.number))?;
            em.patch_with(kind, &place, &[] as &[Prop], |em| draw_content(em, shown))
        });
        self.forget(before);
    }
}

type Em<'a, W> = &'a mut byo::emitter::Emitter<W>;

fn draw<W: Write>(em: Em<W>, shown: &Shown) -> io::Result<()> {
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
        props.push(val("events", "resize"));
    }
    em.upsert_with("view", &format!("p{}-root", shown.number), &props, |em| {
        let Some(is_at_once) = shown.plays else {
            return draw_content(em, shown);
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
        em.upsert_with(kind, &id, &props, |em| draw_content(em, shown))
    })
}

fn draw_content<W: Write>(em: Em<W>, shown: &Shown) -> io::Result<()> {
    let id = format!("p{}", shown.number);
    let center = [val("class", "items-center justify-center w-full h-full")];
    match &shown.content {
        // The icon that whoever wants it has put there
        None => em.upsert_with("view", &id, &center, |em| {
            em.slot_push("_")?;
            em.pop()
        }),
        Some(Content::Picture(image, width, height)) => {
            let mut props = vec![image.prop("background-image")];
            props.extend(shown.fit(*width, *height));
            props.push(val("class", "rounded-concentric-sm shrink-0"));
            em.upsert_with("view", &id, &center, |em| {
                em.upsert("view", &format!("{id}-picture"), &props)
            })
        }
        Some(Content::Text(text)) => {
            em.upsert_with("view", &id, &[val("class", "w-full h-full")], |em| {
                let class = [val("class", "w-full h-full")];
                em.upsert_with("scroll-view", &format!("{id}-scroll"), &class, |em| {
                    let class = "text-xs font-mono text-fg p-2";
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

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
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
        out: SharedOut::new(io::stdout()),
        queue,
        shown: HashMap::new(),
        next: 0,
        events: 0,
    };
    previews
        .out
        .batch(|em| em.claim_many(&["thumbnail", "file-preview"]));
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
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
}

#[cfg(test)]
mod tests;
