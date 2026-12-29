//! What people decide about apps: whether one may see the screen, read calendars and so on.
//!
//! The rules in `firewall.rs` are for programs that whoever has set up the computer knows. An app
//! that they don't say anything about can still get to some things, if the person in front of it
//! wants that. This knows what those things are, what was decided, and what still has to be asked.
//! The router does the rest: it holds back what an app wants until there is an answer. See
//! `PERMISSIONS.md`.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use byo::protocol::{Command, Prop};

use crate::firewall::{Action, Rule};
use crate::process::ProcessId;

/// The process that asks people. Nobody is asked without it, and only the rules count.
pub const ASKER: &str = "permissions";

/// The type of the objects that it shows.
pub const QUESTION: &str = "permission-question";

/// The name for whether an app is in its sandbox at all, among its permissions
pub const SANDBOX: &str = "sandbox";

/// How much of an app can wait for an answer
const MOST_WAITING: usize = 32;

/// How often it is written down that something was used
const USED_EVERY: i64 = 60;
const SAVE_EVERY: Duration = Duration::from_secs(20);

/// What names of processes begin with that are only for our own apps
const OURS: &str = "app-byo-";

/// An app as the orchestrator knows it, whatever it says about itself
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct App {
    /// The name of its process, without a number: `app-` and the ID of its `application`
    pub id: String,
    /// Where the program is. What was allowed isn't for another one by the same name.
    pub program: String,
    /// It came with the system, so nobody has to be asked.
    pub is_ours: bool,
}

/// What the names of processes begin with that stand for apps of other computers, see `REMOTE.md`
pub const REMOTE: &str = "app-remote_";

impl App {
    /// `name` is what whoever starts it says it is.
    pub fn new(name: &str, program: Option<&Path>) -> Self {
        // One of ours only passes on what apps of other computers say.
        let is_ours = !name.starts_with(REMOTE) && program.is_some_and(is_ours);
        // Rules in `system.toml` are for these names, and anyone can write a file that says that
        // some program is called like that.
        let id = match name.strip_prefix(OURS) {
            Some(rest) if !is_ours => format!("app-other-byo-{rest}"),
            _ => name.to_owned(),
        };
        let program = program.map(|p| p.to_string_lossy().into_owned());
        Self {
            id,
            program: program.unwrap_or_default(),
            is_ours,
        }
    }

    /// It is on another computer. A click there doesn't mean that it may read what was copied here.
    pub fn is_remote(&self) -> bool {
        self.id.starts_with(REMOTE)
    }
}

/// Where a program is that is started with this word
pub fn find_program(word: &str) -> Option<PathBuf> {
    if word.contains('/') {
        return Some(PathBuf::from(word)).filter(|p| p.is_absolute() && p.is_file());
    }
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(word))
        .find(|p| is_program(p))
}

#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(path: &Path) -> bool {
    path.is_file()
}

/// Whether a program is one of ours: it is called like that, and where the orchestrator is, or
/// where only the owner of the computer can put something.
fn is_ours(program: &Path) -> bool {
    static OWN: OnceLock<Option<PathBuf>> = OnceLock::new();
    let folder_of = |path: &Path| path.parent()?.canonicalize().ok();
    let own = OWN.get_or_init(|| folder_of(&std::env::current_exe().ok()?));
    let name = program.file_name().and_then(|n| n.to_str());
    // This one only runs those of others.
    let is_named = name.is_some_and(|n| n.starts_with("byo-") && n != "byo-attach");
    let Some(folder) = folder_of(program).filter(|_| is_named) else {
        return false;
    };
    own.as_ref() == Some(&folder) || (is_of_root(&folder) && is_of_root(program))
}

#[cfg(unix)]
fn is_of_root(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).is_ok_and(|m| m.uid() == 0 && m.mode() & 0o022 == 0)
}

#[cfg(not(unix))]
fn is_of_root(_path: &Path) -> bool {
    false
}

