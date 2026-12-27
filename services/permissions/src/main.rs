//! Asks people what apps may do. The orchestrator says what there is to ask, with
//! `permission-question` objects, and gets the answer with `?decide`. See `PERMISSIONS.md` in the
//! folder of the orchestrator.
//!
//! Everything that is shown about an app is from the orchestrator, and its name and picture from
//! `byo-apps`, never from the app itself.

mod draw;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::byo_write;
use byo::protocol::Command;
use byo::tree::ObjectTree;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;

use draw::Question;

/// Whoever is about to click on something shouldn't answer a question that they haven't seen.
const TIME_TO_READ: Duration = Duration::from_millis(800);

const OBSERVED: [&str; 3] = ["permission-question", "application", "appearance"];

/// The question that is there now
struct Shown {
    id: String,
    number: u32,
    since: Instant,
    /// What was drawn of it, to know whether that has changed
    commands: Vec<u8>,
}

struct Asker {
    out: SharedOut,
    tree: ObjectTree,
    shown: Option<Shown>,
    last: u32,
    seq: u64,
    /// Those that were answered, and that the orchestrator hasn't taken away yet
    answered: BTreeSet<String>,
}

/// The number in an ID of the orchestrator, or nothing for something that isn't from there
fn number_of(id: &str) -> Option<u64> {
    id.strip_prefix("orchestrator:question")?.parse().ok()
}

