//! Management: who may have this device do a few tasks without anyone here, what they have done, and the same for devices that we may manage. See
//! “Help and management” in `CONNECTED.md`.
//!
//! Everything that someone does is in a log on the disk before it happens. Each session begins with the passphrase for remote access: one of our own
//! devices proves to this one that someone there knows it, and that of somebody else has checked it by itself.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::flag_if;
use byo_kit::props::{get, has};
use byo_kit::{tr, trc, trn};
use byo_link::channel::Peer;
use byo_link::elevation::{Did, Elevations, Ended, For, Journal, Session, Why, may_manage};
use byo_link::frame::{Header, PAIR};
use byo_link::grants::{Answer, Feature, Grant, Kind, Role, Subject, Who};
use byo_link::group::{Group, Me, Sync};
use byo_link::passphrase::{Check, Context, Keeper, Prove, Proving};
use byo_link::visit::Proof;
use byo_link::visit::enroll::{self, Codes, Offer, Setup};
use byo_link::{AccountId, DeviceId, GroupId, OpHash, TransportId, plain_name};
use byo_peers::wire::Hello;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use zeroize::Zeroizing;

use super::objects::All;
use super::pair::word;
use super::passes::{Enter, Entered};
use super::questions::{About, InPerson};
use super::streams::{Stream, What};
use super::talk::Say;
use super::{Service, now};
use crate::clock;
use crate::net::{Knocked, Places};
use crate::store::{Managed, Raising};
use crate::tasks::{self, Task};

type Answered = Result<Vec<Prop>, &'static str>;

const DONE: Answered = Ok(Vec::new());
/// What the tasks are called. Another device can't bring others.
const TASKS: [&str; 6] = ["status", "logs", "updates", "install", "lock", "restart"];
const MOST_JOBS: usize = 200;
/// How many tasks can be done here at once
const MOST_RUNNING: usize = 4;
const MOST_MANAGED: usize = 1000;
const MOST_SETUPS: usize = 4;
/// How long the other device can take to begin, to check the passphrase, and to be done
const BEGIN: Duration = Duration::from_secs(20);
const PROVING: Duration = Duration::from_secs(60);
const LONGEST: Duration = Duration::from_secs(45 * 60);
/// So that the other side hears that it begins, before the connection is gone
const BEFORE_RESTART: Duration = Duration::from_secs(1);
/// How many sessions of the log are shown, and how much of each
const MOST_SHOWN: usize = 100;
/// The log of a team that comes in one piece
const LARGEST_TEAM: usize = 512 << 10;
/// How long a device can take that has shown a code until someone there has agreed, in seconds
const UNKNOWN: u64 = 8 * 86_400;
/// How long after setting up the device of a child the adult can still ask to manage it, in seconds
const RAISED: u64 = 600;

#[derive(Default)]
pub(super) struct Work {
    pub elevations: Elevations,
    journal: Journal,
    /// Those who manage this device now
    sessions: BTreeMap<TransportId, Session>,
    last: u64,
    /// What is being done here: for whom, their number for it, and its name
    running: Vec<(TransportId, u64, &'static str)>,
    /// What other devices should do
    jobs: BTreeMap<u64, Job>,
    /// Devices that we have a session on
    open: BTreeSet<TransportId>,
    /// Those of our own that check the passphrase
    proofs: BTreeMap<TransportId, Showing>,
    /// We check it ourselves, for the devices of others.
    check: Option<Check>,
    /// Codes that were entered here
    setups: BTreeMap<u64, Entering>,
    codes: Codes,
    /// Someone who sets up this device for a child wants to manage it, too.
    offered: Option<AccountId>,
}

struct Job {
    to: TransportId,
    task: String,
    app: String,
    reply: Reply,
    state: State,
    since: Instant,
}

enum Reply {
    Request(u64),
    Door(UnboundedSender<Knocked>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Someone is asked for the passphrase.
    Asks,
    Proves,
    Sent,
    Runs,
}

struct Showing {
    typed: Option<Zeroizing<String>>,
    proving: Option<Proving>,
}

struct Entering {
    seq: u64,
    setup: Setup,
    since: Instant,
    offer: Option<Offer>,
}

/// What a device lets us do, as it says itself
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Manageable {
    pub name: String,
    pub kind: String,
    pub system: String,
    pub tasks: Vec<String>,
    pub scripts: Vec<String>,
}

fn steady() -> u64 {
    clock::steady() / 1000
}

/// For the log
fn why(why: Why) -> &'static str {
    match why {
        Why::Done => "done",
        Why::Time => "time",
        Why::Locked => "locked",
        Why::Session => "disconnected",
        Why::Stopped => "stopped",
        Why::Forbidden => "forbidden",
    }
}

/// For people, or `None` for what says nothing by itself
fn told(did: &Did) -> Option<String> {
    Some(match did {
        Did::Began {
            management: false, ..
        } => tr!("Got administrator access").into(),
        Did::Began { .. } | Did::Ended { .. } => return None,
        Did::Refused => tr!("Was refused administrator access").into(),
        Did::Task { task, about } => match &**task {
            "status" => tr!("Viewed the status").into(),
            "logs" => tr!("Viewed the logs").into(),
            "updates" => tr!("Installed updates").into(),
            "install" => tr!("Installed “{about}”", about),
            "lock" => tr!("Locked the screen").into(),
            // Translators: What a person has done: restarted the device
            "restart" => trc!("done", "Restarted").into(),
            other => other.to_owned(),
        },
        Did::Command { text } => tr!("Ran “{text}”", text),
        Did::Pressed { text } => tr!("Pressed “{text}”", text),
    })
}

/// The sessions in the log, as `[{"who","time","did":[…]}]` with the newest first
fn sessions(journal: &Journal) -> Value {
    let mut all: Vec<(u64, &str, u64, Vec<String>)> = Vec::new();
    let mut places: BTreeMap<u64, usize> = BTreeMap::new();
    for line in journal.lines() {
        let at = *places.entry(line.session).or_insert_with(|| {
            all.push((line.session, &line.name, line.time, Vec::new()));
            all.len() - 1
        });
        if let Some((.., did)) = all.get_mut(at)
            && did.len() < MOST_SHOWN
        {
            did.extend(told(&line.did));
        }
    }
    let newest = all.into_iter().rev().take(MOST_SHOWN);
    newest
        .map(|(_, who, time, did)| json!({ "who": who, "time": time, "did": did }))
        .collect()
}

/// An ID for what is said by a [`Subject`]
fn object_id(to: &Subject) -> String {
    let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
    format!(
        "manager-{}",
        to.to_string().chars().map(plain).collect::<String>()
    )
}

/// Only what we know, once each
fn known_tasks(all: &[String]) -> Vec<String> {
    let known = TASKS.iter().filter(|t| all.iter().any(|a| a == *t));
    known.map(|t| (*t).to_owned()).collect()
}

impl Work {
    pub fn new(journal: Journal, codes: Codes) -> Self {
        Self {
            journal,
            codes,
            ..Self::default()
        }
    }

    /// The account is gone, but not what others have done here.
    pub fn without_account(&mut self) -> Self {
        Self::new(std::mem::take(&mut self.journal), Codes::default())
    }

    pub fn is_entering(&self, number: u64) -> bool {
        self.setups.contains_key(&number)
    }

    /// Whether we need a network, although there may be no account here
    pub fn is_visiting(&self) -> bool {
        !self.setups.is_empty()
    }

    pub fn relay(&self) -> Option<String> {
        self.setups
            .values()
            .find_map(|s| s.setup.meeting.relay.clone())
    }

