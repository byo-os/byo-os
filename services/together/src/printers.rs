//! Printing on a printer of another device. Here, someone has a finished PDF. It goes there in parts, and is
//! printed once all of it is there. A job has an ID that nobody can guess, so it can go on after the
//! connection was cut, and is never printed twice.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo_kit::out::{base64, flag, val};
use byo_kit::props::{get, number};
use byo_kit::tr;
use serde::{Deserialize, Serialize};

use crate::cx::{Cx, Device, Feature, Work, line};
use crate::lp::{Job, Options, is_queue};
use crate::objects::difference;

/// In bytes. There are maps and photos that are as large.
pub const LARGEST: u64 = 200 * 1024 * 1024;
pub const PART: u64 = 512 * 1024;

const MOST_PRINTERS: usize = 50;
const MOST_JOBS: usize = 20;
/// Of others at once, and how much they may take on our disk together
const MOST_GUESTS: usize = 8;
const MOST_BYTES: u64 = 1024 * 1024 * 1024;

const PATIENCE: u64 = 20_000;
/// How often to ask whether it is printed
const EVERY: u64 = 2000;
const RETRY: u64 = 5000;
/// What isn't continued for that long goes away, here in milliseconds of `now`.
const FORGOTTEN: u64 = 86_400_000;
/// How long a job that was printed is known, in milliseconds
const KNOWN: i64 = 7 * 86_400_000;
const MOST_KNOWN: usize = 1000;
/// How long someone can read what went wrong
const SHOWN: u64 = 600_000;

const TARGET: &str = "together:printing";

/// The jobs that were given to the printing system here, with when, and whether it has said yes. If it hasn't when we
/// start again, nobody knows whether it was printed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Printed(BTreeMap<String, (i64, bool)>);

#[derive(Debug, Clone, PartialEq)]
struct Shown {
    id: String,
    props: Vec<Prop>,
    /// What programs there call it
    queue: String,
}

/// How far a job is that goes to another device
#[derive(Debug, Clone, PartialEq)]
enum Step {
    /// Our disk opens it for the request with this number.
    Opening(u64),
    /// Until there is a connection, but not before this
    Waiting(u64),
    Beginning(u64, u64),
    /// Our disk reads a part.
    Reading,
    /// It is sent, up to there
    Sending(u64, u64, u64),
    Ending(u64, u64),
    /// It is asked again whether it is printed, at this time.
    Printing(u64),
    /// Someone sees until then what went wrong.
    Failed(u64),
}

#[derive(Debug)]
struct Out {
    /// For the disk, and in the ID of the `task`
    number: u64,
    /// What the other device knows it by
    job: String,
    device: Device,
    queue: String,
    options: Options,
    size: u64,
    at: u64,
    step: Step,
    shown: Vec<Prop>,
}

/// One from another device
#[derive(Debug)]
struct Guest {
    queue: String,
    options: Options,
    size: u64,
    /// How much is there
    have: u64,
    /// A part is being written, for the request with this number.
    writing: Option<u64>,
    touched: u64,
    state: State,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Getting,
    Printing,
    Failed(&'static str),
}

#[derive(Debug)]
pub struct Printers {
    /// Makes the IDs of jobs
    key: [u8; 32],
    printed: Printed,
    is_changed: bool,
    shown: BTreeMap<(Device, String), Shown>,
    out: Vec<Out>,
    guests: BTreeMap<String, Guest>,
    is_sharing: bool,
}

/// `failed` and so on, for people
fn text(word: &str, device: &str) -> String {
    match word {
        "large" => tr!("The document is too large to be sent").into(),
        "format" => tr!("The document isn’t a PDF").into(),
        "printer" => tr!("“{device}” doesn’t have this printer any more", device),
        "off" => tr!("“{device}” doesn’t share its printers any more", device),
        "unsure" => tr!("“{device}” was restarted. It may have been printed", device),
        "file" => tr!("The document can’t be read").into(),
        _ => tr!("“{device}” couldn’t print it", device),
    }
}

fn is_job(id: &str) -> bool {
    let is_hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    id.len() == 32 && id.chars().all(is_hex)
}

impl Printers {
    pub fn new(printed: Printed, key: [u8; 32]) -> Self {
        Self {
            key,
            printed,
            is_changed: false,
            shown: BTreeMap::new(),
            out: Vec::new(),
            guests: BTreeMap::new(),
            is_sharing: false,
        }
    }

