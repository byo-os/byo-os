//! Shows who may do what, and changes the rules that people have added, see `RULES.md`. It has two parts: the network, which
//! is in `network.rs`, and our protocol, which all else here is about.
//!
//! The orchestrator has the rules. This can only ask it to have others, and someone has to agree to that in
//! a question of `byo-permissions`, which this can neither see nor answer.

mod draft;
mod draw;
mod fields;
mod model;
mod network;
mod network_draw;
mod words;

use std::collections::HashMap;
use std::io;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::find::simplify;
use byo_kit::objects::Object;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::{help, routes};
use byo_kit::{tr, tr_later, tr_now, trc};
use byo_network_firewall::KIND;
use byo_orchestrator::firewall::Firewall;
use byo_orchestrator::journal::{Entries, Entry};
use byo_orchestrator::people::{self, Own};
use byo_orchestrator::report::Report;

use draft::Draft;
use fields::{Fields, Form};
use model::{Group, Names, Program};
use network::Network;

const NAME: &str = tr_later!("Firewall");
const APP: &str = "org.byo.Rules";

/// Who has the rules
const SESSION: &str = "orchestrator:session";

/// How many entries of the activity are kept
const MOST: usize = 1000;

/// What can be shown at the right
#[derive(Debug, Clone, PartialEq)]
enum Place {
    Activity,
    Test,
    Program(String),
    Profile(String),
    /// What others may connect to on this computer
    Incoming,
    /// What programs have connected to
    Connections,
    /// What programs may connect to
    AppRules,
}

impl Place {
    /// Whether it is about the network, and not about our protocol
    fn is_network(&self) -> bool {
        matches!(self, Self::Incoming | Self::Connections | Self::AppRules)
    }
}

/// A row of the sidebar
#[derive(Debug, Clone, PartialEq)]
enum Row {
    Heading(&'static str),
    Place(Place),
}

/// What was asked for
#[derive(Debug, Clone, Copy, PartialEq)]
enum Asked {
    Rules,
    Change,
    Refused,
    Try,
    /// What `byo-network-firewall` knows, and something that it should do
    Network,
    NetworkChange,
}

/// The answer to a test
struct Outcome {
    title: &'static str,
    color: &'static str,
    text: String,
}

#[derive(Default)]
struct Trial {
    /// The key of a program
    program: String,
    fields: Fields,
    outcome: Option<Outcome>,
}

struct App {
    out: SharedOut,
    is_open: bool,
    /// Who opens pages of help
    opener: Option<String>,
    width: f64,
    /// Those of type `process`, `application` and `network-firewall`
    objects: ObjectTree,
    report: Option<Report>,
    /// What checks rules while someone writes them
    firewall: Firewall,
    programs: Vec<Program>,
    names: Names,
    draft: Draft,
    /// What was changed but not applied before a crash
    restored: Option<Vec<Own>>,
    has_state: bool,
    /// Something that couldn't be done, and why
    trouble: Option<(String, String)>,
    place: Place,
    rows: Vec<Row>,
    /// What is searched for in the sidebar, and at the right
    filter: String,
    query: String,
    is_in_content: bool,
    /// For the IDs of what is at the right, so that another page begins at its top
    page: u64,
    /// The oldest first
    entries: Vec<Entry>,
    /// Which of them are in the list
    shown: Vec<usize>,
    selected: Option<Entry>,
    has_allowed: bool,
    last: u64,
    /// The request that waits for more activity, and whether it is for what was allowed, too
    watching: Option<(u64, bool)>,
    range: (usize, usize),
    form: Option<Form>,
    trial: Trial,
    /// The rule whose menu is open
    menu_for: Option<usize>,
    asked: HashMap<u64, Asked>,
    /// Something has changed since the rules were asked for.
    is_old: bool,
    next: u64,
    /// Close the window as soon as the changes are applied.
    closes: bool,
    network: Network,
    parts: draw::Places,
}

/// Whether two entries are about the same
fn is_same(a: &Entry, b: &Entry) -> bool {
    let key = |e: &Entry| (e.allowed, e.log_only);
    key(a) == key(b)
        && a.process == b.process
        && a.action == b.action
        && a.what == b.what
        && a.part == b.part
        && a.of == b.of
}

impl App {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe_many(&["process", "application", help::OPENER, KIND])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        byo_kit::formats::observe(&out);
        let mut trial = Trial::default();
        trial.fields.action = "observe".to_owned();
        Self {
            out,
            is_open: false,
            opener: None,
            width: 0.0,
            objects: ObjectTree::new(),
            report: None,
            firewall: Firewall::built_in(),
            programs: Vec::new(),
            names: Names::default(),
            draft: Draft::default(),
            restored: None,
            has_state: false,
            trouble: None,
            place: Place::Activity,
            rows: Vec::new(),
            filter: String::new(),
            query: String::new(),
            is_in_content: false,
            page: 0,
            entries: Vec::new(),
            shown: Vec::new(),
            selected: None,
            has_allowed: false,
            last: 0,
            watching: None,
            range: (0, 0),
            form: None,
            trial,
            menu_for: None,
            asked: HashMap::new(),
            is_old: false,
            next: 0,
            closes: false,
            network: Network::default(),
            parts: draw::Places::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.ask_rules();
        self.refresh();
    }