    /// Never the same one twice, also after a restart
    pub fn new_session(&mut self) -> Session {
        self.last = clock::wall().max(self.last + 1);
        Session(self.last)
    }
}

impl Service {
    // -- Who may manage this device ------------------------------------------------------------------------------------------

    fn may_manage(&self, who: &Who) -> bool {
        !self.kept.is_paused
            && (!who.own || who.confirmed)
            && may_manage(&self.grants, who, clock::for_grants())
    }

    /// Someone of a team whose code was entered here. Nothing else is known about them, and they can do nothing else.
    pub(super) fn watcher(&self, key: &TransportId) -> Option<Who> {
        let members = self
            .groups
            .all
            .watched()
            .flat_map(|g| g.state().members.values());
        let card = members
            .flat_map(|m| m.devices.values())
            .find(|c| c.transport() == key)?;
        self.groups.all.manager(&Peer {
            device: card.proven(),
            sign: card.sign().clone(),
            transport: *key,
        })
    }

    pub(super) fn watchers(&self) -> Vec<TransportId> {
        let groups = self.groups.all.watched();
        let members = groups.flat_map(|g| g.state().members.values());
        let cards = members.flat_map(|m| m.devices.values());
        let keys: BTreeSet<TransportId> = cards.map(|c| *c.transport()).collect();
        let mut keys: Vec<TransportId> = keys.into_iter().collect();
        keys.retain(|k| *k != self.keys.transport.id() && self.watcher(k).is_some());
        keys
    }

    fn manager(&self, key: &TransportId) -> Option<Who> {
        let known = self.who_is(key).filter(|w| self.may_manage(w));
        known.or_else(|| self.watcher(key).filter(|w| self.may_manage(w)))
    }

    fn manager_by_id(&self, device: &DeviceId) -> Option<Who> {
        let known = self.peer_by_id(device).map(|p| p.transport);
        let watcher = || {
            let mut keys = self.watchers().into_iter();
            keys.find(|k| self.watcher(k).is_some_and(|w| w.device == *device))
        };
        self.manager(&known.or_else(watcher)?)
    }

    /// For people and the log
    pub(super) fn name_of_manager(&self, device: &DeviceId, person: &AccountId) -> String {
        let name = match self.is_own(person) {
            true => self.name_of_device(device),
            false => self.name_of_person(person).or_else(|| {
                let mut groups = self.groups.all.watched();
                groups.find_map(|g| g.state().members.get(person).map(|m| m.name.clone()))
            }),
        };
        name.filter(|n| !n.is_empty())
            // Translators: Stands in for the name of a person or device
            .unwrap_or_else(|| trc!("person", "Unknown").into())
    }

    fn name_of_team(&self, id: &str) -> Option<String> {
        let id: GroupId = id.parse().ok()?;
        let watched = || self.groups.all.watched().find(|g| g.id() == id);
        let group = self.groups.all.get(&id).or_else(watched)?;
        Some(group.state().name.clone())
    }

    fn name_of_subject(&self, to: &Subject) -> Option<String> {
        match to {
            Subject::Person(person) if self.is_own(person) => {
                Some(tr!("Your Other Devices").into())
            }
            Subject::Person(person) => self.name_of_person(person),
            Subject::Device(device) => self.name_of_device(device),
            Subject::Role(group, Role::Administrator) => {
                let team = self.name_of_team(group)?;
                Some(tr!("Administrators of “{team}”", team))
            }
            _ => None,
        }
    }

    /// For a sentence: `own` for our other devices, `team` with the name of one, or nothing with that of someone else
    fn subject_in_text(&self, to: &Subject) -> Option<(&'static str, String)> {
        Some(match to {
            Subject::Person(person) if self.is_own(person) => ("own", String::new()),
            Subject::Role(group, Role::Administrator) => ("team", self.name_of_team(group)?),
            _ => ("", self.name_of_subject(to)?),
        })
    }

    /// Whom a request is about, if they are someone who could manage this device
    pub(super) fn new_manager(&self, props: &[Prop]) -> Option<Subject> {
        let to: Subject = get(props, "to")?.parse().ok()?;
        let is_fine = match &to {
            Subject::Person(person) => self.is_own(person) || self.name_of_person(person).is_some(),
            Subject::Device(device) => *device != self.me() && self.peer_by_id(device).is_some(),
            Subject::Role(group, Role::Administrator) => {
                self.kind_of_group(group) == Some(Kind::Team)
            }
            _ => false,
        };
        is_fine.then_some(to)
    }

    /// The same for someone who may do it now, whether we still know them or not
    pub(super) fn old_manager(&self, props: &[Prop]) -> Option<Subject> {
        let to: Subject = get(props, "to")?.parse().ok()?;
        let is_there = self.managers().any(|g| g.to == to);
        is_there.then_some(to)
    }

    fn managers(&self) -> impl Iterator<Item = &Grant> {
        let all = self.grants.list().iter();
        all.filter(|g| g.feature == Feature::Manage && g.answer == Answer::Always)
    }

    /// Whoever uses the device of a child can't take it away from the adults, unless they are an administrator of it.
    pub(super) fn may_decide_about_managers(&self) -> bool {
        !self.is_child() || self.outside.is_administrator
    }

    pub(super) fn about_managers(
        &self,
        kind: &str,
        props: &[Prop],
    ) -> Option<(String, &'static str, &'static str)> {
        if kind == "forbid-management" {
            let to = self.old_manager(props)?;
            let title = match self.subject_in_text(&to) {
                Some((kind, name)) => tr!(
                    "{kind, select, own {Stop your other devices from managing this device?} team {Stop the administrators of “{name}” from managing this device?} other {Stop “{name}” from managing this device?}}",
                    kind,
                    name
                ),
                None => tr!("Stop someone you no longer know from managing this device?").into(),
            };
            return Some((
                title,
                tr!("They can’t do anything here anymore that needs an administrator."),
                tr!("Stop"),
            ));
        }
        let (kind, name) = self.subject_in_text(&self.new_manager(props)?)?;
        let text = match has(props, "scripts") {
            true => {
                tr!(
                    "Also when nobody is here, they can control it, install apps, read its logs and restart it. Scripts can view its status and install updates at any time."
                )
            }
            false => {
                tr!(
                    "Also when nobody is here, they can control it, install apps and updates, read its logs and restart it."
                )
            }
        };
        Some((
            tr!(
                "{kind, select, own {Let your other devices manage this device?} team {Let the administrators of “{name}” manage this device?} other {Let “{name}” manage this device?}}",
                kind,
                name
            ),
            text,
            tr!("Allow"),
        ))
    }

    pub(super) fn allow_management(&mut self, props: &[Prop]) -> Answered {
        let to = self.new_manager(props).ok_or("unknown")?;
        match has(props, "scripts") {
            true => self.kept.scripts.insert(to.to_string()),
            false => self.kept.scripts.remove(&to.to_string()),
        };
        self.dirty.kept = true;
        self.let_manage(Grant::new(to, Feature::Manage, Answer::Always));
        DONE
    }

    fn let_manage(&mut self, grant: Grant) {
        self.grants.set(grant);
        self.save_grants();
    }

    pub(super) fn forbid_management(&mut self, props: &[Prop]) -> Answered {
        let to = self.old_manager(props).ok_or("unknown")?;
        let before = self.watchers();
        self.grants.clear(&to, Feature::Manage);
        self.kept.scripts.remove(&to.to_string());
        self.dirty.kept = true;
        self.dirty.network = true;
        if let Subject::Role(group, _) = &to
            && let Ok(id) = group.parse::<GroupId>()
            && self.groups.all.watched().any(|g| g.id() == id)
        {
            self.groups.all.unwatch(&id);
            if let Err(e) = self.store.set_watched(&id, None) {
                tracing::error!("a team that managed this device is still kept: {e}");
            }
        }
        self.save_grants();
        // They aren't told anything else from now on.
        for key in before {
            if self.watcher(&key).is_none() {
                self.say(&key, &Say::Manageable(Manageable::default()));
            }
        }
        DONE
    }