impl Asker {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| em.observe_many(&OBSERVED));
        Self {
            out,
            tree: ObjectTree::new(),
            shown: None,
            last: 0,
            seq: 0,
            answered: BTreeSet::new(),
        }
    }

    /// Those that nobody has answered yet, the oldest first
    fn questions(&self) -> Vec<&Object> {
        let all = self.tree.objects_of_type(OBSERVED[0]).into_iter();
        let all = all.filter_map(|q| Some((number_of(&q.id)?, q)));
        let mut all: Vec<_> = all
            .filter(|(_, q)| !self.answered.contains(&q.id))
            .collect();
        all.sort_by_key(|(number, _)| *number);
        all.into_iter().map(|(_, q)| q).collect()
    }

    /// The installed app that a question is about, if it is one
    fn application(&self, question: &Object) -> Option<&Object> {
        let id = text(question, "app").strip_prefix("app-")?;
        let id = format!("apps:{id}");
        let mut all = self.tree.objects_of_type("application").into_iter();
        all.find(|a| a.id == id)
    }

    /// How much larger text is than usual. If several say something, it is the largest, so that
    /// everything has enough space.
    fn text_scale(&self) -> f32 {
        let all = self.tree.objects_of_type("appearance").into_iter();
        let scales = all.filter_map(|a| text(a, "text-scale").parse::<f32>().ok());
        scales.reduce(f32::max).unwrap_or(1.0)
    }

    fn describe<'a>(
        &'a self,
        of: &'a Object,
        shown: &Shown,
        more: usize,
        now: Instant,
    ) -> Question<'a> {
        let application = self.application(of);
        let named = application
            .map(|a| text(a, "name"))
            .filter(|n| !n.is_empty());
        let program = text(of, "program");
        // Of a program that isn't installed as an app, only the file is known.
        let file = program.rsplit('/').next().filter(|f| !f.is_empty());
        let name = named.or(file).unwrap_or_else(|| text(of, "app"));
        let picture = application.map(|a| text(a, "icon"));
        Question {
            number: shown.number,
            name: byo_kit::out::clean(name, 200),
            picture: picture.filter(|p| p.starts_with('$')),
            icon: text(of, "icon"),
            question: text(of, "question"),
            note: text(of, "note"),
            program,
            is_once: is(of, "once"),
            text_scale: self.text_scale(),
            is_ready: now.saturating_duration_since(shown.since) >= TIME_TO_READ,
            more,
        }
    }

    fn draw(&mut self, now: Instant) {
        let questions = self.questions();
        // The one that is there stays, so that nothing changes below the pointer.
        let current = self.shown.as_ref().map(|s| s.id.as_str());
        let kept = questions.iter().find(|q| Some(q.id.as_str()) == current);
        let next = kept.or(questions.first()).map(|q| q.id.clone());
        let more = questions.len().saturating_sub(1);
        let mut page = Page::new(());
        if self.shown.as_ref().map(|s| &s.id) != next.as_ref()
            && let Some(old) = self.shown.take()
        {
            page.remove("view", &draw::root(old.number));
        }
        let Some(id) = next else {
            return page.send(&self.out);
        };
        let is_new = self.shown.is_none();
        let mut shown = self.shown.take().unwrap_or_else(|| {
            self.last += 1;
            Shown {
                id: id.clone(),
                number: self.last,
                since: now,
                commands: Vec::new(),
            }
        });
        if let Some(object) = self.tree.get(&id) {
            let mut content = Page::new(());
            draw::question(&self.describe(object, &shown, more, now), &mut content);
            if content.commands != shown.commands {
                page.commands.extend_from_slice(&content.commands);
                shown.commands = content.commands;
            }
        }
        if is_new {
            page.focus(&draw::root(shown.number), "");
        }
        self.shown = Some(shown);
        page.send(&self.out);
    }

    /// When the buttons can be used
    fn ready_at(&self) -> Option<Instant> {
        self.shown.as_ref().map(|s| s.since + TIME_TO_READ)
    }

    fn event(&mut self, kind: &str, id: &str, key: Option<&str>, now: Instant) -> bool {
        let id = id.rsplit(':').next().unwrap_or(id);
        let Some((name, number)) = id.rsplit_once('-') else {
            return false;
        };
        let is_ready = self.ready_at().is_some_and(|at| at <= now);
        // A click on the one before it doesn't count.
        let is_current = self
            .shown
            .as_ref()
            .is_some_and(|s| s.number.to_string() == number);
        match (kind, name) {
            ("press", "allow" | "once" | "deny") if is_ready && is_current => self.answer(name),
            ("keydown", "ask") if key == Some("Escape") && is_ready && is_current => {
                self.answer("later");
            }
            // Nothing goes to what is behind it.
            ("keydown" | "pointerdown", "ask") | ("press", _) => {}
            _ => return false,
        }
        true
    }

    fn answer(&mut self, answer: &str) {
        let Some(shown) = &self.shown else {
            return;
        };
        let props = [val("question", shown.id.as_str()), val("answer", answer)];
        self.out
            .batch(|em| em.request("decide", self.seq, "orchestrator:session", &props));
        self.seq += 1;
        self.answered.insert(shown.id.clone());
    }

    fn update(&mut self, commands: Vec<Command>, now: Instant) {
        let mut objects = Vec::new();
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let kind = kind.as_str();
                    let handled = self.event(kind, &id, get(&props, "key"), now).to_string();
                    self.out
                        .batch(|em| byo_write!(em, !ack {kind} {seq} handled={handled}));
                }
                Command::Response { kind, props, .. } => {
                    // It is gone if the app was faster to end than someone to answer.
                    if let Some(error) = get(&props, "error").filter(|e| *e != "not-found") {
                        tracing::error!("no answer to ?{}: {error}", kind.as_str());
                    }
                }
                Command::Upsert { .. }
                | Command::Patch { .. }
                | Command::Destroy { .. }
                | Command::Push { .. }
                | Command::Pop => objects.push(command),
                _ => {}
            }
        }
        self.tree.apply(&objects, str::to_owned, |_, _| ());
        let tree = &self.tree;
        self.answered.retain(|id| tree.get(id).is_some());
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mut asker = Asker::new(SharedOut::new(io::stdout()));
    let (sender, inputs) = mpsc::channel();
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read(|commands| drop(sender.send(commands)));
    });
    loop {
        let now = Instant::now();
        asker.draw(now);
        let wait = asker.ready_at().map(|at| at.saturating_duration_since(now));
        let wait = wait.filter(|w| !w.is_zero());
        match inputs.recv_timeout(wait.unwrap_or(Duration::from_secs(3600))) {
            Ok(commands) => asker.update(commands, Instant::now()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}
