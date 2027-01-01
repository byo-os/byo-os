//! Wakes apps now and then while nobody uses them, one after the other. `byo-apps` starts and ends them, the orchestrator has
//! them wait for everything else, and this only decides when. What they want to tell people is shown from here, as they have
//! ended by then. See `BACKGROUND.md`.

mod when;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use byo::pipes::Io;
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::objects::{Object, is, local, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::plain;
use byo_kit::props::{get, has};
use jiff::Timestamp;

use when::{Now, Past};

const OBSERVED: [&str; 5] = [
    "application",
    "battery",
    "power-profile",
    "network",
    NOTIFICATION,
];

/// A `notification` of an app that ends before anyone could have read it
const NOTIFICATION: &str = "background-notification";

/// Nothing is done that soon after everything has started, as people wait for other things then. In seconds
const QUIET: i64 = 90;
/// Between one app and the next
const PAUSE: i64 = 5;
/// How long an app has. `byo-apps` ends it then.
const TIME: i64 = 120;
/// What was asked and isn't answered after this, in seconds, never will be.
const PATIENCE: i64 = 60 * 60;
/// The clock can be changed, and the computer can sleep.
const LONGEST: i64 = 60;
/// Of one app that are shown at the same time
const MOST_NOTES: usize = 5;

/// A notification that is shown for an app
struct Note {
    /// The object of the app
    app: String,
    /// What to open if someone chooses it
    url: String,
}

struct Background {
    out: SharedOut,
    tree: ObjectTree,
    past: BTreeMap<String, Past>,
    file: Option<PathBuf>,
    is_on: bool,
    without: BTreeSet<String>,
    /// The app that is awake, the number of the question, and since when
    awake: Option<(String, u64, i64)>,
    next: u64,
    /// Before this, nothing is done.
    rest: i64,
    notes: HashMap<String, Note>,
}

/// A line for each app: its name, and the three numbers
fn read(content: &str) -> BTreeMap<String, Past> {
    let lines = content.lines().filter_map(|line| {
        let mut words = line.split(' ');
        let app = words.next()?.to_owned();
        let past = Past {
            used: words.next()?.parse().ok()?,
            woken: words.next()?.parse().ok()?,
            failed: words.next()?.parse().ok()?,
        };
        Some((app, past))
    });
    lines.collect()
}

fn write(past: &BTreeMap<String, Past>) -> String {
    let line = |(app, p): (&String, &Past)| format!("{app} {} {} {}\n", p.used, p.woken, p.failed);
    past.iter().map(line).collect()
}

impl Background {
    fn new(out: SharedOut, file: Option<PathBuf>, now: i64) -> Self {
        let past = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
        out.batch(|em| {
            em.observe_many(&OBSERVED)?;
            for (id, default) in [("enabled", "true"), ("without", "")] {
                let props = [
                    val("domain", "background"),
                    val("key", id),
                    val("default", default),
                ];
                em.upsert("setting", id, &props)?;
            }
            Ok(())
        });
        Self {
            out,
            tree: ObjectTree::new(),
            past: read(&past.unwrap_or_default()),
            file,
            is_on: true,
            without: BTreeSet::new(),
            awake: None,
            next: 0,
            rest: now + QUIET,
            notes: HashMap::new(),
        }
    }

    fn commands(&mut self, commands: Vec<Command>, now: i64) {
        self.tree.apply(&commands, str::to_owned, |_, _| ());
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let handled = self.event(kind.as_str(), local(&id), &props).to_string();
                    let answer = [val("handled", handled)];
                    self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "wake" => self.is_over(seq, &props, now),
                Command::Request { kind, seq, .. } => {
                    let answer = [val("error", "unhandled")];
                    self.out
                        .batch(|em| em.response(kind.as_str(), seq, &answer));
                }
                Command::Upsert { kind, id, .. } if kind == NOTIFICATION => self.show(&id),
                _ => {}
            }
        }
    }

    /// Returns whether it was for us.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        match (kind, id) {
            ("change", "enabled") => self.is_on = value != "false",
            ("change", "without") => {
                let apps = value.lines().filter(|l| !l.is_empty());
                self.without = match has(props, "unset") {
                    true => BTreeSet::new(),
                    false => apps.map(str::to_owned).collect(),
                };
            }
            ("activate" | "close", id) => {
                let Some(note) = self.notes.remove(id) else {
                    return false;
                };
                self.out.batch(|em| em.destroy("notification", id));
                if kind == "activate" {
                    let mut asked = byo_kit::opening::asked_by(props);
                    asked.extend((!note.url.is_empty()).then(|| val("url", note.url)));
                    self.next += 1;
                    let seq = self.next;
                    self.out
                        .batch(|em| em.request("launch", seq, &note.app, &asked));
                }
            }
            _ => return false,
        }
        true
    }

    // -- Notifications ------------------------------------------------------------------------

    /// Show what an app wants to tell people, if it is the one that is awake.
    fn show(&mut self, id: &str) {
        let Some((name, ..)) = &self.awake else {
            return;
        };
        let client = byo_kit::objects::owner(id);
        let rest = client
            .strip_prefix("app-")
            .and_then(|c| c.strip_prefix(&**name));
        let is_its = rest.is_some_and(|r| {
            r.is_empty() || r.starts_with('-') && r[1..].bytes().all(|b| b.is_ascii_digit())
        });
        let (Some(app), Some(note)) = (self.app(name), self.tree.get(&id.to_owned())) else {
            return;
        };
        // The same one again replaces the old one.
        let shown = format!("{name}-{}", local(id));
        let of_app = self.notes.values().filter(|n| n.app == app.id).count();
        if !is_its || of_app >= MOST_NOTES && !self.notes.contains_key(&shown) {
            return;
        }
        let props = [
            val("app", text(app, "name")),
            val("app-id", text(app, "app-id")),
            val("icon", text(app, "icon")),
            val("summary", plain::line(text(note, "summary"), 200)),
            val("body", plain::lines(text(note, "body"), 1000)),
            flag("default"),
        ];
        self.out
            .batch(|em| em.upsert("notification", &shown, &props));
        let note = Note {
            app: app.id.clone(),
            url: text(note, "url").to_owned(),
        };
        self.notes.insert(shown, note);
    }

    // -- Waking them --------------------------------------------------------------------------

    fn app(&self, name: &str) -> Option<&Object> {
        let mut all = self.tree.objects_of_type("application").into_iter();
        all.find(|a| local(&a.id) == name)
    }

    fn is_over(&mut self, seq: u64, props: &[Prop], now: i64) {
        let Some((app, ..)) = self.awake.take_if(|(_, asked, _)| *asked == seq) else {
            return;
        };
        self.rest = now + PAUSE;
        let past = self.past.entry(app.clone()).or_default();
        past.woken = now;
        match get(props, "error") {
            // Then it does the same by itself.
            None | Some("opened" | "running") => past.failed = 0,
            Some(error) => {
                past.failed = past.failed.saturating_add(1);
                tracing::warn!("{app} didn't finish in the background: {error}");
            }
        }
        self.store();
    }

    fn store(&self) {
        let Some(file) = &self.file else { return };
        if let Err(e) = byo_kit::files::store(file, write(&self.past)) {
            tracing::warn!("can't remember which apps were used: {e}");
        }
    }

    /// Note who uses what. That isn't written for each minute.
    fn notice(&mut self, now: i64) {
        let all = self.tree.objects_of_type("application").into_iter();
        let used = all.filter(|a| is(a, "running") && is(a, "background"));
        let used: Vec<String> = used.map(|a| local(&a.id).to_owned()).collect();
        let mut is_new = false;
        for app in used {
            let past = self.past.entry(app).or_default();
            is_new |= now - past.used >= 10 * 60;
            if now - past.used >= 10 * 60 || past.used > now {
                past.used = now;
            }
            // An app that runs gets its news by itself.
            past.woken = now;
            past.failed = 0;
        }
        if is_new {
            self.store();
        }
    }

    /// Do what it is time for. Returns when to look again at the latest.
    fn tick(&mut self, now: i64) -> i64 {
        self.notice(now);
        let latest = now + LONGEST;
        self.awake
            .take_if(|(.., since)| now - *since > PATIENCE || *since > now + LONGEST);
        // The clock may have been wrong.
        self.rest = self.rest.min(now + QUIET);
        if !self.is_on || self.awake.is_some() {
            return latest;
        }
        let state = Now::of(&self.tree);
        if state.is_sparing {
            return latest;
        }
        let apps = self.tree.objects_of_type("application").into_iter();
        let due = apps.filter_map(|app| {
            let name = local(&app.id);
            let every = when::every(app).filter(|_| !self.without.contains(name))?;
            let past = self.past.get(name).copied()?;
            Some((when::due(every, past, state, now)?, app.id.clone()))
        });
        // Who has waited the longest comes first.
        let Some((at, app)) = due.min() else {
            return latest;
        };
        let at = at.max(self.rest);
        if at > now {
            return at.min(latest);
        }
        self.next += 1;
        let (seq, props) = (self.next, [val("seconds", TIME.to_string())]);
        self.out.batch(|em| em.request("wake", seq, &app, &props));
        self.awake = Some((local(&app).to_owned(), seq, now));
        latest
    }
}

enum Input {
    Commands(Vec<Command>),
    End,
}

fn now() -> i64 {
    Timestamp::now().as_second()
}

/// Until the input ends
pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let file = byo_kit::folders::state().join("byo-os/background");
    let mut background = Background::new(SharedOut::new(io.output), Some(file), now());
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)));
        });
        let _ = sender.send(Input::End);
    });
    loop {
        let time = now();
        let wait = (background.tick(time) - time).clamp(1, LONGEST);
        match inputs.recv_timeout(Duration::from_secs(wait as u64)) {
            Ok(Input::Commands(commands)) => background.commands(commands, now()),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return 0,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests;