    /// Whether scripts of someone can do the few tasks for that
    fn has_scripts(&self, who: &Who) -> bool {
        let is_for = |to: Subject| match to {
            Subject::Person(person) => person == who.person,
            Subject::Device(device) => device == who.device,
            Subject::Role(group, Role::Administrator) => who.groups.iter().any(|g| {
                g.group == group && matches!(g.role, Role::Administrator | Role::Organizer)
            }),
            _ => false,
        };
        let is_manager = |to: &Subject| self.managers().any(|g| g.to == *to);
        let all = self.kept.scripts.iter().filter_map(|s| s.parse().ok());
        all.filter(is_manager).any(is_for)
    }

    /// Tell a device what it may do here, also if that is nothing any more.
    pub(super) fn say_manageable(&self, key: &TransportId) {
        let mut what = Manageable::default();
        if let Some(who) = self.manager(key) {
            let log = self.log.as_ref();
            let device = log.and_then(|l| l.state().devices.get(&self.me()));
            let info = &self.outside.info;
            what.name = self.own_name();
            what.kind = device.map_or_else(|| info.kind.clone(), |d| d.kind.clone());
            what.system = device.map_or_else(|| info.system.clone(), |d| d.system.clone());
            what.tasks = self
                .outside
                .offered
                .iter()
                .map(|t| (*t).to_owned())
                .collect();
            if self.has_scripts(&who) {
                let scripts = what.tasks.iter().filter(|t| tasks::is_for_scripts(t));
                what.scripts = scripts.cloned().collect();
            }
        }
        self.say(key, &Say::Manageable(what));
    }

    pub(super) fn manager_objects(&self, all: &mut All) {
        for grant in self.managers() {
            let name = self.name_of_subject(&grant.to).unwrap_or_default();
            let mut props = vec![val("to", grant.to.to_string()), val("name", name)];
            let has_scripts = self.kept.scripts.contains(&grant.to.to_string());
            flag_if(&mut props, "scripts", has_scripts);
            all.insert(object_id(&grant.to), ("link-manager", props));
        }
    }

    // -- What they do here ---------------------------------------------------------------------------------------------------------

    /// Write into the log what is about to happen. If that isn't possible, it must not happen.
    pub(super) fn write_down(
        &mut self,
        session: Session,
        who: (DeviceId, AccountId),
        did: Did,
    ) -> bool {
        let name = self.name_of_manager(&who.0, &who.1);
        let mut line = self
            .manage
            .journal
            .add(now(), session.0, who, &name, did.clone());
        if matches!(line, Err(byo_link::Error::Full)) {
            let end = self.manage.journal.end();
            if let Err(e) = self.store.put_journal_aside() {
                tracing::error!("there can't be a new log of who manages this device: {e}");
                return false;
            }
            self.kept.journal_before = Some(end);
            self.dirty.kept = true;
            self.save();
            self.manage.journal = Journal::after(Some(end));
            line = self.manage.journal.add(now(), session.0, who, &name, did);
        }
        let line = match line {
            Ok(line) => line,
            Err(e) => {
                tracing::error!("what someone did can't be written down: {e}");
                return false;
            }
        };
        if let Err(e) = self.store.add_to_journal(&line) {
            tracing::error!("the log of who manages this device can't be written: {e}");
            // What we have isn't what the file has.
            self.manage.journal = self.store.journal(self.kept.journal_before).0;
            return false;
        }
        true
    }

    pub(super) fn management_log(&self) -> Answered {
        // Only for someone who is here
        if self.has_remote_hands() {
            return Err("denied");
        }
        Ok(vec![val("log", sessions(&self.manage.journal).to_string())])
    }

    /// Whether a device that manages this one may show that it knows the passphrase
    pub(super) fn can_check_manager(&self, who: &Who) -> bool {
        self.may_manage(who) && self.kept.tries.wait(&who.device, now()).is_none()
    }

    /// Someone there has entered the passphrase. False if they can't have a session.
    pub(super) fn begin_managing(&mut self, key: &TransportId, who: &Who) -> bool {
        let old = self.manage.sessions.get(key).copied();
        let session = old.unwrap_or_else(|| self.manage.new_session());
        let (time, date) = (steady(), clock::for_grants());
        let begun = self
            .manage
            .elevations
            .manage(session, who, &self.grants, date, true, time);
        if let Err(e) = begun {
            tracing::warn!("nobody can manage this device now: {e}");
            return false;
        }
        if old.is_some() {
            return true;
        }
        let began = Did::Began {
            management: true,
            by: None,
        };
        if !self.write_down(session, (who.device, who.person), began) {
            self.manage.elevations.stop(session);
            return false;
        }
        self.manage.sessions.insert(*key, session);
        self.end_control_of_others(&who.device);
        let name = self.name_of_manager(&who.device, &who.person);
        self.notify_about(
            &super::questions::settings("management"),
            tr!("This device is being managed"),
            &tr!(
                "By “{name}”. You can end this in Settings > Help and Management.",
                name
            ),
        );
        self.dirty.shown = true;
        // They can also see the screen now.
        self.greet_all();
        true
    }

    /// The other device says that it has checked the passphrase. Our own ones have to prove that.
    pub(super) fn management_wanted(&mut self, key: &TransportId) {
        let who = self.manager(key).filter(|w| !w.own);
        let is_open = who.is_some_and(|w| self.begin_managing(key, &w));
        let error = (!is_open).then(|| "not-managed".to_owned());
        self.say(key, &Say::Managing { error });
    }

    /// Whether there is a session with administrator rights of that device
    pub(super) fn is_managed_by(&self, who: &Who) -> bool {
        self.manage
            .elevations
            .iter()
            .any(|e| e.what == For::Management && e.device == who.device && e.person == who.person)
    }

    /// Something that someone could do with more rights is over.
    pub(super) fn elevations_ended(&mut self, all: Vec<Ended>) {
        for Ended {
            elevation,
            why: end,
        } in all
        {
            self.manage
                .sessions
                .retain(|_, session| *session != elevation.session);
            let who = (elevation.device, elevation.person);
            let ended = Did::Ended {
                why: why(end).into(),
            };
            self.write_down(elevation.session, who, ended);
            if elevation.what == For::Management {
                self.end_hands_of(&elevation.device);
            }
            self.dirty.shown = true;
        }
    }

    /// What may be done has changed.
    pub(super) fn follow_managers(&mut self) {
        let mut elevations = std::mem::take(&mut self.manage.elevations);
        let ended = elevations.follow(&self.grants, clock::for_grants(), |device| {
            self.manager_by_id(device)
        });
        self.manage.elevations = elevations;
        self.elevations_ended(ended);
    }

    pub(super) fn task_wanted(
        &mut self,
        key: &TransportId,
        number: u64,
        name: &str,
        app: &str,
        end: Option<(u64, OpHash)>,
    ) {
        // Whoever did something here could have changed the log afterwards. Others still know how it was.
        let is_changed = end.is_some_and(|e| self.manage.journal.has(e) == Some(false));
        match self.begin_task(key, number, name, app) {
            Ok(task) => {
                self.say(key, &Say::Began { number, is_changed });
                self.do_task(*key, number, task);
            }
            Err(error) => self.say(
                key,
                &Say::Done {
                    number,
                    text: String::new(),
                    error: Some(error.into()),
                    end: None,
                },
            ),
        }
    }