    fn close(&mut self) {
        self.close_sheet();
        self.is_open = false;
        self.page(|page| {
            if self.has_state {
                page.remove("state", "draft");
            }
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    /// Work out what is shown, after something has changed, and show it.
    fn refresh(&mut self) {
        self.rows = self.find_rows();
        let query = simplify(&self.query);
        let finds = |entry: &Entry| {
            let all = format!(
                "{} {} {}",
                entry.process,
                self.title_of(&entry.process),
                draw::sentence(entry)
            );
            let all = simplify(&all);
            (self.has_allowed || !entry.allowed)
                && query.split_whitespace().all(|w| all.contains(w))
        };
        let entries = self.entries.iter().enumerate().rev();
        let shown = entries.filter(|(_, e)| finds(e)).map(|(i, _)| i).collect();
        self.shown = shown;
        self.draw();
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// What `byo-apps` knows about an app
    fn application(&self, key: &str) -> Option<&Object> {
        let id = format!("apps:{}", key.strip_prefix("app-")?);
        self.objects.get(&id)
    }

    fn program_of(&self, process: &str) -> Option<&Program> {
        self.programs.iter().find(|p| p.has(process))
    }

    /// What the program of a process is called
    fn title_of(&self, process: &str) -> String {
        let key = self.program_of(process).map_or(process, |p| &p.key);
        draw::title(self, &Place::Program(key.to_owned()))
    }

    fn is_stuck(&self, place: &Place) -> bool {
        let Place::Program(key) = place else {
            return false;
        };
        let program = self.programs.iter().find(|p| p.key == *key);
        program.is_some_and(|p| p.processes.iter().any(|n| draw::is_stuck(self, n)))
    }

    fn find_rows(&self) -> Vec<Row> {
        let words = simplify(&self.filter);
        let finds = |place: &Place| {
            let (Place::Program(name) | Place::Profile(name)) = place else {
                return words.trim().is_empty();
            };
            let all = simplify(&format!("{name} {}", draw::title(self, place)));
            words.split_whitespace().all(|w| all.contains(w))
        };
        let programs = |is_running: bool| {
            let all = self.programs.iter();
            let all = all.filter(|p| p.runs.is_running == is_running);
            let mut all: Vec<Place> = all.map(|p| Place::Program(p.key.clone())).collect();
            all.sort_by(|a, b| {
                byo_kit::find::compare_names(&draw::title(self, a), &draw::title(self, b))
            });
            all
        };
        let profiles = self.report.iter().flat_map(|r| &r.profile);
        let profiles = profiles.map(|p| Place::Profile(p.name.clone())).collect();
        let mut network = vec![Place::Incoming];
        // Not every system can tell what programs connect to.
        if self.network.apps().is_some() {
            network.extend([Place::Connections, Place::AppRules]);
        }
        let mut rows = Vec::new();
        for (heading, places) in [
            (tr!("Network"), network),
            (tr!("Desktop Protocol"), vec![Place::Activity, Place::Test]),
            // Translators: A heading above the programs that are running
            (trc!("programs", "Running"), programs(true)),
            (tr!("Not Running"), programs(false)),
            (tr!("Profiles"), profiles),
        ] {
            let mut places = places.into_iter().filter(|p| finds(p)).peekable();
            if places.peek().is_some() {
                rows.push(Row::Heading(heading));
            }
            rows.extend(places.map(Row::Place));
        }
        rows
    }

    /// The rules that are shown
    fn groups(&self) -> Vec<Group> {
        let Some(report) = &self.report else {
            return Vec::new();
        };
        let owns = self.draft.rules();
        match &self.place {
            Place::Profile(name) => model::rules_in(report, owns, name),
            Place::Program(key) => {
                let program = self.programs.iter().find(|p| p.key == *key);
                program.map_or(Vec::new(), |p| model::rules_of(report, owns, p))
            }
            _ => Vec::new(),
        }
    }

    // What the orchestrator does

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) -> u64 {
        self.next += 1;
        let seq = self.next;
        self.asked.insert(seq, asked);
        self.out.batch(|em| em.request(kind, seq, SESSION, props));
        seq
    }

    /// Show a page of help. Returns whether that was wanted.
    fn open_help(&mut self, props: &[Prop]) -> bool {
        let Some((opener, wish)) = self.opener.clone().zip(help::wanted(props)) else {
            return false;
        };
        self.next += 1;
        self.out
            .batch(|em| em.request("open", self.next, &opener, &wish));
        true
    }

    fn is_asking(&self, what: Asked) -> bool {
        self.asked.values().any(|a| *a == what)
    }

    fn ask_rules(&mut self) {
        self.is_old = self.is_asking(Asked::Rules);
        if !self.is_old {
            self.ask("rules", &[], Asked::Rules);
        }
    }

    /// Hear of what happens next.
    fn watch(&mut self) {
        // One that hears more than it has to is good enough.
        if self
            .watching
            .is_some_and(|(_, all)| all || !self.has_allowed)
        {
            return;
        }
        let mut props = vec![val("after", self.last.to_string())];
        props.extend(self.has_allowed.then(|| flag("allowed")));
        let seq = self.ask("refused", &props, Asked::Refused);
        self.watching = Some((seq, self.has_allowed));
    }

    /// Whether someone is asked about the changes now
    fn is_waiting(&self) -> bool {
        self.is_asking(Asked::Change)
    }

    fn apply(&mut self) {
        let Some(report) = self.report.as_ref().filter(|_| !self.is_waiting()) else {
            return;
        };
        let props = [
            val("revision", report.revision.to_string()),
            val("rules", people::write(self.draft.rules())),
        ];
        self.trouble = None;
        self.ask("change-rules", &props, Asked::Change);
        self.draw();
    }

    fn test(&mut self) {
        let program = self.programs.iter().find(|p| p.key == self.trial.program);
        let Some(program) = program else {
            return;
        };
        let pieces = self.trial.fields.pieces(true);
        let mut props = vec![
            val("process", &*program.runs.name),
            val("action", pieces.action),
            val("what", pieces.what),
            val("part", pieces.part),
            val("to", pieces.of),
        ];
        if self.draft.is_changed() {
            props.push(val("rules", people::write(self.draft.rules())));
        }
        self.ask("try-rule", &props, Asked::Try);
    }

    fn answer(&mut self, seq: u64, asked: Asked, props: &[Prop]) {
        let text = |name| get(props, name).unwrap_or_default();
        let error = get(props, "error");
        match (asked, error) {
            (Asked::Rules, None) => match Report::read(text("content")) {
                Ok(report) => self.have(report),
                Err(e) => self.fail(tr!("The rules couldn’t be read"), &e),
            },
            (Asked::Rules, Some(error)) => {
                let why = match error {
                    "not-allowed" => {
                        tr!(
                            "Open Firewall from the launcher or the dock. It isn’t allowed to see the rules when it’s started from a terminal."
                        )
                    }
                    "unhandled" => tr!("The orchestrator isn’t responding."),
                    other => other,
                };
                self.fail(tr!("The rules couldn’t be loaded"), why);
            }
            (Asked::Change, None) => {
                self.trouble = None;
                let rules = self.draft.rules().to_vec();
                self.draft.have(rules);
                if let Some(revision) = number(props, "revision")
                    && let Some(report) = &mut self.report
                {
                    report.revision = revision as u64;
                }
                self.save_state();
                if self.closes {
                    return self.close();
                }
                self.ask_rules();
            }
            (Asked::Change, Some(error)) => {
                self.closes = false;
                let (title, why) = words::not_saved(error);
                self.fail(title, &why);
                self.ask_rules();
            }
            (Asked::Refused, None) => {
                let new = Entries::read(text("content")).unwrap_or_default();
                new.entry.into_iter().for_each(|e| self.add(e));
                let last = number(props, "last").unwrap_or(0.0) as u64;
                self.last = self.last.max(last);
                if self.watching.is_some_and(|(s, _)| s == seq) {
                    self.watching = None;
                }
                self.watch();
            }
            // It is asked for again once someone looks at it.
            (Asked::Refused, Some(_)) => {
                if self.watching.is_some_and(|(s, _)| s == seq) {
                    self.watching = None;
                }
            }
            (Asked::Try, error) => self.trial.outcome = Some(outcome(props, error)),
            (Asked::Network | Asked::NetworkChange, _) => self.network_answer(seq, asked, props),
        }
        self.refresh();
    }

    fn fail(&mut self, title: &str, why: &str) {
        self.trouble = Some((title.to_owned(), why.to_owned()));
    }

    /// These are the rules now.
    fn have(&mut self, report: Report) {
        self.programs = model::programs(&report);
        self.names = Names::of(&report, &self.programs);
        self.firewall = report.firewall();
        self.draft.have(report.rule.clone());
        if let Some(rules) = self.restored.take() {
            self.draft.change(|now| *now = rules);
            self.save_state();
        }
        self.report = Some(report);
        let is_there = match &self.place {
            Place::Program(key) => self.programs.iter().any(|p| p.key == *key),
            _ => true,
        };
        if !is_there {
            self.go(Place::Activity);
        }
        if self.trial.program.is_empty()
            && let Some(first) = self.programs.first()
        {
            self.trial.program = first.key.clone();
        }
        if std::mem::take(&mut self.is_old) {
            self.ask_rules();
        }
        self.watch();
    }

    /// The same thing again takes the place of what was there.
    fn add(&mut self, entry: Entry) {
        self.entries.retain(|e| !is_same(e, &entry));
        if self.entries.len() >= MOST {
            self.entries.remove(0);
        }
        self.entries.push(entry);
    }

    // Changing rules

    /// Keep what isn't applied yet, in case this crashes.
    fn save_state(&mut self) {
        let has_state = self.draft.is_changed();
        if has_state {
            let rules = [val("rules", people::write(self.draft.rules()))];
            self.page(|page| page.put("state", "draft", &rules));
        } else if self.has_state {
            self.page(|page| page.remove("state", "draft"));
        }
        self.has_state = has_state;
    }

    fn change(&mut self, f: impl FnOnce(&mut Vec<Own>)) {
        self.draft.change(f);
        self.changed();
    }

    fn changed(&mut self) {
        // It was about other rules.
        self.trial.outcome = None;
        self.save_state();
        self.refresh();
    }

    /// Whom a new rule would be for
    fn subject(&self) -> Option<Own> {
        match &self.place {
            Place::Program(key) => {
                let program = self.programs.iter().find(|p| p.key == *key);
                program.map(Program::own)
            }
            Place::Profile(name) => Some(Own {
                profile: name.clone(),
                ..Own::default()
            }),
            _ => None,
        }
    }

    /// The narrowest rule that allows what was refused, or the other way around, or why there is none
    fn rule_for(&self, entry: &Entry) -> Result<Own, String> {
        let why = tr!("A rule can’t describe this action exactly.");
        let rule = entry.rule().ok_or(why)?;
        let own = match self.program_of(&entry.process) {
            Some(program) => program.own(),
            None => Own {
                process: entry.process.clone(),
                ..Own::default()
            },
        };
        let own = Own {
            rule: match entry.allowed {
                true => rule.replacen("allow", "deny", 1),
                false => rule,
            },
            ..own
        };
        let checked = self.firewall.check_own(&own);
        checked.map_err(|_| tr!("Only system.toml can allow this.").to_owned())?;
        Ok(own)
    }

    fn show_form(&mut self, at: Option<usize>, own: Own) {
        self.close_sheet();
        let form = Form::new(at, own, &mut self.next);
        let focus = form.fields.focus("rule");
        let title = form.title();
        self.form = Some(form);
        self.page(|page| fields::window(title, page));
        self.draw();
        self.page(|page| page.focus(&focus, ""));
    }

    fn close_sheet(&mut self) {
        let has_form = self.form.take().is_some();
        if self.network.add.take().is_some() || has_form {
            self.page(|page| page.remove("app-window", "sheet"));
            self.parts.sheet.clear();
        }
    }

    /// Take over what is in the form, if it makes sense.
    fn accept(&mut self) {
        if self.network.add.is_some() {
            return self.accept_add();
        }
        let Some(form) = &mut self.form else {
            return;
        };
        let own = form.own();
        if let Err(why) = self.firewall.check_own(&own) {
            form.mistake = Some(words::mistake(&why));
            return self.draw();
        }
        let at = form.at;
        self.close_sheet();
        let place = match own.profile.as_str() {
            "" => self.program_of(&own.process).map(|p| p.key.clone()),
            _ => None,
        };
        // It may have been made from the activity.
        if let Some(key) = place.filter(|_| self.place == Place::Activity) {
            self.go(Place::Program(key));
        }
        self.change(|rules| match at {
            Some(at) if at < rules.len() => rules[at] = own,
            _ => rules.push(own),
        });
    }

    /// Something from the menu of a rule
    fn rule_act(&mut self, name: &str) {
        let Some(at) = self.menu_for.take() else {
            return;
        };
        let Some(own) = self.draft.rules().get(at).cloned() else {
            return;
        };
        match name {
            "edit" => self.show_form(Some(at), own),
            "copy" => self.change(|rules| rules.insert(at + 1, own)),
            "delete" => self.change(|rules| drop(rules.remove(at))),
            "up" | "down" => {
                if let Some(to) = model::neighbor(&self.groups(), at, name == "up") {
                    self.change(|rules| {
                        let rule = rules.remove(at);
                        rules.insert(to, rule);
                    });
                }
            }
            _ => {}
        }
    }

    // What someone does

    fn route(&self) -> String {
        match &self.place {
            Place::Activity => routes::of(["activity"]),
            Place::Test => routes::of(["test"]),
            Place::Program(key) => routes::of(["programs", key]),
            Place::Profile(name) => routes::of(["profiles", name]),
            Place::Incoming => routes::of(["network", "incoming"]),
            Place::Connections => routes::of(["network", "connections"]),
            Place::AppRules => routes::of(["network", "apps"]),
        }
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let has_apps = self.network.apps().is_some();
        let has_profile = |name: &str| {
            let mut all = self.report.iter().flat_map(|r| &r.profile);
            all.any(|p| p.name == name)
        };
        let place = match parts.as_slice() {
            [] | ["activity"] => Place::Activity,
            ["test"] => Place::Test,
            ["programs", key] if self.programs.iter().any(|p| p.key == *key) => {
                Place::Program((*key).to_owned())
            }
            ["profiles", name] if has_profile(name) => Place::Profile((*name).to_owned()),
            ["network", "incoming"] => Place::Incoming,
            ["network", "connections"] if has_apps => Place::Connections,
            ["network", "apps"] if has_apps => Place::AppRules,
            _ => return false,
        };
        self.go(place);
        self.is_in_content = !parts.is_empty();
        self.refresh();
        true
    }

    fn go(&mut self, place: Place) {
        if self.place != place {
            self.place = place;
            self.page += 1;
            self.range = (0, 0);
            self.network.range = (0, 0);
        }
        // It is only read once someone looks at it.
        if self.place == Place::Incoming
            && self.network.is_there()
            && self.network.incoming().is_none()
        {
            self.watch_network(false);
        }
        if self.place == Place::Activity && self.report.is_some() {
            self.watch();
        }
    }

    fn list_id(&self) -> String {
        format!("entries-{}", self.page)
    }

    /// The entry that is selected
    fn entry(&self) -> Option<&Entry> {
        self.shown.get(self.at()?).map(|i| &self.entries[*i])
    }

    /// Its line in the list. It is another one as soon as something else happens.
    fn at(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        let mut shown = self.shown.iter();
        shown.position(|i| is_same(&self.entries[*i], selected))
    }

    /// Whether something can be done now
    fn can(&self, name: &str) -> bool {
        let is_free = self.report.is_some() && !self.is_waiting();
        match name {
            "new" if self.place == Place::Incoming => self.can_add(),
            "new" => is_free && self.subject().is_some(),
            "undo" => is_free && self.draft.can_undo(),
            "redo" => is_free && self.draft.can_redo(),
            "apply" | "revert" => is_free && self.draft.is_changed(),
            "find" => !matches!(self.place, Place::Test | Place::Incoming),
            "test" => {
                let pieces = self.trial.fields.pieces(true);
                let has_part = words::separator(pieces.action).is_none() || !pieces.part.is_empty();
                self.report.is_some()
                    && !self.trial.program.is_empty()
                    && !pieces.what.is_empty()
                    && has_part
            }
            _ => true,
        }
    }

    /// Something from the menu or a button. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can(name) {
            return false;
        }
        match name {
            "new" if self.place == Place::Incoming => self.show_add(None),
            "new" => {
                if let Some(own) = self.subject() {
                    self.show_form(None, own);
                }
            }
            "apply" => self.apply(),
            "revert" => {
                self.draft.revert();
                self.changed();
            }
            "undo" => {
                self.draft.undo();
                self.changed();
            }
            "redo" => {
                self.draft.redo();
                self.changed();
            }
            "find" => self.page(|page| page.focus("find", seat)),
            "back" => {
                self.is_in_content = false;
                self.draw();
            }
            "ok" => self.accept(),
            "cancel" => self.close_sheet(),
            "dismiss" => {
                self.trouble = None;
                self.draw();
            }
            "test" => self.test(),
            "clear" => {
                self.entries.clear();
                self.selected = None;
                self.refresh();
            }
            "show" => {
                let key = self.entry().and_then(|e| self.program_of(&e.process));
                if let Some(key) = key.map(|p| p.key.clone()) {
                    self.go(Place::Program(key));
                    self.refresh();
                }
            }
            "answer" => {
                let own = self.entry().and_then(|e| self.rule_for(e).ok());
                if let Some(own) = own.filter(|_| !self.is_waiting()) {
                    self.show_form(None, own);
                }
            }
            "close" => self.want_to_close(),
            _ => return false,
        }
        true
    }

    /// Close the window, or ask first what should happen to the changes.
    fn want_to_close(&mut self) {
        if !self.draft.is_changed() {
            return self.close();
        }
        let alert = Alert::new(tr!("Apply your changes before closing?"))
            .text(tr!(
                "Your changes to the rules are lost if you don’t apply them."
            ))
            .button("apply", tr!("Apply"))
            .danger("discard", tr!("Don’t Apply"))
            .cancel()
            .parent("w");
        self.page(|page| alert.put("question", page));
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0) as usize;
        let selected = || get(props, "selected").and_then(|s| s.parse::<usize>().ok());
        let is_list = id == self.list_id();
        if let Some(handled) = self.network_event(kind, id, props) {
            return handled;
        }
        if kind == "press" && self.open_help(props) {
            return true;
        }
        match (id, kind) {
            ("main", "open" | "activate") => self.open(),
            ("main", "quit") | ("w", "close") => self.want_to_close(),
            ("sheet", "close") => self.close_sheet(),
            ("w" | "sheet", "configure") => {
                // Rows have another height there.
                if id == "w" && byo_kit::device::configured("w", props) {
                    self.draw();
                }
                self.page(|page| page.resize(id, props));
            }
            ("w", "activate") => self.page(|page| page.focus("body", seat)),
            ("sheet", "activate") => {
                if let Some(form) = &self.form {
                    self.page(|page| page.focus(&form.fields.focus("rule"), seat));
                } else if let Some(add) = &self.network.add {
                    self.page(|page| page.focus(&add.input.id("net", "what"), seat));
                }
            }
            ("sheet-body", "keydown") => match get(props, "key").unwrap_or_default() {
                "Escape" => self.close_sheet(),
                "Enter" => self.accept(),
                _ => return false,
            },
            ("question", "press") => {
                self.page(|page| page.remove("alert", "question"));
                match Answer::of(props).button {
                    "apply" => {
                        self.closes = true;
                        self.apply();
                    }
                    "discard" => self.close(),
                    _ => {}
                }
            }
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("split", "back") => return self.act("back", seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("places", "select") => {
                let row = selected().and_then(|i| self.rows.get(i));
                if let Some(Row::Place(place)) = row.cloned() {
                    self.go(place);
                    self.is_in_content = true;
                    self.refresh();
                }
            }
            ("filter", "input") => {
                value.clone_into(&mut self.filter);
                self.refresh();
            }
            ("find", "input") => {
                value.clone_into(&mut self.query);
                self.refresh();
            }
            ("with-allowed", "change") => {
                self.has_allowed = get(props, "checked") == Some("true");
                self.watch();
                self.refresh();
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            (_, "range") if is_list => {
                self.range = (at("first"), at("last") + 1);
                self.draw();
            }
            (_, "select") if is_list => {
                let entry = selected().and_then(|i| self.shown.get(i));
                self.selected = entry.map(|i| self.entries[*i].clone());
                self.draw();
            }
            (_, "open") if is_list => return self.act("show", seat),
            // One that was there before
            (_, "range" | "select" | "open") => {}
            ("try-program", "change") => {
                value.clone_into(&mut self.trial.program);
                self.tried();
            }
            ("rule-verdict", "change") => {
                if let Some(form) = &mut self.form {
                    form.allows = value == "allow";
                    form.from_fields(&mut self.next);
                    self.draw();
                }
            }
            _ => return self.part_event(kind, id, value, props, seat),
        }
        true
    }

    /// The same for something whose ID has a name or number after its start
    fn part_event(
        &mut self,
        kind: &str,
        id: &str,
        value: &str,
        props: &[Prop],
        seat: &str,
    ) -> bool {
        let words: Vec<&str> = id.splitn(3, '-').collect();
        match (words.as_slice(), kind) {
            (["do" | "tb" | "menu", name], "press" | "activate") => return self.act(name, seat),
            (["pop", name], "activate") => self.rule_act(name),
            (["more", at], "press") => {
                self.menu_for = at.parse().ok().filter(|_| !self.is_waiting());
                if let Some(at) = self.menu_for {
                    let groups = self.groups();
                    self.page(|page| draw::rule_menu(&groups, at, seat, page));
                }
            }
            (["on", at], "change") => {
                let is_on = get(props, "checked") == Some("true");
                if let Ok(at) = at.parse::<usize>()
                    && !self.is_waiting()
                {
                    self.change(|rules| {
                        if let Some(rule) = rules.get_mut(at) {
                            rule.off = !is_on;
                        }
                    });
                }
            }
            (["rule", "text", number], "input" | "change") => {
                if let Some(form) = &mut self.form
                    && form.typed(number, value, &mut self.next)
                {
                    self.draw();
                    if has(props, "entered") {
                        self.accept();
                    }
                }
            }
            ([prefix @ ("rule" | "try"), "action"], "change") => {
                self.with_fields(prefix, |fields, _| value.clone_into(&mut fields.action));
            }
            ([prefix @ ("rule" | "try"), "pick", at], "press") => {
                let names = &self.names;
                let fields = match (*prefix, &self.form) {
                    ("rule", Some(form)) => &form.fields,
                    _ => &self.trial.fields,
                };
                let name = at.parse::<usize>().ok();
                let name = name.and_then(|at| fields.suggestions(names).get(at).copied());
                if let Some(name) = name.map(str::to_owned) {
                    let mut focus = String::new();
                    self.with_fields(prefix, |fields, next| {
                        focus = fields.pick(prefix, &name, next);
                    });
                    if !focus.is_empty() {
                        self.page(|page| page.focus(&focus, seat));
                    }
                }
            }
            ([prefix @ ("rule" | "try"), name, number], "input" | "change") => {
                let mut is_there = false;
                self.with_fields(prefix, |fields, _| {
                    is_there = fields.typed(name, number, value);
                });
                if is_there && has(props, "entered") {
                    match *prefix {
                        "rule" => self.accept(),
                        _ => return self.act("test", seat),
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// Change the fields of the form, or those of the test.
    fn with_fields(&mut self, prefix: &str, f: impl FnOnce(&mut Fields, &mut u64)) {
        match (prefix, &mut self.form) {
            ("rule", Some(form)) => {
                let before = form.fields.pieces(form.allows).rule();
                f(&mut form.fields, &mut self.next);
                // A field also says what is in it once it loses the focus, such as to the text of the rule.
                if form.fields.pieces(form.allows).rule() != before {
                    form.from_fields(&mut self.next);
                }
                self.draw();
            }
            ("rule", None) => {}
            _ => {
                let before = self.trial.fields.pieces(true).rule();
                f(&mut self.trial.fields, &mut self.next);
                match self.trial.fields.pieces(true).rule() == before {
                    true => self.draw(),
                    false => self.tried(),
                }
            }
        }
    }

    /// Something else is tried out, so the last answer isn't for that.
    fn tried(&mut self) {
        self.trial.outcome = None;
        self.draw();
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        match get(props, "key") {
            Some("Escape") if self.is_narrow() && self.is_in_content => self.act("back", seat),
            _ => false,
        }
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(seq, asked, &props);
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
            }
            Command::Upsert { kind, props, .. } if kind == "state" => {
                self.has_state = true;
                let rules = get(&props, "rules").unwrap_or_default();
                self.restored = Some(people::read(rules).0);
            }

            other => {
                if help::hear(&mut self.opener, &other) && self.is_open {
                    self.draw();
                }
            }
        }
        self.is_open
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        let kind_of = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => Some(kind.to_string()),
            _ => None,
        };
        let kinds: Vec<String> = commands.iter().filter_map(kind_of).collect();
        if kinds
            .iter()
            .any(|k| matches!(k.as_str(), "process" | "application" | KIND))
        {
            let before = self.processes();
            self.objects.apply(&commands, str::to_owned, |_, _| ());
            self.network_changed();
            if before != self.processes() {
                self.ask_rules();
            }
            self.refresh();
        }
        // The language is another one, or times are written in another way.
        if self.is_open && byo_kit::formats::is_new(&commands) {
            let title = [val("title", tr_now!(NAME))];
            self.page(|page| page.patch("app-window", "w", &title));
            self.draw();
        }
        commands.into_iter().all(|c| self.command(c))
    }

    /// Which ones run. Whether they answer doesn't change any rules.
    fn processes(&self) -> Vec<String> {
        let all = self.objects.objects_of_type("process").into_iter();
        let mut all: Vec<String> = all.map(|p| p.id.clone()).collect();
        all.sort();
        all
    }
}

fn outcome(props: &[Prop], error: Option<&str>) -> Outcome {
    let text = |name| get(props, name).unwrap_or_default();
    if let Some(error) = error {
        return Outcome {
            title: tr!("The test couldn’t be run"),
            color: "text-danger",
            text: tr!("The orchestrator reported: {error}", error),
        };
    }
    let (title, color) = match text("allowed") {
        "true" => (tr!("Allowed"), "text-success"),
        "ask" => (tr!("Asks for permission"), "text-warning"),
        _ => (tr!("Not allowed"), "text-danger"),
    };
    let name = match text("by") {
        "permission" => byo_kit::permissions::label(text("permission")),
        _ => text("profile"),
    };
    Outcome {
        title,
        color,
        text: words::reason(text("by"), text("rule"), name),
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = std::sync::mpsc::channel();
    let mut app = App::new(SharedOut::new(io::stdout()));
    app.place = Place::Incoming;
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    app.open();
    while let Ok(commands) = inputs.recv() {
        if !app.commands(commands) {
            break;
        }
    }
}

#[cfg(test)]
mod tests;