    // -- Printers of others, here -------------------------------------------------

    pub fn there(&mut self, device: &str, cx: &mut Cx) {
        let name = cx.name(device);
        let mut own = BTreeMap::new();
        if let Some(far) = cx.far(device, Feature::Print)
            && far.get(TARGET).is_some()
        {
            for (id, printer) in far.of("printer").into_iter().take(MOST_PRINTERS) {
                let queue = printer.text("printer");
                if !is_queue(queue) {
                    continue;
                }
                let label = line(printer.text("name"), 100);
                let label = if label.is_empty() {
                    queue.to_owned()
                } else {
                    label
                };
                let state = printer.text("state");
                let known = ["ready", "printing", "paused"].contains(&state);
                let props = vec![
                    val("name", label),
                    val("from-device", name.as_str()),
                    val("state", if known { state } else { "ready" }),
                ];
                own.insert(id.clone(), (queue.to_owned(), props));
            }
        }
        self.shown.retain(|(d, id), shown| {
            let is_kept = d != device || own.contains_key(id);
            if !is_kept {
                cx.here.remove("shared-printer", &shown.id);
            }
            is_kept
        });
        for (id, (queue, props)) in own {
            let key = (device.to_owned(), id);
            match self.shown.get_mut(&key) {
                Some(shown) => {
                    let changed = difference(&shown.props, &props);
                    if !changed.is_empty() {
                        cx.here.patch("shared-printer", &shown.id, &changed);
                    }
                    (shown.props, shown.queue) = (props, queue);
                }
                None => {
                    let id = format!("p{}", cx.number());
                    cx.here.put("shared-printer", &id, &props);
                    self.shown.insert(key, Shown { id, props, queue });
                }
            }
        }
    }

    pub fn closed(&mut self, device: &str, cx: &mut Cx) {
        self.there(device, cx);
        for out in self.out.iter_mut().filter(|o| o.device == device) {
            if !matches!(out.step, Step::Opening(_) | Step::Failed(_)) {
                out.step = Step::Waiting(cx.now);
            }
        }
    }

    // -- Requests -------------------------------------------------------------------

    pub fn request(&mut self, kind: &str, seq: u64, id: &str, props: &[Prop], cx: &mut Cx) -> bool {
        match (id, kind) {
            ("together", "print") => self.print(seq, props, cx),
            ("printing", _) => {
                let job = get(props, "job").unwrap_or_default().to_owned();
                let answer = if !cx.choices.has(Feature::Print) {
                    Err("off")
                } else if !is_job(&job) {
                    Err("unknown")
                } else {
                    match kind {
                        "print-begin" => self.begin(&job, props, cx),
                        "print-part" => match self.part(seq, &job, props, cx) {
                            Ok(()) => return true,
                            Err(error) => Err(error),
                        },
                        "print-end" => self.finish(&job, cx),
                        "print-cancel" => self.cancel(&job, cx),
                        _ => return false,
                    }
                };
                let answer = answer.unwrap_or_else(|error| vec![val("error", error)]);
                cx.answer(kind, seq, &answer);
            }
            _ => return false,
        }
        true
    }

    // -- Jobs of others -----------------------------------------------------------

    /// What is said about a job that was given to the printing system
    fn known(&self, job: &str) -> Option<Result<Vec<Prop>, &'static str>> {
        if let Some(guest) = self.guests.get(job) {
            return match guest.state {
                State::Getting => None,
                State::Printing => Some(Ok(vec![val("state", "printing")])),
                State::Failed(error) => Some(Err(error)),
            };
        }
        let (_, is_done) = self.printed.0.get(job)?;
        Some(match is_done {
            true => Ok(vec![val("state", "done")]),
            false => Err("unsure"),
        })
    }