    fn begin_task(
        &mut self,
        key: &TransportId,
        number: u64,
        name: &str,
        app: &str,
    ) -> Result<Task, &'static str> {
        let who = self.manager(key).ok_or("not-managed")?;
        let task = Task::parse(name, app)
            .filter(|t| self.outside.offered.contains(&t.name()))
            .ok_or("wrong")?;
        let session = self.manage.sessions.get(key).copied();
        let session = session.filter(|s| self.manage.elevations.may(*s, false, steady()));
        let is_script = tasks::is_for_scripts(task.name()) && self.has_scripts(&who);
        if session.is_none() && !is_script {
            return Err("session");
        }
        let running = &self.manage.running;
        // Two that install something would only wait for each other.
        let is_twice = task.title().is_some() && running.iter().any(|r| r.2 == task.name());
        let is_known = running.iter().any(|r| (r.0, r.1) == (*key, number));
        if running.len() >= MOST_RUNNING || is_twice || is_known {
            return Err("busy");
        }
        let number = match session {
            Some(session) => {
                let time = steady();
                let used = self.manage.elevations.use_it(session, false, time);
                used.map_err(|_| "session")?;
                session
            }
            None => self.manage.new_session(),
        };
        let did = Did::Task {
            task: task.name().into(),
            about: task.app().into(),
        };
        match self.write_down(number, (who.device, who.person), did) {
            true => {
                if self.who_is(key).is_some() {
                    self.note_use(who.device, Feature::Manage);
                    self.dirty.shown = true;
                }
                Ok(task)
            }
            false => Err("failed"),
        }
    }

    fn do_task(&mut self, key: TransportId, number: u64, task: Task) {
        if task == Task::Lock {
            self.out
                .page(|page| page.message("lock", "lock:screen", &[]));
            return self.task_done(&key, number, Ok(String::new()));
        }
        self.manage.running.push((key, number, task.name()));
        if let Some(title) = task.title() {
            let props = [
                val("title", title),
                val("status", tr!("For someone who manages this device")),
                val("state", "running"),
                val("icon", "fd:system-software-update"),
            ];
            self.out
                .page(|page| page.put("task", &format!("task-{}", task.name()), &props));
        }
        let run = self.outside.tasks.clone();
        self.work(move || {
            if task == Task::Restart {
                std::thread::sleep(BEFORE_RESTART);
            }
            let result = run(&task);
            move |service: &mut Self| {
                service
                    .manage
                    .running
                    .retain(|r| (r.0, r.1) != (key, number));
                if task.title().is_some() {
                    let id = format!("task-{}", task.name());
                    service.out.page(|page| page.remove("task", &id));
                }
                service.task_done(&key, number, result);
            }
        });
    }

    fn task_done(&mut self, key: &TransportId, number: u64, result: Result<String, String>) {
        let (text, error) = match result {
            Ok(text) => (text, None),
            Err(text) => {
                tracing::warn!("a task from elsewhere has failed: {text}");
                (text, Some("failed".to_owned()))
            }
        };
        let end = Some(self.manage.journal.end());
        self.say(
            key,
            &Say::Done {
                number,
                text,
                error,
                end,
            },
        );
    }

    // -- What we do elsewhere ---------------------------------------------------------------------------------------------------------

    pub(super) fn take_manageable(&mut self, key: &TransportId, what: Manageable) {
        let old = self.kept.managed.get(key);
        let team = old.and_then(|m| m.team);
        let device = match (self.peer(key), old) {
            (Some(peer), _) => peer.device,
            (None, Some(old)) if team.is_some() => old.device,
            _ => return,
        };
        let tasks = known_tasks(&what.tasks);
        if tasks.is_empty() {
            if self.kept.managed.remove(key).is_some() {
                self.manage.open.remove(key);
                self.dirty.kept = true;
                self.dirty.shown = true;
                self.dirty.network |= team.is_some();
            }
            return;
        }
        if old.is_none() && self.kept.managed.len() >= MOST_MANAGED {
            return;
        }
        let new = Managed {
            device,
            name: plain_name(&what.name),
            kind: what
                .kind
                .chars()
                .filter(char::is_ascii_lowercase)
                .take(20)
                .collect(),
            system: plain_name(&what.system),
            scripts: known_tasks(&what.scripts),
            tasks,
            team,
            since: old.map_or_else(now, |m| m.since),
            end: old.and_then(|m| m.end),
        };
        if old != Some(&new) {
            self.kept.managed.insert(*key, new);
            self.dirty.kept = true;
            self.dirty.shown = true;
        }
    }

    /// Those that we only know as someone has entered a code of ours there
    pub(super) fn managed_for_teams(&self) -> impl Iterator<Item = &TransportId> {
        let all = self.kept.managed.iter();
        all.filter(|(_, m)| m.team.is_some()).map(|(k, _)| k)
    }

    /// Whether a device that has shown its keys may be connected with us for this alone
    pub(super) fn is_for_management(&self, peer: &Peer) -> bool {
        let managed = self.kept.managed.get(&peer.transport);
        managed.is_some_and(|m| m.team.is_some() && m.device == peer.device)
            || self.groups.all.manager(peer).is_some()
    }

    pub(super) fn managed_objects(&self, all: &mut All) {
        for (key, managed) in &self.kept.managed {
            let Some(team) = managed.team.filter(|_| !managed.tasks.is_empty()) else {
                continue;
            };
            let id = managed.device.to_string();
            if self.peer(key).is_some() || all.contains_key(&id) {
                continue;
            }
            let is_there = self.lines.contains_key(key);
            let mut props = vec![
                val("name", managed.name.clone()),
                val("kind", managed.kind.clone()),
                val("system", managed.system.clone()),
                val("state", if is_there { "online" } else { "offline" }),
                val("group", team.to_string()),
                val("manage", managed.tasks.join(" ")),
                flag("managed"),
            ];
            if let Some(seen) = self.kept.seen.get(key).filter(|_| !is_there) {
                props.push(val("seen", seen.to_string()));
            }
            all.insert(id, ("linked-device", props));
        }
    }

    /// What `linked-device` has about it
    pub(super) fn manage_prop(&self, key: &TransportId) -> Option<Prop> {
        let managed = self.kept.managed.get(key)?;
        Some(val("manage", managed.tasks.join(" ")))
    }

    /// By its ID, or by its name if only one has it
    fn managed_key(&self, text: &str) -> Option<TransportId> {
        let text = text.trim();
        let all = self.kept.managed.iter();
        if let Some(id) = text
            .rsplit(':')
            .next()
            .and_then(|t| t.parse::<DeviceId>().ok())
        {
            return all.filter(|(_, m)| m.device == id).map(|(k, _)| *k).next();
        }
        let mut fitting = all.filter(|(_, m)| {
            let known = self.name_of_device(&m.device);
            let name = known.as_ref().unwrap_or(&m.name);
            !name.is_empty() && name.eq_ignore_ascii_case(text)
        });
        let only = *fitting.next()?.0;
        fitting.next().is_none().then_some(only)
    }

    pub(super) fn is_only_managed(&self, device: &DeviceId) -> bool {
        let mut all = self.kept.managed.iter();
        all.any(|(k, m)| m.team.is_some() && m.device == *device && self.peer(k).is_none())
    }