/// `[permission.name]` in the configuration
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct Permission {
    /// What it is called in the settings
    label: String,
    /// What there is to know about it
    note: String,
    /// What an app would like to do, after "would like to"
    question: String,
    icon: String,
    /// Like rules, but without `allow`
    covers: Vec<String>,
    /// It has to be asked again each time that the app starts.
    once: bool,
    /// Nobody is asked if someone has just clicked on something in the app, or pressed a key for
    /// something there.
    by_hand: bool,
    /// It is about what is outside of its sandbox, so it is only for apps that have one.
    sandbox: bool,
}

#[derive(Debug, Clone)]
pub struct Kind {
    pub name: String,
    covers: Vec<Rule>,
    pub is_once: bool,
    pub is_by_hand: bool,
    pub is_sandbox: bool,
    label: String,
    note: String,
    question: String,
    icon: String,
}

impl Kind {
    pub fn new(
        name: &str,
        from: &Permission,
        sets: &BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let wrong = |why: &str| format!("permission '{name}': {why}");
        let is_fine = |c: char| c.is_ascii_lowercase() || c == '-';
        if !name.chars().all(is_fine) || matches!(name, "" | SANDBOX) {
            return Err(wrong("it can't have that name"));
        }
        if from.covers.is_empty() != from.sandbox {
            return Err(wrong("it has to cover something, or be about the sandbox"));
        }
        let covers = from.covers.iter().map(|c| Rule::covering(c, sets));
        Ok(Self {
            name: name.to_owned(),
            covers: covers.collect::<Result<_, _>>().map_err(|e| wrong(&e))?,
            is_once: from.once,
            is_by_hand: from.by_hand,
            is_sandbox: from.sandbox,
            label: from.label.clone(),
            note: from.note.clone(),
            question: from.question.clone(),
            icon: from.icon.clone(),
        })
    }

    pub fn covers(&self, action: Action, what: &str, part: &str, of: &str) -> bool {
        let mut covers = self.covers.iter();
        covers.any(|rule| rule.fits(action, what, part, of))
    }
}

/// What is known about an app, as it is in the file
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Known {
    program: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    ours: bool,
    /// Whether someone wants it to be in its sandbox. It is without this.
    #[serde(skip_serializing_if = "Option::is_none")]
    sandbox: Option<bool>,
    permission: BTreeMap<String, Answer>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Answer {
    /// Nobody has said anything without this.
    #[serde(skip_serializing_if = "Option::is_none")]
    allowed: Option<bool>,
    /// The rules allow it, so nobody was asked.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    given: bool,
    /// When it was used last, in seconds since 1970
    #[serde(skip_serializing_if = "Option::is_none")]
    used: Option<i64>,
}

/// Something that an app wants, and nobody has answered yet
#[derive(Debug)]
struct Question {
    app: App,
    permission: String,
    /// Those of its processes that want it
    of: Vec<ProcessId>,
    waiting: Vec<(ProcessId, Command)>,
}

/// What holds for one process, and which app that is
#[derive(Debug)]
struct Brief {
    app: String,
    is_allowed: bool,
}

/// A question that was answered
#[derive(Debug, Default)]
pub struct Answered {
    pub app: String,
    pub permission: String,
    /// What was held back
    pub waiting: Vec<(ProcessId, Command)>,
}

#[derive(Default)]
pub struct Permissions {
    kinds: Vec<Kind>,
    known: BTreeMap<String, Known>,
    file: Option<PathBuf>,
    is_dirty: bool,
    saved_at: Option<Instant>,
    /// What holds until a process ends
    brief: HashMap<(ProcessId, String), Brief>,
    questions: BTreeMap<u64, Question>,
    next: u64,
    /// What the sandboxes of apps are like that were started: a state, and what is missing
    sandboxes: HashMap<String, (&'static str, String)>,
    /// Objects that the orchestrator has to make
    pub news: Vec<Command>,
}

pub fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |s| s.as_secs() as i64)
}

