//! Asks people what apps may do, and whether the rules for that should change. The orchestrator says
//! what there is to ask, with `permission-question` and `rules-question` objects, and gets the answer with `?decide`. See `PERMISSIONS.md` in the
//! folder of the orchestrator.
//!
//! Everything that is shown about an app is from the orchestrator, and its name and picture from
//! `byo-apps`, never from the app itself. `byo-devices` asks the same way for other devices, and answers for itself.
//!
//! It is also what polkit asks for passwords with, see `POLKIT.md`.

mod draw;
mod helper;
mod login;
mod polkit;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::protocol::Command;
use byo::tree::ObjectTree;
use byo::{Prop, byo_write};
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;

use draw::{Change, Question};
use login::Login;

/// Whoever is about to click on something shouldn't answer a question that they haven't seen.
const TIME_TO_READ: Duration = Duration::from_millis(800);

const OBSERVED: [&str; 4] = [PERMISSION, RULES, "application", "appearance"];

/// Whether an app may do something, and whether the rules of the orchestrator should change, see
/// `FIREWALL.md` there
const PERMISSION: &str = "permission-question";
const RULES: &str = "rules-question";

pub enum Input {
    Commands(Vec<Command>),
    Polkit(polkit::News),
    /// From the conversation with this number, about a password
    Said(u64, helper::Say),
    End,
}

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
    login: Login,
}

/// `byo-devices` asks whether other devices may use this one.
const DEVICES: &str = "devices:question";

/// The number in an ID of the orchestrator or `byo-devices`, or nothing for something from others
fn number_of(id: &str) -> Option<u64> {
    if let Some(number) = id.strip_prefix(DEVICES) {
        return number.parse().ok();
    }
    let id = id.strip_prefix("orchestrator:")?;
    let number = id.strip_prefix("question");
    number.or(id.strip_prefix(RULES))?.parse().ok()
}

/// What stands for a device
fn picture_of(kind: &str) -> &'static str {
    match kind {
        "laptop" => "sf:laptopcomputer fd:computer-laptop fd:computer",
        "phone" => "sf:iphone fd:phone fd:computer",
        "tablet" => "sf:ipad fd:input-tablet fd:computer",
        "server" => "sf:server.rack fd:network-server fd:computer",
        "tv" => "sf:tv fd:video-television fd:video-display",
        _ => "sf:desktopcomputer fd:computer",
    }
}

impl Asker {
    fn new(out: SharedOut, login: Login) -> Self {
        out.batch(|em| em.observe_many(&OBSERVED));
        Self {
            out,
            tree: ObjectTree::new(),
            shown: None,
            last: 0,
            seq: 0,
            answered: BTreeSet::new(),
            login,
        }
    }

    /// Those that nobody has answered yet, the oldest first. Those about rules come after all others.
    fn questions(&self) -> Vec<&Object> {
        let all = [PERMISSION, RULES].into_iter().enumerate();
        let all = all.flat_map(|(i, kind)| {
            let its = self.tree.objects_of_type(kind).into_iter();
            its.filter_map(move |q| {
                // Only the orchestrator knows about rules.
                let is_wrong = kind == RULES && q.id.starts_with(DEVICES);
                Some(((i, number_of(&q.id).filter(|_| !is_wrong)?), q))
            })
        });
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
        let is_device = of.id.starts_with(DEVICES);
        let application = self.application(of).filter(|_| !is_device);
        let named = application
            .map(|a| text(a, "name"))
            .filter(|n| !n.is_empty());
        let program = text(of, "program");
        // Of a program that isn't installed as an app, only the file is known.
        let file = program.rsplit('/').next().filter(|f| !f.is_empty());
        let name = match is_device {
            true => text(of, "name"),
            false => named.or(file).unwrap_or_else(|| text(of, "app")),
        };
        let picture = application.map(|a| text(a, "icon"));
        let change = (of.kind.as_type() == Some(RULES)).then(|| {
            let lines = |name| text(of, name).lines().collect();
            Change {
                added: lines("added"),
                removed: lines("removed"),
                is_moved: is(of, "moved"),
                warnings: lines("warnings"),
            }
        });
        let question = match change {
            Some(_) => "change your firewall rules",
            None => text(of, "question"),
        };
        Question {
            number: shown.number,
            name: byo_kit::out::clean(name, 200),
            picture: picture.filter(|p| !p.is_empty()),
            icon: match is_device {
                true => picture_of(text(of, "kind")),
                false => text(of, "icon"),
            },
            question,
            note: text(of, "note"),
            program,
            is_once: is(of, "once"),
            change,
            text_scale: self.text_scale(),
            is_ready: now.saturating_duration_since(shown.since) >= TIME_TO_READ,
            more,
        }
    }

    fn draw(&mut self, now: Instant) {
        let questions = self.questions().into_iter().map(|q| q.id.clone());
        let questions: Vec<String> = questions.collect();
        let more = questions.len().saturating_sub(1);
        let mut page = Page::new(());
        // The one that is there stays, so that nothing changes below the pointer.
        let is_over = |shown: &mut Shown| !questions.contains(&shown.id);
        if let Some(old) = self.shown.take_if(is_over) {
            page.remove("view", &draw::root(old.number));
        }
        // There is only one thing at a time, and someone waits for this one.
        let is_free = self.shown.is_none();
        let text_scale = self.text_scale();
        self.login.draw(is_free, text_scale, now, &mut page);
        let current = self.shown.as_ref().map(|s| s.id.clone());
        let next = current.or_else(|| questions.into_iter().next());
        let Some(id) = next.filter(|_| !self.login.is_open()) else {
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
        let shown = self.shown.as_ref().map(|s| s.since + TIME_TO_READ);
        shown.or(self.login.ready_at())
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop], now: Instant) -> bool {
        let id = id.rsplit(':').next().unwrap_or(id);
        let Some((name, number)) = id.rsplit_once('-') else {
            return false;
        };
        if self.login.event(kind, name, number, props, now) {
            return true;
        }
        let key = get(props, "key");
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
        // Questions of devices are answered to themselves.
        let (to, props) = match shown.id.starts_with(DEVICES) {
            true => (&*shown.id, &props[1..]),
            false => ("orchestrator:session", &props[..]),
        };
        self.out
            .batch(|em| em.request("decide", self.seq, to, props));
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
                    let handled = self.event(kind, &id, &props, now).to_string();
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
    let (sender, inputs) = mpsc::channel();
    let mut asker = Asker::new(
        SharedOut::new(io::stdout()),
        Login::with_helper(sender.clone()),
    );
    if cfg!(target_os = "linux") {
        keep_memory_private();
        let sender = sender.clone();
        polkit::start(move |news| drop(sender.send(Input::Polkit(news))));
    }
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        drop(sender.send(Input::End));
    });
    loop {
        let now = Instant::now();
        asker.draw(now);
        let wait = asker.ready_at().map(|at| at.saturating_duration_since(now));
        let wait = wait.filter(|w| !w.is_zero());
        match inputs.recv_timeout(wait.unwrap_or(Duration::from_secs(3600))) {
            Ok(Input::Commands(commands)) => asker.update(commands, Instant::now()),
            Ok(Input::Polkit(news)) => asker.login.news(news),
            Ok(Input::Said(run, say)) => asker.login.said(run, say),
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Passwords are in it for a moment. If this crashes, nothing of its memory is written to a file, and other programs of the
/// same person can't look into it.
fn keep_memory_private() {
    #[cfg(target_os = "linux")]
    // SAFETY: it only sets a flag of this process.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0 as libc::c_ulong) } != 0 {
        tracing::warn!("other programs can look into the memory of this one");
    }
}