    /// The account is about to go, and with it the keys that all of this is about. Only the log stays.
    pub(super) fn end_management(&mut self) {
        let sessions: Vec<Session> = self.manage.sessions.values().copied().collect();
        for session in sessions {
            let ended = self.manage.elevations.stop(session);
            self.elevations_ended(ended.into_iter().collect());
        }
        let teams: Vec<GroupId> = self.groups.all.watched().map(Group::id).collect();
        for team in &teams {
            let to = Subject::Role(team.to_string(), Role::Administrator);
            self.grants.clear(&to, Feature::Manage);
        }
        if !teams.is_empty()
            && let Err(e) = self.store.set_grants(&self.grants)
        {
            tracing::error!("what others may do can't be saved: {e}");
        }
        self.fail_jobs(self.manage.jobs.keys().copied().collect(), "not-ready");
        for number in self.manage.setups.keys().copied().collect::<Vec<_>>() {
            self.setup_failed(number, "cancelled");
        }
        self.manage = self.manage.without_account();
        self.help = super::help::Work::default();
    }

    /// Forget one that isn't in an account that we know. False if it isn't one of those.
    pub(super) fn forget_managed(&mut self, device: &DeviceId) -> bool {
        let key = self
            .kept
            .managed
            .iter()
            .find(|(k, m)| m.team.is_some() && m.device == *device && self.peer(k).is_none())
            .map(|(k, _)| *k);
        let Some(key) = key else {
            return false;
        };
        self.kept.managed.remove(&key);
        self.manage.open.remove(&key);
        self.dirty.kept = true;
        self.dirty.shown = true;
        self.dirty.network = true;
        true
    }

    pub(super) fn manage(&mut self, seq: u64, props: &[Prop]) {
        let device = get(props, "device").unwrap_or_default().to_owned();
        let task = get(props, "task").unwrap_or_default().to_owned();
        let app = get(props, "app").unwrap_or_default().to_owned();
        self.add_job(&device, task, app, Reply::Request(seq), false);
    }

    /// `byo-devices manage` in a terminal
    pub(super) fn manage_by_command(&mut self, hello: &Hello, answer: UnboundedSender<Knocked>) {
        let arg = |name: &str| {
            let text = hello.args.get(name).and_then(Value::as_str);
            text.unwrap_or_default().to_owned()
        };
        let (task, app) = (arg("task"), arg("app"));
        self.add_job(&hello.device, task, app, Reply::Door(answer), true);
    }

    fn reply(&self, reply: Reply, result: Result<String, (&str, String)>) {
        let (text, error) = match result {
            Ok(text) => (text, None),
            Err((error, text)) => (text, Some(error.to_owned())),
        };
        match reply {
            Reply::Door(answer) => {
                let _ = answer.send(Knocked::Said { text, error });
            }
            Reply::Request(seq) => {
                let mut props: Vec<Prop> = error.map(|e| val("error", e)).into_iter().collect();
                if !text.is_empty() {
                    props.push(val("text", text));
                }
                self.respond("manage", seq, &props);
            }
        }
    }

    fn add_job(&mut self, device: &str, task: String, app: String, reply: Reply, is_command: bool) {
        let refuse = |service: &Self, reply, why| service.reply(reply, Err((why, String::new())));
        let Some(to) = self.managed_key(device) else {
            return refuse(self, reply, "not-managed");
        };
        let managed = self.kept.managed.get(&to);
        let has = |all: Option<&Vec<String>>| all.is_some_and(|a| a.contains(&task));
        if !has(managed.map(|m| &m.tasks)) {
            return refuse(self, reply, "not-managed");
        }
        if Task::parse(&task, &app).is_none() {
            return refuse(self, reply, "wrong");
        }
        let is_script = has(managed.map(|m| &m.scripts));
        if self.lines.get(&to).is_none_or(|l| l.talk.is_none()) {
            return refuse(self, reply, "offline");
        }
        if self.manage.jobs.len() >= MOST_JOBS {
            return refuse(self, reply, "busy");
        }
        // Any program could be behind a command, so a session that is open isn't enough for it.
        let is_open = is_script || (self.manage.open.contains(&to) && !is_command);
        if !is_open && !self.can_show(&to) {
            return refuse(self, reply, "no-passphrase");
        }
        let number = self.number();
        let job = Job {
            to,
            task,
            app,
            reply,
            state: State::Asks,
            since: Instant::now(),
        };
        self.manage.jobs.insert(number, job);
        match is_open {
            true => self.send_job(number),
            false => self.ask_for_session(""),
        }
    }

    /// Whether there is something to check a passphrase with: in the other device if it is ours, else here
    fn can_show(&self, to: &TransportId) -> bool {
        self.keeper_for(to).is_some()
    }

    fn is_own_device(&self, key: &TransportId) -> bool {
        self.who_is(key).is_some_and(|w| w.own)
    }

    fn keeper_for(&self, to: &TransportId) -> Option<&Keeper> {
        let device = match self.is_own_device(to) {
            true => self.peer(to)?.device,
            false => self.me(),
        };
        self.kept.remote.keepers.get(&device)
    }

    fn send_job(&mut self, number: u64) {
        let Some(job) = self.manage.jobs.get_mut(&number) else {
            return;
        };
        job.state = State::Sent;
        job.since = Instant::now();
        let say = Say::Task {
            number,
            task: job.task.clone(),
            app: job.app.clone(),
            end: self.kept.managed.get(&job.to).and_then(|m| m.end),
        };
        let to = job.to;
        self.say(&to, &say);
    }

    fn jobs_in(&self, state: State, to: Option<&TransportId>) -> Vec<u64> {
        let all = self.manage.jobs.iter();
        all.filter(|(_, j)| j.state == state && to.is_none_or(|t| j.to == *t))
            .map(|(n, _)| *n)
            .collect()
    }

    fn end_job(&mut self, number: u64, result: Result<String, (&str, String)>) {
        if let Some(job) = self.manage.jobs.remove(&number) {
            self.reply(job.reply, result);
        }
    }

    fn fail_jobs(&mut self, all: Vec<u64>, why: &str) {
        for number in all {
            self.end_job(number, Err((why, String::new())));
        }
    }

    /// One question is enough for all devices that someone has chosen.
    fn ask_for_session(&mut self, note: &str) {
        let there = self
            .questions
            .iter()
            .find(|(_, q)| matches!(q.about, About::Manage))
            .map(|(n, _)| *n);
        let question = there.unwrap_or_else(|| self.ask(About::Manage));
        self.note(question, note);
        for number in self.jobs_in(State::Asks, None) {
            if let Some(Job {
                reply: Reply::Door(answer),
                ..
            }) = self.manage.jobs.get(&number)
            {
                let _ = answer.send(Knocked::Asking);
            }
        }
    }

    /// Title of the question for the passphrase: the devices that wait for it
    pub(super) fn what_to_manage(&self) -> Option<String> {
        let jobs = self.manage.jobs.values().filter(|j| j.state == State::Asks);
        let devices: BTreeSet<TransportId> = jobs.map(|j| j.to).collect();
        let first = self.kept.managed.get(devices.first()?)?;
        Some(match devices.len() {
            1 => {
                let known = self.name_of_device(&first.device);
                tr!(
                    "Manage “{device}”?",
                    device = known.unwrap_or_else(|| first.name.clone())
                )
            }
            count => trn!("Manage {count} device?", "Manage {count} devices?", count),
        })
    }

    pub(super) fn no_session(&mut self, why: &str) {
        self.fail_jobs(self.jobs_in(State::Asks, None), why);
    }

    pub(super) fn session_typed(&mut self, typed: Zeroizing<String>) {
        let mut devices = BTreeSet::new();
        for number in self.jobs_in(State::Asks, None) {
            if let Some(job) = self.manage.jobs.get_mut(&number) {
                job.state = State::Proves;
                job.since = Instant::now();
                devices.insert(job.to);
            }
        }
        let (own, others): (Vec<_>, Vec<_>) =
            devices.into_iter().partition(|d| self.is_own_device(d));
        for key in own {
            let showing = Showing {
                typed: Some(typed.clone()),
                proving: None,
            };
            self.manage.proofs.insert(key, showing);
            let feature = Feature::Manage;
            self.say(&key, &Say::Begin { feature });
        }
        if !others.is_empty() {
            self.check_here(typed, others);
        }
    }