fn upsert(kind: &str, id: String, props: Vec<Prop>) -> Command {
    Command::Upsert {
        kind: kind.to_owned().into(),
        id: id.into(),
        props,
    }
}

fn destroy(kind: &str, id: String) -> Command {
    Command::Destroy {
        kind: kind.to_owned().into(),
        id: id.into(),
    }
}

fn val(key: &'static str, value: &str) -> Prop {
    Prop::val(key, value.to_owned())
}

impl Permissions {
    /// Where answers are kept
    pub fn default_file() -> Option<PathBuf> {
        Some(crate::sandbox::data_folder()?.join("byo-os/permissions.toml"))
    }

    /// Know what was decided before, and keep what will be.
    pub fn open(&mut self, file: PathBuf) {
        match std::fs::read_to_string(&file) {
            Ok(content) => match toml::from_str(&content) {
                Ok(known) => self.known = known,
                Err(e) => {
                    // Everyone is asked again, which is better than to allow something by mistake.
                    let old = file.with_extension("toml.broken");
                    tracing::error!("can't read what was allowed, see {}: {e}", old.display());
                    let _ = std::fs::rename(&file, old);
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => tracing::error!("can't read {}: {e}", file.display()),
        }
        self.file = Some(file);
        self.tell_all();
    }

    pub fn set_kinds(&mut self, kinds: Vec<Kind>) {
        self.kinds = kinds;
        for (i, kind) in self.kinds.iter().enumerate() {
            let mut props = vec![
                val("label", &kind.label),
                val("note", &kind.note),
                val("icon", &kind.icon),
                Prop::val("order", i.to_string()),
            ];
            props.extend(kind.is_sandbox.then(|| Prop::flag("sandbox")));
            props.extend(kind.is_once.then(|| Prop::flag("once")));
            let id = format!("permission-{}", kind.name);
            self.news.push(upsert("permission", id, props));
        }
        self.tell_all();
    }

    fn tell_all(&mut self) {
        let all = self.known.iter();
        let all =
            all.flat_map(|(app, k)| k.permission.keys().map(move |p| (app.clone(), p.clone())));
        for (app, permission) in all.collect::<Vec<_>>() {
            self.tell(&app, &permission);
        }
        for app in self.known.keys().cloned().collect::<Vec<_>>() {
            self.tell_sandbox(&app);
        }
    }

    /// Make the object for the sandbox of an app, if it has one.
    fn tell_sandbox(&mut self, app: &str) {
        let is_outside = |name: &String| self.kind(name).is_some_and(|k| k.is_sandbox);
        let known = self.known.get(app);
        let Some(known) = known.filter(|k| k.permission.keys().any(is_outside)) else {
            return;
        };
        let wanted = known.sandbox.unwrap_or(true);
        let mut props = vec![
            val("app", app),
            val("program", &known.program),
            val("wanted", if wanted { "true" } else { "false" }),
        ];
        // It isn't known before it has started once.
        if let Some((state, lacks)) = self.sandboxes.get(app) {
            props.extend([val("state", state), val("lacks", lacks)]);
        }
        props.extend(known.ours.then(|| Prop::flag("ours")));
        self.news
            .push(upsert("app-sandbox", format!("sandbox-{app}"), props));
    }

    /// Make the object for what is known about an app and a permission.
    fn tell(&mut self, app: &str, permission: &str) {
        let Some(kind) = self.kind(permission) else {
            return;
        };
        let id = format!("choice-{app}-{permission}");
        let known = self.known.get(app);
        let Some((known, answer)) = known.and_then(|k| Some((k, k.permission.get(permission)?)))
        else {
            self.news.push(destroy("permission-choice", id));
            return;
        };
        let allowed = match answer.allowed {
            Some(true) if kind.is_once => "ask",
            Some(true) => "true",
            Some(false) => "false",
            None if kind.is_sandbox => "false",
            None if answer.given => "true",
            None => "ask",
        };
        let mut props = vec![
            val("app", app),
            val("permission", permission),
            val("program", &known.program),
            val("allowed", allowed),
        ];
        props.extend(known.ours.then(|| Prop::flag("ours")));
        props.extend(answer.used.map(|at| Prop::val("used", at.to_string())));
        self.news.push(upsert("permission-choice", id, props));
    }

    pub fn kind(&self, name: &str) -> Option<&Kind> {
        self.kinds.iter().find(|k| k.name == name)
    }

    /// The permission that something is about, if any
    pub fn covering(&self, action: Action, what: &str, part: &str, of: &str) -> Option<&Kind> {
        let mut kinds = self.kinds.iter();
        kinds.find(|k| k.covers(action, what, part, of))
    }

    /// What someone has said about an app
    pub fn choice(&self, app: &App, process: ProcessId, kind: &Kind) -> Option<bool> {
        let known = self.known.get(&app.id);
        let answer = known.and_then(|k| k.permission.get(&kind.name)?.allowed);
        if answer == Some(false) {
            return answer;
        }
        let brief = self.brief.get(&(process, kind.name.clone()));
        let is_same = known.is_some_and(|k| k.program == app.program) && !app.program.is_empty();
        brief
            .map(|b| b.is_allowed)
            .or_else(|| answer.filter(|_| is_same && !kind.is_once))
    }

    /// Whether an app may have something that is outside of its sandbox
    pub fn has_outside(&self, app: &App, permission: &str) -> bool {
        // Nothing of this is only for one process.
        let nobody = ProcessId(u32::MAX);
        let kind = self.kind(permission).filter(|k| k.is_sandbox);
        kind.is_some_and(|k| self.choice(app, nobody, k) == Some(true))
    }

    /// Whether an app should be in its sandbox
    pub fn wants_sandbox(&self, app: &App) -> bool {
        let known = self.known.get(&app.id);
        // Another program by the same name gets it back.
        let known = known.filter(|k| k.program == app.program);
        known.and_then(|k| k.sandbox).unwrap_or(true)
    }

    /// What is known about an app. If it is another program now, what was allowed is over.
    fn entry(&mut self, app: &App) -> &mut Known {
        let known = self.known.entry(app.id.clone()).or_default();
        if known.program != app.program {
            if !known.program.is_empty() {
                tracing::info!("'{}' is another program now: {}", app.id, app.program);
            }
            for answer in known.permission.values_mut() {
                answer.allowed = answer.allowed.filter(|allowed| !allowed);
                answer.given = false;
            }
            known.sandbox = None;
            known.program.clone_from(&app.program);
        }
        known.ours = app.is_ours;
        known
    }

    /// Show in the settings that an app has a sandbox, which is `on`, `partly`, `none` or `off`, and
    /// what it doesn't hold.
    pub fn has_sandbox(&mut self, app: &App, state: &'static str, lacks: String) {
        self.sandboxes.insert(app.id.clone(), (state, lacks));
        let kinds = self.kinds.iter().filter(|k| k.is_sandbox);
        let kinds: Vec<_> = kinds.map(|k| k.name.clone()).collect();
        let before = self.known.get(&app.id).cloned();
        let known = self.entry(app);
        for name in &kinds {
            known.permission.entry(name.clone()).or_default();
        }
        self.is_dirty |= before.as_ref() != self.known.get(&app.id);
        for name in kinds {
            self.tell(&app.id, &name);
        }
        self.tell_sandbox(&app.id);
    }

    /// An app has done something that it may. `is_given` says that the rules allow it.
    pub fn used(&mut self, app: &App, permission: &str, is_given: bool) {
        let at = now();
        let known = self.known.get(&app.id).filter(|k| k.program == app.program);
        let answer = known.and_then(|k| k.permission.get(permission));
        let is_recent = |a: &Answer| {
            a.given == is_given && a.used.is_some_and(|u| (0..USED_EVERY).contains(&(at - u)))
        };
        if answer.is_some_and(is_recent) {
            return;
        }
        let answer = self.entry(app).permission.entry(permission.to_owned());
        let answer = answer.or_default();
        answer.used = Some(at);
        answer.given = is_given;
        self.is_dirty = true;
        self.tell(&app.id, permission);
    }

    /// Ask whether an app may do something, and hold back what it wants until then. Returns
    /// `false` if that isn't possible.
    pub fn ask(
        &mut self,
        app: &App,
        process: ProcessId,
        permission: &str,
        held: Option<Command>,
    ) -> bool {
        let mut open = self.questions.values_mut();
        let open = open.find(|q| q.app.id == app.id && q.permission == permission);
        if let Some(question) = open {
            if !question.of.contains(&process) {
                question.of.push(process);
            }
            if question.waiting.len() >= MOST_WAITING {
                return held.is_none();
            }
            question.waiting.extend(held.map(|c| (process, c)));
            return true;
        }
        let Some(kind) = self.kind(permission) else {
            return false;
        };
        let mut props = vec![
            val("app", &app.id),
            val("program", &app.program),
            val("permission", permission),
            val("question", &kind.question),
            val("note", &kind.note),
            val("icon", &kind.icon),
        ];
        props.extend(kind.is_once.then(|| Prop::flag("once")));
        let id = self.next;
        self.next += 1;
        tracing::info!("asking whether '{}' may have '{permission}'", app.id);
        self.news
            .push(upsert(QUESTION, format!("question{id}"), props));
        let question = Question {
            app: app.clone(),
            permission: permission.to_owned(),
            of: vec![process],
            waiting: held.map(|c| (process, c)).into_iter().collect(),
        };
        self.questions.insert(id, question);
        true
    }

    /// Someone has answered. `answer` is `allow`, `once`, `deny` or `later`.
    pub fn answer(&mut self, question: &str, answer: &str) -> Result<Answered, &'static str> {
        let (is_allowed, is_kept) = match answer {
            "allow" => (true, true),
            "once" => (true, false),
            "deny" => (false, true),
            "later" => (false, false),
            _ => return Err("invalid"),
        };
        let id = question.rsplit(':').next().unwrap_or(question);
        let id = id.strip_prefix("question").and_then(|id| id.parse().ok());
        // It may be over by now, as the app has ended, or someone else was faster.
        let question = id.and_then(|id: u64| Some((id, self.questions.remove(&id)?)));
        let (id, question) = question.ok_or("not-found")?;
        let Question {
            app,
            permission,
            of,
            waiting,
        } = question;
        self.news.push(destroy(QUESTION, format!("question{id}")));
        tracing::info!("'{}' and '{permission}': {answer}", app.id);
        let is_once = self.kind(&permission).is_some_and(|k| k.is_once);
        for process in of {
            let brief = Brief {
                app: app.id.clone(),
                is_allowed,
            };
            self.brief.insert((process, permission.clone()), brief);
        }
        let given = self.entry(&app).permission.entry(permission.clone());
        let given = given.or_default();
        given.given = false;
        if is_kept && !(is_allowed && is_once) {
            given.allowed = Some(is_allowed);
        }
        self.tell(&app.id, &permission);
        self.save();
        Ok(Answered {
            app: app.id,
            permission,
            waiting,
        })
    }

    /// Change it in the settings. `None` is to ask again.
    pub fn choose(
        &mut self,
        app: &str,
        permission: &str,
        allowed: Option<bool>,
    ) -> Result<Answered, &'static str> {
        let known = self.known.get_mut(app).ok_or("not-found")?;
        let mut answered = Answered {
            app: app.to_owned(),
            permission: permission.to_owned(),
            waiting: Vec::new(),
        };
        if permission == SANDBOX {
            known.sandbox = Some(false).filter(|_| allowed == Some(false));
            self.tell_sandbox(app);
            self.save();
            return Ok(answered);
        }
        let answer = known.permission.get_mut(permission).ok_or("not-found")?;
        answer.allowed = allowed;
        self.brief
            .retain(|(_, p), b| p != permission || b.app != app);
        let mut open = self.questions.iter();
        let open = open.find(|(_, q)| q.app.id == app && q.permission == permission);
        if let Some(id) = open.map(|(id, _)| *id)
            && let Some(question) = self.questions.remove(&id)
        {
            self.news.push(destroy(QUESTION, format!("question{id}")));
            answered.waiting = question.waiting;
        }
        tracing::info!("'{app}' and '{permission}' in the settings: {allowed:?}");
        self.tell(app, permission);
        self.save();
        Ok(answered)
    }