    fn begin(&mut self, job: &str, props: &[Prop], cx: &mut Cx) -> Result<Vec<Prop>, &'static str> {
        if let Some(known) = self.known(job) {
            return known;
        }
        if let Some(guest) = self.guests.get_mut(job) {
            guest.touched = cx.now;
            // What is being written comes again, and isn't taken twice.
            return Ok(vec![val("have", guest.have.to_string())]);
        }
        let queue = get(props, "printer").unwrap_or_default();
        // Only those that everyone sees
        let printers = cx.objects.of("printer");
        if !is_queue(queue) || !printers.iter().any(|(_, p)| p.text("printer") == queue) {
            return Err("printer");
        }
        let size = number(props, "size").filter(|s| s.fract() == 0.0 && *s >= 1.0);
        let size = size.filter(|s| *s <= LARGEST as f64).ok_or("large")? as u64;
        let options = Options::read(props).ok_or("failed")?;
        let taken: u64 = self.guests.values().map(|g| g.size).sum();
        if self.guests.len() >= MOST_GUESTS || taken + size > MOST_BYTES {
            return Err("busy");
        }
        let guest = Guest {
            queue: queue.to_owned(),
            options,
            size,
            have: 0,
            writing: None,
            touched: cx.now,
            state: State::Getting,
        };
        self.guests.insert(job.to_owned(), guest);
        Ok(vec![val("have", "0")])
    }

    /// It is answered once it is on the disk.
    fn part(
        &mut self,
        seq: u64,
        job: &str,
        props: &[Prop],
        cx: &mut Cx,
    ) -> Result<(), &'static str> {
        let guest = self.guests.get_mut(job).ok_or("unknown")?;
        if guest.state != State::Getting || guest.writing.is_some() {
            return Err("again");
        }
        let at = number(props, "at").filter(|a| *a >= 0.0).ok_or("again")? as u64;
        let data = get(props, "data").and_then(|d| BASE64.decode(d).ok());
        let data = data.filter(|d| !d.is_empty() && d.len() as u64 <= PART);
        let data = data.ok_or("again")?;
        if at != guest.have || at + data.len() as u64 > guest.size {
            return Err("again");
        }
        if at == 0 && !data.starts_with(b"%PDF-") {
            self.guests.remove(job);
            return Err("format");
        }
        guest.touched = cx.now;
        guest.writing = Some(seq);
        cx.work.push(Work::KeepPdf {
            job: job.to_owned(),
            at,
            data,
        });
        Ok(())
    }

    pub fn kept(&mut self, job: &str, have: Option<u64>, cx: &mut Cx) {
        let Some(guest) = self.guests.get_mut(job) else {
            // It was canceled in the meantime.
            return cx.work.push(Work::DropPdf(job.to_owned()));
        };
        let seq = guest.writing.take();
        let answer = match have {
            Some(have) => {
                guest.have = have;
                val("have", have.to_string())
            }
            None => {
                self.guests.remove(job);
                cx.work.push(Work::DropPdf(job.to_owned()));
                val("error", "failed")
            }
        };
        if let Some(seq) = seq {
            cx.answer("print-part", seq, &[answer]);
        }
    }

    fn finish(&mut self, job: &str, cx: &mut Cx) -> Result<Vec<Prop>, &'static str> {
        if let Some(known) = self.known(job) {
            return known;
        }
        let guest = self.guests.get_mut(job).ok_or("unknown")?;
        if guest.have != guest.size || guest.writing.is_some() {
            return Err("again");
        }
        guest.state = State::Printing;
        guest.touched = cx.now;
        let work = Job {
            id: job.to_owned(),
            queue: guest.queue.clone(),
            options: guest.options.clone(),
        };
        // Before it is printed, so that it isn't printed twice, whatever happens now
        self.printed.0.insert(job.to_owned(), (cx.clock, false));
        self.is_changed = true;
        self.save(cx);
        cx.work.push(Work::PrintPdf(work));
        Ok(vec![val("state", "printing")])
    }

    pub fn printed(&mut self, job: &str, result: Result<(), &'static str>, cx: &mut Cx) {
        cx.work.push(Work::DropPdf(job.to_owned()));
        match result {
            Ok(()) => {
                self.guests.remove(job);
                self.printed.0.insert(job.to_owned(), (cx.clock, true));
            }
            Err(error) => {
                // The printing system has said no, so nothing was printed.
                self.printed.0.remove(job);
                if let Some(guest) = self.guests.get_mut(job) {
                    guest.state = State::Failed(error);
                    guest.size = 0;
                }
            }
        }
        self.is_changed = true;
    }

    fn cancel(&mut self, job: &str, cx: &mut Cx) -> Result<Vec<Prop>, &'static str> {
        match self.guests.get(job) {
            Some(guest) if guest.state != State::Printing => {
                self.guests.remove(job);
                cx.work.push(Work::DropPdf(job.to_owned()));
                Ok(Vec::new())
            }
            Some(_) => Err("printing"),
            None => Ok(Vec::new()),
        }
    }

    // -- Our jobs ---------------------------------------------------------------------

    fn print(&mut self, seq: u64, props: &[Prop], cx: &mut Cx) {
        let printer = get(props, "printer").and_then(|p| cx.own(p));
        let found = self
            .shown
            .iter()
            .find(|(_, s)| Some(s.id.as_str()) == printer);
        let Some(((device, _), shown)) = found else {
            return cx.answer(
                "print",
                seq,
                &[val("error", tr!("The printer isn’t there any more"))],
            );
        };
        let path = get(props, "path").filter(|p| p.starts_with('/'));
        let (Some(path), Some(options)) = (path, Options::read(props)) else {
            return cx.answer(
                "print",
                seq,
                &[val("error", tr!("The document can’t be printed like this"))],
            );
        };
        if self.out.len() >= MOST_JOBS {
            let text = tr!("Too many documents are waiting to be printed");
            return cx.answer("print", seq, &[val("error", text)]);
        }
        let number = cx.number();
        let what = format!("{number} {} {}", cx.clock, cx.now);
        let job = blake3::keyed_hash(&self.key, what.as_bytes()).to_hex();
        self.out.push(Out {
            number,
            job: job.chars().take(32).collect(),
            device: device.clone(),
            queue: shown.queue.clone(),
            options,
            size: 0,
            at: 0,
            step: Step::Opening(seq),
            shown: Vec::new(),
        });
        cx.work.push(Work::OpenPdf(number, path.to_owned()));
    }

    /// The disk has opened a file. From now on, whoever has made it can remove it.
    pub fn opened_file(&mut self, number: u64, size: Result<u64, &'static str>, cx: &mut Cx) {
        let Some(index) = self.out.iter().position(|o| o.number == number) else {
            return cx.work.push(Work::ClosePdf(number));
        };
        let out = &mut self.out[index];
        let Step::Opening(seq) = out.step else {
            return;
        };
        let size = size.and_then(|s| if s > LARGEST { Err("large") } else { Ok(s) });
        match size {
            Ok(size) => {
                out.size = size;
                out.step = Step::Waiting(cx.now);
                cx.answer("print", seq, &[flag("taken")]);
            }
            Err(word) => {
                let device = cx.name(&out.device);
                cx.answer("print", seq, &[val("error", text(word, &device))]);
                self.out.remove(index);
                cx.work.push(Work::ClosePdf(number));
            }
        }
    }

    pub fn read(&mut self, number: u64, at: u64, data: Option<Vec<u8>>, cx: &mut Cx) {
        let Some(out) = self.out.iter_mut().find(|o| o.number == number) else {
            return;
        };
        if out.step != Step::Reading || out.at != at {
            return;
        }
        let Some(data) = data.filter(|d| !d.is_empty()) else {
            return Self::fail(out, "file", cx);
        };
        let upto = at + data.len() as u64;
        let props = [
            val("job", out.job.as_str()),
            val("at", at.to_string()),
            val("data", base64(&data)),
        ];
        let seq = cx.ask_there(&out.device, Feature::Print, "print-part", TARGET, &props);
        out.step = match seq {
            Some(seq) => Step::Sending(seq, cx.now + PATIENCE, upto),
            None => Step::Waiting(cx.now + RETRY),
        };
        cx.wake_at(cx.now + RETRY);
    }

    fn fail(out: &mut Out, word: &str, cx: &mut Cx) {
        let device = cx.name(&out.device);
        out.step = Step::Failed(cx.now + SHOWN);
        out.shown = vec![
            val(
                "title",
                tr!("“{title}” wasn’t printed", title = out.options.title),
            ),
            val("icon", "sf:printer fd:document-print"),
            val("status", text(word, &device)),
            val("state", "failed"),
            val("can", "cancel"),
        ];
        if word == "unsure" {
            out.shown[0] = val(
                "title",
                tr!("“{title}” may not be printed", title = out.options.title),
            );
        }
        cx.here.put("task", &format!("t{}", out.number), &out.shown);
        cx.work.push(Work::ClosePdf(out.number));
        cx.wake_at(cx.now + SHOWN);
    }

    /// Read what comes next, or say that this was all.
    fn go_on(out: &mut Out, cx: &mut Cx) {
        if out.at < out.size {
            out.step = Step::Reading;
            cx.work.push(Work::ReadPdf(out.number, out.at));
            return;
        }
        let job = [val("job", out.job.as_str())];
        let seq = cx.ask_there(&out.device, Feature::Print, "print-end", TARGET, &job);
        out.step = match seq {
            Some(seq) => Step::Ending(seq, cx.now + PATIENCE),
            None => Step::Waiting(cx.now + RETRY),
        };
    }

    pub fn answer(&mut self, seq: u64, props: &[Prop], cx: &mut Cx) -> bool {
        let is_it = |out: &Out| matches!(out.step, Step::Beginning(s, _) | Step::Sending(s, ..) | Step::Ending(s, _) if s == seq);
        let Some(index) = self.out.iter().position(is_it) else {
            return false;
        };
        let out = &mut self.out[index];
        let have = number(props, "have").filter(|h| *h >= 0.0 && *h <= out.size as f64);
        match (get(props, "error"), get(props, "state")) {
            // It isn't known there any more, or not at that place. So everything begins with what it has.
            (Some("unknown" | "again"), _) => {
                if matches!(out.step, Step::Beginning(..)) {
                    Self::fail(out, "failed", cx);
                } else {
                    out.step = Step::Waiting(cx.now + 1000);
                }
            }
            (Some("busy"), _) => out.step = Step::Waiting(cx.now + 30_000),
            (Some(word), _) => {
                let word = word.to_owned();
                Self::fail(out, &word, cx);
            }
            (None, Some("done")) => {
                let id = format!("t{}", out.number);
                if !out.shown.is_empty() {
                    cx.here.remove("task", &id);
                }
                cx.work.push(Work::ClosePdf(out.number));
                self.out.remove(index);
                return true;
            }
            (None, Some("printing")) => out.step = Step::Printing(cx.now + EVERY),
            _ => match (have, &out.step) {
                (Some(have), Step::Beginning(..)) => {
                    out.at = have as u64;
                    Self::go_on(out, cx);
                }
                (Some(have), Step::Sending(_, _, upto)) if have == *upto as f64 => {
                    out.at = *upto;
                    Self::go_on(out, cx);
                }
                _ => Self::fail(out, "failed", cx),
            },
        }
        self.show(cx);
        true
    }

    /// `None` if it isn't about a task of ours.
    pub fn event(&mut self, kind: &str, id: &str, cx: &mut Cx) -> Option<bool> {
        let number: u64 = id.strip_prefix('t')?.parse().ok()?;
        let index = self.out.iter().position(|o| o.number == number)?;
        if !matches!(kind, "cancel" | "close") {
            return Some(false);
        }
        let out = self.out.remove(index);
        if !matches!(out.step, Step::Failed(_)) {
            let job = [val("job", out.job.as_str())];
            cx.ask_there(&out.device, Feature::Print, "print-cancel", TARGET, &job);
            cx.work.push(Work::ClosePdf(number));
        }
        cx.here.remove("task", id);
        Some(true)
    }

    // -- What goes on -----------------------------------------------------------------

    fn show(&mut self, cx: &mut Cx) {
        for out in &mut self.out {
            if matches!(out.step, Step::Opening(_) | Step::Failed(_)) {
                continue;
            }
            let device = cx.name(&out.device);
            let is_there = cx.is_open(&out.device, Feature::Print);
            let status = match out.step {
                _ if !is_there => tr!("Waiting for “{device}”", device),
                Step::Printing(_) => tr!("Printing on “{device}”", device),
                _ => tr!("Sending to “{device}”", device),
            };
            let mut props = vec![
                val(
                    "title",
                    tr!("Printing “{title}”", title = out.options.title),
                ),
                val("icon", "sf:printer fd:document-print"),
                val("status", status),
                val("state", if is_there { "running" } else { "waiting" }),
                val("can", "cancel"),
            ];
            if !matches!(out.step, Step::Printing(_) | Step::Ending(..)) {
                props.push(val("done", out.at.to_string()));
                props.push(val("total", out.size.to_string()));
                props.push(val("unit", "bytes"));
            }
            if out.shown != props {
                cx.here.put("task", &format!("t{}", out.number), &props);
                out.shown = props;
            }
        }
    }

    pub fn tick(&mut self, cx: &mut Cx) {
        let is_on = cx.choices.has(Feature::Print) && cx.first("printer").is_some();
        if is_on != self.is_sharing {
            self.is_sharing = is_on;
            match is_on {
                true => cx.here.put("shared-printing", "printing", &[]),
                false => cx.here.remove("shared-printing", "printing"),
            }
        }
        for out in &mut self.out {
            match out.step {
                Step::Waiting(at) if at <= cx.now => {
                    if !cx.is_open(&out.device, Feature::Print) {
                        continue;
                    }
                    let mut props = out.options.props();
                    props.push(val("job", out.job.as_str()));
                    props.push(val("printer", out.queue.as_str()));
                    props.push(val("size", out.size.to_string()));
                    let seq =
                        cx.ask_there(&out.device, Feature::Print, "print-begin", TARGET, &props);
                    if let Some(seq) = seq {
                        out.step = Step::Beginning(seq, cx.now + PATIENCE);
                    }
                }
                Step::Printing(at) if at <= cx.now => Self::go_on(out, cx),
                Step::Beginning(_, until) | Step::Sending(_, until, _) | Step::Ending(_, until)
                    if until <= cx.now =>
                {
                    out.step = Step::Waiting(cx.now + RETRY);
                }
                _ => {}
            }
            match out.step {
                Step::Waiting(at)
                | Step::Printing(at)
                | Step::Beginning(_, at)
                | Step::Sending(_, at, _)
                | Step::Ending(_, at)
                | Step::Failed(at)
                    if at > cx.now =>
                {
                    cx.wake_at(at);
                }
                _ => {}
            }
        }
        self.out.retain(|out| {
            let is_kept = !matches!(out.step, Step::Failed(at) if at <= cx.now);
            if !is_kept {
                cx.here.remove("task", &format!("t{}", out.number));
            }
            is_kept
        });
        let now = cx.now;
        self.guests.retain(|job, guest| {
            let is_kept = match guest.state {
                State::Printing => true,
                State::Getting => guest.touched + FORGOTTEN > now,
                State::Failed(_) => guest.touched + SHOWN > now,
            };
            if !is_kept {
                cx.work.push(Work::DropPdf(job.clone()));
            }
            is_kept
        });
        self.show(cx);
        self.save(cx);
    }

    fn save(&mut self, cx: &mut Cx) {
        if !std::mem::take(&mut self.is_changed) {
            return;
        }
        let clock = cx.clock;
        self.printed
            .0
            .retain(|_, (at, _)| at.saturating_add(KNOWN) > clock);
        while self.printed.0.len() > MOST_KNOWN {
            let oldest = self.printed.0.iter().min_by_key(|(_, (at, _))| *at);
            let Some(oldest) = oldest.map(|(id, _)| id.clone()) else {
                break;
            };
            self.printed.0.remove(&oldest);
        }
        if let Ok(text) = serde_json::to_string(&self.printed) {
            cx.work.push(Work::Save("printed.json", text));
        }
    }
}