    /// Whoever sits here has to know our own passphrase before they manage the devices of others.
    fn check_here(&mut self, typed: Zeroizing<String>, devices: Vec<TransportId>) {
        let me = self.me();
        let context = Context {
            asking: me,
            checking: me,
            feature: Feature::Manage,
            channel: [0; 32],
        };
        let keeper = self.kept.remote.keepers.get(&me).cloned();
        let (Some(keeper), Some(account)) = (keeper, self.account()) else {
            return self.session_refused(&devices);
        };
        let begun = Check::begin(&keeper, context.clone(), &mut self.kept.tries, now());
        self.dirty.kept = true;
        self.save();
        let Ok((check, message)) = begun else {
            return self.session_refused(&devices);
        };
        self.manage.check = Some(check);
        self.work(move || {
            let shown = Prove::begin(context, &message).and_then(|p| p.enter(&typed, &account));
            move |service: &mut Self| {
                let check = service.manage.check.take();
                let is_right = match (check, shown) {
                    (Some(check), Ok((_, message))) => {
                        check.message(&mut service.kept.tries, &message).is_ok()
                    }
                    _ => false,
                };
                service.dirty.kept = true;
                if !is_right {
                    return service.session_refused(&devices);
                }
                for key in devices {
                    service.say(&key, &Say::Manage);
                }
            }
        });
    }

    /// The first message of the check in a device of ours
    pub(super) fn prove_for_session(&mut self, key: &TransportId, data: &[u8]) {
        let typed = self.manage.proofs.get_mut(key).and_then(|s| s.typed.take());
        let context = self.context(key, Feature::Manage, true);
        let (Some(typed), Some(context), Some(account)) = (typed, context, self.account()) else {
            return;
        };
        let Ok(prove) = Prove::begin(context, data) else {
            return self.session_refused(&[*key]);
        };
        let key = *key;
        self.work(move || {
            let result = prove.enter(&typed, &account);
            move |service: &mut Self| {
                let Some(showing) = service.manage.proofs.get_mut(&key) else {
                    return;
                };
                match result {
                    Ok((proving, data)) => {
                        showing.proving = Some(proving);
                        service.say(&key, &Say::Prove { data });
                    }
                    Err(_) => service.session_refused(&[key]),
                }
            }
        });
    }

    pub(super) fn session_proven(&mut self, key: &TransportId, data: &[u8]) {
        let proving = self.manage.proofs.remove(key).and_then(|s| s.proving);
        match proving.map(|p| p.message(data)) {
            Some(Ok(())) => self.session_open(key),
            // That isn't the device that it says it is.
            _ => self.fail_jobs(self.jobs_in(State::Proves, Some(key)), "failed"),
        }
    }

    /// The answer of someone else's device
    pub(super) fn managing(&mut self, key: &TransportId, error: Option<&str>) {
        // Our own ones say it with a proof.
        if self.is_own_device(key) && error.is_none() {
            return;
        }
        match error {
            None => self.session_open(key),
            Some(_) => self.fail_jobs(self.jobs_in(State::Proves, Some(key)), "not-managed"),
        }
    }

    fn session_open(&mut self, key: &TransportId) {
        let all = self.jobs_in(State::Proves, Some(key));
        if all.is_empty() {
            return;
        }
        self.manage.open.insert(*key);
        for number in all {
            self.send_job(number);
        }
    }

    /// The passphrase was wrong.
    pub(super) fn session_refused(&mut self, devices: &[TransportId]) {
        let mut is_waiting = false;
        for key in devices {
            self.manage.proofs.remove(key);
            for number in self.jobs_in(State::Proves, Some(key)) {
                if let Some(job) = self.manage.jobs.get_mut(&number) {
                    job.state = State::Asks;
                    is_waiting = true;
                }
            }
        }
        if is_waiting {
            self.ask_for_session(tr!(
                "The passphrase is incorrect, or was entered incorrectly too many times."
            ));
        }
    }

    pub(super) fn job_began(&mut self, key: &TransportId, number: u64, is_changed: bool) {
        let job = self.manage.jobs.get_mut(&number);
        let Some(job) = job.filter(|j| j.to == *key && j.state == State::Sent) else {
            return;
        };
        job.state = State::Runs;
        job.since = Instant::now();
        if is_changed {
            let name = self.name_of_managed(key);
            self.notify(
                &tr!("The log of “{name}” was changed", name),
                tr!(
                    "It says who has managed that device. Someone there may have removed something."
                ),
            );
        }
    }