    /// A process has ended.
    pub fn forget(&mut self, process: ProcessId) {
        self.brief.retain(|(p, _), _| *p != process);
        let mut over = Vec::new();
        for (id, question) in &mut self.questions {
            question.of.retain(|p| *p != process);
            question.waiting.retain(|(p, _)| *p != process);
            if question.of.is_empty() {
                over.push(*id);
            }
        }
        for id in over {
            self.questions.remove(&id);
            self.news.push(destroy(QUESTION, format!("question{id}")));
        }
    }

    /// Write down when things were used, from time to time.
    pub fn save_if_due(&mut self, now: Instant) {
        let is_due = |at: Instant| now.saturating_duration_since(at) >= SAVE_EVERY;
        if self.is_dirty && self.saved_at.is_none_or(is_due) {
            self.save();
            self.saved_at = Some(now);
        }
    }

    pub fn save(&mut self) {
        self.is_dirty = false;
        let Some(file) = &self.file else {
            return;
        };
        let content = toml::to_string(&self.known).map_err(io::Error::other);
        if let Err(e) = content.and_then(|c| write(file, &c)) {
            tracing::error!("can't keep what was allowed in {}: {e}", file.display());
        }
    }
}

/// Replace the file, which only its owner may read.
pub(crate) fn write(file: &Path, content: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = file.with_extension("toml.new");
    let _ = std::fs::remove_file(&new);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(&new)?;
    out.write_all(content.as_bytes())?;
    out.sync_all()?;
    std::fs::rename(new, file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firewall::Firewall;

    fn app(id: &str, program: &str) -> App {
        App {
            id: id.into(),
            program: program.into(),
            is_ours: false,
        }
    }

    fn permissions() -> Permissions {
        let mut all = Permissions::default();
        all.set_kinds(Firewall::built_in().permissions().unwrap());
        all
    }

    fn file(name: &str) -> PathBuf {
        let name = format!("byo-permissions-{name}-{}", std::process::id());
        std::env::temp_dir().join(name).join("permissions.toml")
    }

    #[test]
    fn answers_are_kept() {
        let file = file("kept");
        let mut all = permissions();
        all.open(file.clone());
        let notes = app("app-notes", "/usr/bin/notes");
        let kind = |all: &Permissions, name| all.kind(name).unwrap().clone();
        let calendars = kind(&all, "calendars");
        assert_eq!(all.choice(&notes, ProcessId(1), &calendars), None);
        for (i, (permission, answer)) in [
            ("calendars", "allow"),
            ("contacts", "deny"),
            ("screen", "once"),
            ("clipboard", "later"),
            ("passwords", "allow"),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(all.ask(&notes, ProcessId(1), permission, None));
            all.answer(&format!("orchestrator:question{i}"), answer)
                .unwrap();
        }
        // Until it ends, and after that
        let mut later = permissions();
        later.open(file.clone());
        for (name, now, then) in [
            ("calendars", Some(true), Some(true)),
            ("contacts", Some(false), Some(false)),
            ("screen", Some(true), None),
            ("clipboard", Some(false), None),
            ("passwords", Some(true), None),
        ] {
            let kind = kind(&all, name);
            assert_eq!(all.choice(&notes, ProcessId(1), &kind), now, "{name}");
            assert_eq!(later.choice(&notes, ProcessId(2), &kind), then, "{name}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn another_program_by_the_same_name_gets_nothing() {
        let mut all = permissions();
        let notes = app("app-notes", "/usr/bin/notes");
        let other = app("app-notes", "/home/a/.local/bin/notes");
        for (i, (name, answer)) in [("calendars", "allow"), ("contacts", "deny")]
            .into_iter()
            .enumerate()
        {
            all.ask(&notes, ProcessId(1), name, None);
            all.answer(&format!("question{i}"), answer).unwrap();
        }
        all.has_sandbox(&notes, "on", String::new());
        all.choose("app-notes", "network", Some(true)).unwrap();
        all.choose("app-notes", SANDBOX, Some(false)).unwrap();
        assert!(all.has_outside(&notes, "network") && !all.wants_sandbox(&notes));
        assert!(!all.has_outside(&other, "network") && all.wants_sandbox(&other));
        let of = |name: &str| {
            let kind = all.kind(name).unwrap();
            all.choice(&other, ProcessId(2), kind)
        };
        assert_eq!((of("calendars"), of("contacts")), (None, Some(false)));
        // It isn't allowed again if the first one is back.
        all.used(&other, "screen", false);
        let kind = all.kind("calendars").unwrap();
        assert_eq!(all.choice(&notes, ProcessId(3), kind), None);
    }

    #[test]
    fn broken_files_allow_nothing() {
        let file = file("broken");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "[app-notes.permission.calendars]\nallowed = maybe").unwrap();
        let mut all = permissions();
        all.open(file.clone());
        assert!(all.known.is_empty() && !file.exists());
        assert!(file.with_extension("toml.broken").exists());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn questions_end_with_the_app() {
        let mut all = permissions();
        let notes = app("app-notes", "/usr/bin/notes");
        all.ask(&notes, ProcessId(1), "calendars", None);
        all.ask(&notes, ProcessId(2), "calendars", None);
        assert_eq!(all.questions.len(), 1);
        all.forget(ProcessId(1));
        assert_eq!(all.questions.len(), 1);
        all.forget(ProcessId(2));
        assert_eq!(all.answer("question0", "allow").unwrap_err(), "not-found");
        assert!(all.known.is_empty());
        // It can't have us keep as much as it wants to.
        let held = || {
            Some(Command::Destroy {
                kind: "a".into(),
                id: "b".into(),
            })
        };
        let could = |_| all.ask(&notes, ProcessId(3), "calendars", held());
        assert_eq!((0..100).map(could).filter(|c| *c).count(), MOST_WAITING);
    }

    #[test]
    fn names_of_ours() {
        let evil = App::new("app-byo-keyring", Some(Path::new("/tmp/byo-keyring")));
        assert_eq!(evil.id, "app-other-byo-keyring");
        assert!(!evil.is_ours);
        assert_eq!(
            App::new("app-byo-keyring", None).id,
            "app-other-byo-keyring"
        );
        let own = std::env::current_exe().unwrap();
        let own = own.with_file_name("byo-keyring");
        let own = App::new("app-byo-keyring", Some(&own));
        assert!(own.is_ours && own.id == "app-byo-keyring");
        // It isn't enough to be there.
        let other = std::env::current_exe().unwrap().with_file_name("keyring");
        assert!(!App::new("app-byo-keyring", Some(&other)).is_ours);
    }

    #[test]
    fn mistakes() {
        let sets = BTreeMap::new();
        let new = |name: &str, text: &str| {
            let permission: Permission = toml::from_str(text).unwrap();
            Kind::new(name, &permission, &sets)
        };
        assert!(new("a", "covers = ['observe x']").is_ok());
        assert!(new("a", "covers = ['dance x']").is_err());
        assert!(new("a", "").is_err());
        assert!(new("sandbox", "covers = ['observe x']").is_err());
        assert!(new("a b", "covers = ['observe x']").is_err());
    }
}