    fn name_of_managed(&self, key: &TransportId) -> String {
        let managed = self.kept.managed.get(key);
        let known = managed.and_then(|m| self.name_of_device(&m.device));
        known
            .or_else(|| managed.map(|m| m.name.clone()))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| tr!("Unnamed Device").into())
    }

    pub(super) fn job_done(
        &mut self,
        key: &TransportId,
        number: u64,
        text: &str,
        error: Option<&str>,
        end: Option<(u64, OpHash)>,
    ) {
        let is_ours = |j: &&mut Job| j.to == *key && matches!(j.state, State::Sent | State::Runs);
        let Some(job) = self.manage.jobs.get_mut(&number).filter(is_ours) else {
            return;
        };
        if error == Some("session") {
            // It was over there, such as after 15 minutes.
            self.manage.open.remove(key);
            job.state = State::Asks;
            if self.can_show(key) {
                return self.ask_for_session("");
            }
            return self.end_job(number, Err(("no-passphrase", String::new())));
        }
        if let (Some(end), Some(managed)) = (end, self.kept.managed.get_mut(key)) {
            managed.end = Some(end);
            self.dirty.kept = true;
        }
        let is_fine = |c: &char| *c == '\n' || *c == '\t' || !c.is_control();
        let mut text: String = text.chars().filter(is_fine).collect();
        let mut most = text.len().min(LARGEST_TEXT);
        while !text.is_char_boundary(most) {
            most -= 1;
        }
        text.truncate(most);
        let known = ["busy", "failed", "not-managed", "wrong"];
        match error {
            None => self.end_job(number, Ok(text)),
            Some(error) => {
                let error = known.into_iter().find(|k| *k == error).unwrap_or("failed");
                self.end_job(number, Err((error, text)));
            }
        }
    }

    /// The connection is gone.
    pub(super) fn lost_management(&mut self, key: &TransportId) {
        if let Some(session) = self.manage.sessions.get(key).copied() {
            let ended = self.manage.elevations.closed(session);
            self.elevations_ended(ended.into_iter().collect());
        }
        self.manage.open.remove(key);
        self.manage.proofs.remove(key);
        let all: Vec<u64> = self
            .manage
            .jobs
            .iter()
            .filter(|(_, j)| j.to == *key)
            .map(|(n, _)| *n)
            .collect();
        for number in all {
            // That is what it looks like.
            let has_restarted = self
                .manage
                .jobs
                .get(&number)
                .is_some_and(|j| j.state == State::Runs && j.task == "restart");
            match has_restarted {
                true => self.end_job(number, Ok(String::new())),
                false => self.end_job(number, Err(("interrupted", String::new()))),
            }
        }
        if self.manage.jobs.values().all(|j| j.state != State::Asks) {
            self.end_questions(|a| matches!(a, About::Manage));
        }
    }

    pub(super) fn tick_management(&mut self) {
        let is_late = |job: &Job| match job.state {
            // The question ends by itself.
            State::Asks => false,
            State::Proves => job.since.elapsed() > PROVING,
            State::Sent => job.since.elapsed() > BEGIN,
            State::Runs => job.since.elapsed() > LONGEST,
        };
        let is_gone = |job: &Job| matches!(&job.reply, Reply::Door(answer) if answer.is_closed());
        let jobs = self.manage.jobs.iter();
        let over: Vec<u64> = jobs
            .filter(|(_, j)| is_late(j) || is_gone(j))
            .map(|(n, _)| *n)
            .collect();
        self.fail_jobs(over, "timeout");
        if self.manage.jobs.values().all(|j| j.state != State::Asks) {
            self.end_questions(|a| matches!(a, About::Manage));
        }
        let setups = self.manage.setups.iter();
        let slow = setups.filter(|(_, s)| s.offer.is_none() && s.since.elapsed() > PROVING);
        for number in slow.map(|(n, _)| *n).collect::<Vec<_>>() {
            self.setup_failed(number, "offline");
        }
    }

    pub(super) fn tidy_management(&mut self) {
        let time = now();
        self.kept.to_manage.retain(|_, until| *until > time);
        let is_waiting = |m: &Managed| time.saturating_sub(m.since) < UNKNOWN;
        self.kept
            .managed
            .retain(|_, m| !m.tasks.is_empty() || is_waiting(m));
        self.manage.codes.tidy(time);
        self.save_codes();
    }

    /// Whether a device could show one of our codes, also once more if it didn't get the answer
    pub(super) fn has_codes(&self) -> bool {
        let mut managed = self.kept.managed.values();
        self.manage.codes.open() > 0 || managed.any(|m| m.team.is_some() && m.tasks.is_empty())
    }

    // -- Codes of a team ---------------------------------------------------------------------------------------------------------------

    fn save_codes(&self) {
        if let Err(e) = self.store.set_codes(&self.manage.codes) {
            tracing::error!("codes for new devices can't be saved: {e}");
        }
    }

    pub(super) fn setup_code(&mut self, props: &[Prop]) -> Answered {
        if !self.is_ready() || self.kept.is_paused {
            return Err("not-ready");
        }
        let account = self.account().ok_or("not-ready")?;
        let id = self.group_id(props).ok_or("unknown")?;
        let group = self.groups.all.get(&id).ok_or("unknown")?;
        let me = Me {
            keys: &self.keys,
            account,
        };
        let (meeting, time) = (self.meeting(), now());
        let until = time + enroll::LONGEST;
        let code = self
            .manage
            .codes
            .invite(me, group, &meeting, until, time)
            .map_err(|e| match e {
                byo_link::Error::NotAllowed(_) => "not-allowed",
                e => word(&e),
            })?;
        self.save_codes();
        self.dirty.network = true;
        Ok(vec![val("code", code), val("until", until.to_string())])
    }

    /// A device that is set up shows one of our codes.
    pub(super) fn code_shown(&mut self, peer: &Peer, proof: &Proof) -> Entered {
        let Some(account) = self.account() else {
            return Entered::No("failed".into());
        };
        let me = Me {
            keys: &self.keys,
            account,
        };
        let entered = self
            .manage
            .codes
            .enter(me, &self.groups.all, peer, proof, now());
        self.save_codes();
        let team = match entered {
            Ok(team) if team.len() <= LARGEST_TEAM => team,
            Ok(_) => return Entered::No("failed".into()),
            Err(e) => return Entered::No(word(&e).into()),
        };
        let id = self.groups.all.iter().find(|g| g.to_bytes() == team);
        let Some(id) = id.map(Group::id) else {
            return Entered::No("failed".into());
        };
        if self.kept.managed.len() >= MOST_MANAGED {
            return Entered::No("busy".into());
        }
        // It isn't shown before someone there has agreed, as it says nothing about itself until then.
        let managed = Managed {
            device: peer.device,
            name: String::new(),
            kind: String::new(),
            system: String::new(),
            tasks: Vec::new(),
            scripts: Vec::new(),
            team: Some(id),
            since: now(),
            end: None,
        };
        self.kept.managed.insert(peer.transport, managed);
        self.dirty.kept = true;
        self.dirty.network = true;
        Entered::Setup { team }
    }

    /// Someone has entered the code of a team here.
    pub(super) fn enter_setup_code(&mut self, seq: u64, props: &[Prop]) {
        const KIND: &str = "allow-management";
        let code = get(props, "code").unwrap_or_default().trim();
        let setup = match Setup::parse(code, now()) {
            Ok(setup) => setup,
            Err(e) => return self.fail(KIND, seq, word(&e)),
        };
        let to = setup.meeting.key;
        let why = match () {
            () if self.kept.is_paused => Some("not-ready"),
            () if !self.may_decide_about_managers() => Some("not-allowed"),
            () if to == self.keys.transport.id() => Some("self"),
            () if self.manage.setups.len() >= MOST_SETUPS => Some("busy"),
            () => None,
        };
        if let Some(why) = why {
            return self.fail(KIND, seq, why);
        }
        let places = Places {
            relay: setup.meeting.relay.clone(),
            addresses: setup.meeting.addresses.clone(),
        };
        let number = self.number();
        let entering = Entering {
            seq,
            setup,
            since: Instant::now(),
            offer: None,
        };
        self.manage.setups.insert(number, entering);
        // The endpoint has to be there before it can connect.
        self.set_up();
        let (stream, held) = self.outside.net.visit(to, places, Header::new(None, PAIR));
        let what = What::Visit(number);
        self.streams.insert(
            stream,
            Stream {
                peer: to,
                held,
                what,
            },
        );
    }

    pub(super) fn setup_started(&mut self, number: u64, stream: u64, key: &TransportId) {
        let (Some(entering), Some(host)) =
            (self.manage.setups.get(&number), self.strangers.get(key))
        else {
            return self.setup_failed(number, "failed");
        };
        let proof = entering.setup.proof(&self.keys, host).map_err(|e| word(&e));
        let enter = proof.map(|proof| Enter {
            proof,
            is_setup: true,
        });
        match enter.and_then(|e| serde_json::to_vec(&e).map_err(|_| "failed")) {
            Ok(data) => self.send(stream, data),
            Err(why) => self.setup_failed(number, why),
        }
    }

    pub(super) fn setup_said(&mut self, number: u64, key: &TransportId, data: &[u8]) {
        let host = self.strangers.get(key);
        let (Some(entering), Some(host)) = (self.manage.setups.get_mut(&number), host) else {
            return;
        };
        if entering.offer.is_some() {
            return;
        }
        let team = match serde_json::from_slice(data) {
            Ok(Entered::Setup { team }) => team,
            Ok(Entered::No(why)) => {
                let known = ["expired", "used", "wrong", "busy"];
                let why = known.into_iter().find(|k| *k == why).unwrap_or("failed");
                return self.setup_failed(number, why);
            }
            _ => return self.setup_failed(number, "failed"),
        };
        match entering.setup.finish(host, &team) {
            Ok(offer) => entering.offer = Some(offer),
            Err(e) => return self.setup_failed(number, word(&e)),
        }
        self.end_visit(number);
        self.ask_in_person(InPerson::Team { number });
    }

    fn end_visit(&mut self, number: u64) {
        self.streams
            .retain(|_, s| !matches!(s.what, What::Visit(n) if n == number));
    }

    pub(super) fn setup_failed(&mut self, number: u64, why: &str) {
        self.end_visit(number);
        if let Some(entering) = self.manage.setups.remove(&number) {
            self.fail("allow-management", entering.seq, why);
            self.dirty.network = true;
        }
    }

    pub(super) fn offered_team(&self, number: u64) -> Option<String> {
        let offer = self.manage.setups.get(&number)?.offer.as_ref()?;
        Some(offer.group.state().name.clone())
    }

    /// Someone here has agreed that this team manages the device.
    pub(super) fn team_agreed(&mut self, number: u64) {
        let Some(entering) = self.manage.setups.remove(&number) else {
            return;
        };
        let Entering {
            seq, setup, offer, ..
        } = entering;
        let Some(offer) = offer else {
            return self.fail("allow-management", seq, "failed");
        };
        let (grant, id) = (offer.grant(), offer.group.id());
        let saved = self.store.set_watched(&id, Some(&offer.group));
        if let Err(e) = saved {
            tracing::error!("a team can't be saved: {e}");
            return self.fail("allow-management", seq, "failed");
        }
        if let Err(e) = self.groups.all.watch(offer.group) {
            return self.fail("allow-management", seq, word(&e));
        }
        // Where it was just now
        let found = self.kept.places.entry(setup.meeting.key).or_default();
        found.relay = setup.meeting.relay.or(found.relay.take());
        found.addresses = setup.meeting.addresses;
        self.dirty.kept = true;
        self.let_manage(grant);
        self.respond("allow-management", seq, &[]);
    }

    /// First thing on a connection with someone who only manages this device, or whose device we only manage
    pub(super) fn greet_team(&self, key: &TransportId) {
        if self.watcher(key).is_none() {
            return;
        }
        // Who is an administrator may have changed.
        for group in self.groups.all.watched() {
            self.say(key, &Say::Group(Sync::heads(group)));
        }
        self.say_manageable(key);
    }

    /// The log of a team that manages a device, but doesn't have it as a member. False if it isn't about one of those.
    pub(super) fn team_synced(&mut self, key: &TransportId, sync: &Sync) -> bool {
        let id = *sync.group();
        match sync {
            Sync::Heads { heads, .. } => {
                let team = self.kept.managed.get(key).and_then(|m| m.team);
                let Some(group) = self.groups.all.get(&id).filter(|_| team == Some(id)) else {
                    return false;
                };
                if group.heads() != *heads {
                    for part in Sync::answers_own(group, heads) {
                        self.say(key, &Say::Group(part));
                    }
                }
                true
            }
            Sync::Operations { .. } => {
                let group = self.groups.all.watched().find(|g| g.id() == id).cloned();
                let Some(mut group) = group.filter(|_| self.watcher(key).is_some()) else {
                    return false;
                };
                let is_new = sync.take(&mut group).is_ok_and(|r| r.new > 0);
                if is_new {
                    if let Err(e) = self.store.set_watched(&id, Some(&group)) {
                        tracing::error!("a team can't be saved: {e}");
                    }
                    if let Err(e) = self.groups.all.watch(group) {
                        tracing::error!("a team can't be changed: {e}");
                    }
                    self.dirty.network = true;
                    self.review();
                    self.say_manageable(key);
                }
                // The same one can also be a group of ours.
                self.groups.all.get(&id).is_none()
            }
        }
    }

    /// What someone says of whom we know nothing else
    pub(super) fn team_said(&mut self, key: &TransportId, what: Say) {
        if let Say::Group(sync) = &what {
            self.team_synced(key, sync);
            return;
        }
        let is_managed = self.kept.managed.get(key).is_some_and(|m| m.team.is_some());
        if self.watcher(key).is_some() || is_managed {
            self.management_said(key, what);
        }
    }

    /// Everything here looks by itself whether that one may say it.
    pub(super) fn management_said(&mut self, key: &TransportId, what: Say) {
        match what {
            Say::Manageable(what) => self.take_manageable(key, what),
            Say::Manage => self.management_wanted(key),
            Say::Managing { error } => self.managing(key, error.as_deref()),
            Say::Task {
                number,
                task,
                app,
                end,
            } => self.task_wanted(key, number, &task, &app, end),
            Say::Began { number, is_changed } => self.job_began(key, number, is_changed),
            Say::Done {
                number,
                text,
                error,
                end,
            } => self.job_done(key, number, &text, error.as_deref(), end),
            _ => {}
        }
    }

    // -- The device of a child -------------------------------------------------------------------------------------------------------------

    /// The adult who sets it up wants to manage it.
    pub(super) fn want_to_manage(&mut self, child: &AccountId) {
        self.kept.to_manage.insert(*child, now() + RAISED);
        self.dirty.kept = true;
        for key in self.talking() {
            self.greet_child(&key);
        }
    }

    pub(super) fn greet_child(&self, key: &TransportId) {
        let Some(who) = self.who_is(key).filter(|w| !w.own) else {
            return;
        };
        let until = self.kept.to_manage.get(&who.person);
        if until.is_some_and(|u| *u > now()) {
            self.say(key, &Say::WantManage);
        }
    }

    pub(super) fn adult_offers(&mut self, who: &Who) {
        self.manage.offered = Some(who.person);
        self.ask_child_to_be_managed();
    }

    /// This device was just set up for a child.
    pub(super) fn raised_by(&mut self, adult: Option<AccountId>) {
        self.kept.raised = Some(Raising {
            by: adult,
            until: now() + RAISED,
        });
        self.dirty.kept = true;
        self.ask_child_to_be_managed();
    }

    /// Only once, and only by whoever has set it up, while they are most likely still here
    fn ask_child_to_be_managed(&mut self) {
        let raised = self.kept.raised.as_ref();
        let by = raised.filter(|r| r.until > now()).and_then(|r| r.by);
        let Some(adult) = by.filter(|by| self.manage.offered == Some(*by)) else {
            return;
        };
        self.kept.raised = None;
        self.manage.offered = None;
        self.dirty.kept = true;
        self.ask_in_person(InPerson::Raised { adult });
    }

    pub(super) fn child_agreed(&mut self, adult: &AccountId) {
        let to = Subject::Person(*adult);
        self.let_manage(Grant::new(to, Feature::Manage, Answer::Always));
    }
}

/// How many bytes of an answer we pass on, so that it always fits into a message to a program
const LARGEST_TEXT: usize = 30 << 10;

#[cfg(test)]
mod tests {
    use super::*;

    fn line(journal: &mut Journal, session: u64, did: Did) {
        let who = (DeviceId([1; 32]), AccountId([2; 32]));
        let time = 1000 + session;
        let _ = journal.add(time, session, who, "Sam", did).unwrap();
    }

    #[test]
    fn the_log_for_people() {
        let mut journal = Journal::default();
        let began = |management| Did::Began {
            management,
            by: None,
        };
        let task = |task: &str, about: &str| Did::Task {
            task: task.into(),
            about: about.into(),
        };
        line(&mut journal, 1, began(true));
        line(&mut journal, 1, task("restart", ""));
        line(&mut journal, 2, began(false));
        line(&mut journal, 1, task("install", "org.gnome.Maps"));
        line(&mut journal, 1, Did::Ended { why: "time".into() });
        let shown = sessions(&journal);
        assert_eq!(
            shown,
            json!([
                { "who": "Sam", "time": 1002, "did": ["Got administrator access"] },
                { "who": "Sam", "time": 1001, "did": ["Restarted", "Installed “org.gnome.Maps”"] },
            ])
        );
        assert_eq!(sessions(&Journal::default()), json!([]));
    }

    #[test]
    fn ids_and_names_of_tasks() {
        let to = Subject::Role("band".into(), Role::Administrator);
        assert_eq!(object_id(&to), "manager-group-band-administrator");
        let said = ["restart", "rm", "status", "status"].map(str::to_owned);
        assert_eq!(known_tasks(&said), ["status", "restart"]);
        for name in TASKS {
            assert!(Task::parse(name, "org.x.a").is_some(), "{name}");
        }
        let mut work = Work::default();
        assert!(work.new_session() < work.new_session());
    }
}
