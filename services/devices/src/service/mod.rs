//! The thread that knows everything: who we are, who others are, what they may do, and what is going on. It never waits. What
//! takes long is done by [`Service::work`], which comes back with what to do next.

mod around;
mod back;
mod backups;
mod grants;
mod groups;
mod help;
mod leaving;
mod letters;
mod lost;
mod manage;
mod networks;
mod objects;
mod pair;
mod passes;
mod questions;
mod remote;
mod requests;
mod streams;
mod talk;
#[cfg(test)]
mod tests;
mod waits;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::out::{SharedOut, val};
use byo_kit::tr;
use byo_kit::web::Fetch;
use byo_link::account::{Info, Log};
use byo_link::channel::Peer;
use byo_link::grants::{Answer, Feature, Grants, Membership, Who};
use byo_link::keys::{DeviceKeys, RecoveryKey};
use byo_link::people::{People, PersonState};
use byo_link::visit::guest::Guests;
use byo_link::{AccountId, DeviceId, GroupId, TransportId, prekeys};
use byo_peers::wire::Peer as Shown;

use crate::clock;
use crate::net::{Event, Near, Net, Places, Route, Setup, api};
use crate::store::{Kept, Store};
use crate::tasks::Task;

pub(crate) const LINK: &str = "link";
/// What others have that we look at
const OBSERVED: [&str; 4] = ["app", "lock", "network", "opener"];
/// How often our server is asked for new things at least, and how long to wait after it couldn't be reached
const PAUSES: [u64; 6] = [2, 5, 15, 60, 300, 900];
/// How long people can see us in the local network
const DAY: u64 = 86_400;

type Then = Box<dyn FnOnce(&mut Service) + Send>;
type Heard = Box<dyn FnOnce(&mut Service, Result<api::Reply, api::Trouble>) + Send>;

pub enum Input {
    Commands(Vec<Command>),
    Net(Event),
    /// Something that took longer is done.
    Then(Then),
    /// `true` before the computer sleeps, with something to tell once others know, and `false` after it
    Sleep(bool, Sender<()>),
    End,
}

/// What can't be done in tests
pub struct Outside {
    pub net: Net,
    pub inputs: Sender<Input>,
    pub info: Info,
    /// Where the socket is, and the files for `byo-devices-pipe`
    pub folder: PathBuf,
    pub pipe: PathBuf,
    /// Websites are only asked about servers and addresses.
    pub web: Arc<dyn Fetch + Send + Sync>,
    /// Whether that is the password of this person on this computer. An error says why nobody can know.
    pub password: Arc<dyn Fn(&str) -> Result<bool, String> + Send + Sync>,
    /// Whether a program was started by someone who is here
    pub is_here: Arc<dyn Fn(crate::net::From) -> bool + Send + Sync>,
    /// What someone who manages this device can have it do, and how that is done
    pub offered: Vec<&'static str>,
    pub tasks: Arc<dyn Fn(&Task) -> Result<String, String> + Send + Sync>,
    /// Whether this person can change the whole computer
    pub is_administrator: bool,
    /// Whether devices that know this one can find it in the local network. Only tests don't want that.
    pub is_findable: bool,
    /// Only this address, for tests
    pub bind: Option<SocketAddr>,
}

/// A connection with a device that we know
struct Line {
    binding: [u8; 32],
    route: Option<Route>,
    /// The stream in which the devices themselves talk
    talk: Option<u64>,
    /// When to open it again, as it has ended although they are still connected
    again: Option<Instant>,
    /// What we have sent last there, so that both don't go on telling each other the same
    sent: BTreeMap<AccountId, Heads>,
    /// The same for groups
    groups: BTreeMap<GroupId, Heads>,
    /// What we had and what they had when we have last told them about it in answer to theirs
    answered: BTreeMap<AccountId, (Heads, Heads)>,
    answered_groups: BTreeMap<GroupId, (Heads, Heads)>,
}

type Heads = Vec<byo_link::OpHash>;

pub struct Service {
    out: SharedOut,
    outside: Outside,
    store: Store,
    keys: DeviceKeys,
    log: Option<Log>,
    people: People,
    grants: Grants,
    kept: Kept,
    recovery: Option<RecoveryKey>,
    prekeys: prekeys::Store,
    dirty: Dirty,
    tree: ObjectTree,
    /// The apps with our pages that are open
    apps: BTreeSet<String>,
    /// What others see of us
    shown: BTreeMap<String, (&'static str, Vec<Prop>)>,
    /// What we have asked the orchestrator, by the number of the question
    pipes: HashMap<u64, u64>,
    lines: BTreeMap<TransportId, Line>,
    asleep: BTreeSet<TransportId>,
    /// Who strangers are, once they have shown it
    strangers: BTreeMap<TransportId, Peer>,
    streams: BTreeMap<u64, streams::Stream>,
    /// What programs may open or offer, by the word that they got for it
    tokens: HashMap<String, streams::Token>,
    /// Services that programs have here, with the features that lead to them
    served: BTreeMap<String, Vec<Feature>>,
    /// The ones that are connected
    serving: BTreeSet<String>,
    /// When something was allowed that has to be allowed each time
    recent: BTreeMap<(DeviceId, Feature), Instant>,
    uses: Vec<(DeviceId, Feature, u64)>,
    /// Who wasn't let in: a number, the device, for what and when
    refusals: Vec<(u64, DeviceId, Feature, u64)>,
    questions: BTreeMap<u64, questions::Question>,
    /// What notifications open, by their number
    told: BTreeMap<u64, String>,
    remote: remote::Work,
    invites: BTreeMap<u64, pair::Invite>,
    nearby: BTreeMap<TransportId, pair::Nearby>,
    /// Our own addresses
    here: Places,
    server: ServerState,
    waiting: HashMap<u64, Heard>,
    back: back::Work,
    backups: backups::Work,
    leaving: leaving::Work,
    lost: lost::Work,
    groups: groups::Work,
    guests: Guests,
    passes: passes::Work,
    manage: manage::Work,
    help: help::Work,
    /// Until when anyone nearby can send something
    receiving: Option<u64>,
    /// Until when others can see us
    visible: Option<u64>,
    /// Nobody was asked yet whether large things may use this network, or what they have said
    metered: Option<bool>,
    /// Whether someone has turned on that other devices show our notifications. Until that is known, they get none.
    gives_notifications: bool,
    next: u64,
    seq: u64,
    grants_time: Option<std::time::SystemTime>,
    last_day: u64,
    last_look: Instant,
}

#[derive(Default)]
struct Dirty {
    kept: bool,
    log: bool,
    notes: bool,
    people: BTreeSet<AccountId>,
    groups: BTreeSet<GroupId>,
    prekeys: bool,
    shown: bool,
    network: bool,
}

#[derive(Default)]
struct ServerState {
    is_there: bool,
    is_denied: bool,
    /// That is because there was no invitation, or a wrong one.
    is_uninvited: bool,
    /// Whether there is a question for new messages on its way
    is_asking: bool,
    failures: usize,
    again: Option<Instant>,
    /// Someone wants to get back in to our account: until when they wait
    recovering: Option<api::Recovering>,
    /// What it has of ours: the heads of the log
    has: Option<Vec<byo_link::OpHash>>,
    guests: Vec<TransportId>,
    /// It is an older one, which always waits for the same time before someone gets back in.
    has_fixed_wait: bool,
}

pub(crate) fn now() -> u64 {
    clock::wall() / 1000
}

impl Service {
    pub fn new(out: SharedOut, store: Store, outside: Outside) -> std::io::Result<Self> {
        let there = store.load()?;
        let mut groups = groups::Work::new(there.log.as_ref().map(Log::account), there.groups);
        for group in there.watched {
            if let Err(e) = groups.all.watch(group) {
                tracing::error!("a team that manages this device can't be read: {e}");
            }
        }
        let (journal, is_changed) = store.journal(there.kept.journal_before);
        let mut service = Self {
            out,
            outside,
            store,
            keys: there.keys,
            log: there.log,
            people: there.people,
            grants: there.grants,
            kept: there.kept,
            recovery: there.recovery,
            prekeys: there.prekeys,
            dirty: Dirty {
                shown: true,
                network: true,
                ..Dirty::default()
            },
            tree: ObjectTree::new(),
            apps: BTreeSet::new(),
            shown: BTreeMap::new(),
            pipes: HashMap::new(),
            lines: BTreeMap::new(),
            asleep: BTreeSet::new(),
            strangers: BTreeMap::new(),
            streams: BTreeMap::new(),
            tokens: HashMap::new(),
            served: BTreeMap::new(),
            serving: BTreeSet::new(),
            recent: BTreeMap::new(),
            uses: Vec::new(),
            refusals: Vec::new(),
            questions: BTreeMap::new(),
            told: BTreeMap::new(),
            remote: remote::Work::default(),
            invites: BTreeMap::new(),
            nearby: BTreeMap::new(),
            here: Places::default(),
            server: ServerState::default(),
            waiting: HashMap::new(),
            back: back::Work::default(),
            backups: backups::Work::default(),
            leaving: leaving::Work::default(),
            lost: lost::Work::default(),
            groups,
            guests: Guests::default(),
            passes: passes::Work::default(),
            manage: manage::Work::new(journal, there.codes),
            help: help::Work::default(),
            receiving: None,
            visible: None,
            metered: None,
            gives_notifications: false,
            next: 0,
            seq: 0,
            grants_time: None,
            last_day: 0,
            last_look: Instant::now(),
        };
        service.grants_time = service.time_of_grants();
        service.look_for_removed();
        service.drop_helpers();
        if is_changed {
            service.kept.journal_before = None;
            service.dirty.kept = true;
            service.notify(
                tr!("The log of who has managed this device was changed"),
                tr!("Someone may have removed something. A new log was started, and the old one was kept."),
            );
        }
        service.out.batch(|em| {
            em.observe_many(&OBSERVED)?;
            em.upsert(LINK, LINK, &[])?;
            let props = [
                val("domain", "together"),
                val("key", "notifications"),
                val("default", "false"),
            ];
            em.upsert("setting", "gives-notifications", &props)
        });
        service.after();
        Ok(service)
    }

    /// Nobody sees anything of us any more, and another one can begin anew in this program. What there was is in files.
    pub fn end(&mut self) {
        self.out.page(|page| {
            for (id, (kind, _)) in std::mem::take(&mut self.shown) {
                page.remove(kind, &id);
            }
        });
        self.out.batch(|em| {
            em.destroy("setting", "gives-notifications")?;
            em.destroy(LINK, LINK)?;
            em.unobserve_many(&OBSERVED)
        });
    }

    // -- What comes in -----------------------------------------------------------------------------------

    pub fn hear(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                // The language may be another one.
                if byo_kit::formats::is_new(&commands) {
                    self.dirty.shown = true;
                    self.questions.keys().for_each(|q| self.draw_question(*q));
                }
                self.commands(commands);
            }
            Input::Net(event) => self.event(event),
            Input::Then(then) => then(self),
            Input::Sleep(true, done) => {
                self.outside.net.sleep();
                let _ = done.send(());
            }
            Input::Sleep(false, _) => self.outside.net.wake(),
            Input::End => {}
        }
        self.after();
    }

    /// At least every second
    pub fn tick(&mut self) {
        let time = now();
        if self.visible.is_some_and(|v| v <= time) {
            self.visible = None;
            self.dirty.network = true;
            self.dirty.shown = true;
        }
        self.tick_talks();
        self.tick_invites();
        self.tick_questions();
        self.tick_remote();
        self.tick_server();
        self.tick_back();
        self.tick_backups();
        self.tick_leaving();
        self.tick_lost();
        self.tick_around();
        self.tick_groups();
        self.tick_management();
        self.tick_help();
        if self.last_look.elapsed() > Duration::from_secs(2) {
            self.last_look = Instant::now();
            self.look_at_grants();
        }
        // The clock can also go back.
        if self.last_day.abs_diff(time) >= DAY {
            self.last_day = time;
            self.daily();
        }
        self.after();
    }

    fn daily(&mut self) {
        let time = now();
        self.kept.allowed.retain(|_, until| *until > time);
        self.tidy_lost();
        self.tidy_groups();
        self.tidy_management();
        self.dirty.kept = true;
        self.review();
        if self.is_ready() {
            self.refill_prekeys(false);
        }
    }

    fn commands(&mut self, commands: Vec<Command>) {
        self.tree.apply(&commands, str::to_owned, |_, _| ());
        self.follow_apps();
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => self.pressed(kind.as_str(), seq, &id, &props),
                Command::Request {
                    kind,
                    seq,
                    targets,
                    props,
                } => {
                    let kind = kind.as_str().to_owned();
                    match &*kind {
                        "decide" => {
                            let id = targets.first().map(ToString::to_string);
                            self.decided(seq, &id.unwrap_or_default(), &props);
                        }
                        _ => self.request(&kind, seq, &props),
                    }
                }
                Command::Message { kind, props, .. } => {
                    let kind = kind.as_str().to_owned();
                    self.message(&kind, &props);
                }
                Command::Response { seq, props, .. } => self.pipe_started(seq, &props),
                Command::Upsert { kind, .. }
                | Command::Patch { kind, .. }
                | Command::Destroy { kind, .. }
                    if &*kind == "network" =>
                {
                    self.network_changed();
                }
                _ => {}
            }
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Addresses { relay, addresses } => {
                self.here = Places { relay, addresses };
                self.greet_all();
            }
            Event::Port(port) => {
                self.dirty.kept |= self.kept.port != Some(port);
                self.kept.port = Some(port);
            }
            Event::Relay {
                is_there,
                is_denied,
            } => {
                self.server.is_there = is_there;
                self.server.is_denied = is_denied;
                if is_there {
                    self.server.again = None;
                    self.server.failures = 0;
                }
                self.dirty.shown = true;
            }
            Event::Trouble(why) => tracing::warn!("there are no connections: {why}"),
            Event::Channel(channel) => self.channel(channel),
            Event::Up { peer, binding } => self.up(peer, binding),
            Event::Down { peer, is_asleep } => self.down(peer, is_asleep),
            Event::Route { peer, route } => {
                if let Some(line) = self.lines.get_mut(&peer) {
                    line.route = Some(route);
                    self.dirty.shown = true;
                }
            }
            Event::Near {
                peer,
                addresses,
                about,
            } => self.near(peer, addresses, about.as_deref()),
            Event::Far(peer) => {
                self.nearby.remove(&peer);
                self.dirty.shown = true;
            }
            Event::Asked(asked) => self.asked(asked),
            Event::Started(stream) => self.started(stream),
            Event::Said { stream, data } => self.said(stream, &data),
            Event::Ended { stream, why } => self.ended(stream, why.as_ref()),
            Event::Knock(knock) => self.knock(knock),
            Event::Serving { service, is_there } => {
                match is_there {
                    true => self.serving.insert(service),
                    false => self.serving.remove(&service),
                };
                self.greet_all();
                self.dirty.shown = true;
            }
            Event::Answered { tag, answer } => {
                if let Some(heard) = self.waiting.remove(&tag) {
                    heard(self, answer);
                }
            }
        }
    }

    // -- What goes out -----------------------------------------------------------------------------------

    /// Do something on another thread, and then what it returns on this one.
    fn work<F, G>(&self, work: F)
    where
        F: FnOnce() -> G + Send + 'static,
        G: FnOnce(&mut Service) + Send + 'static,
    {
        let inputs = self.outside.inputs.clone();
        std::thread::spawn(move || {
            let then = work();
            let _ = inputs.send(Input::Then(Box::new(then)));
        });
    }

    fn ask_server(
        &mut self,
        server: api::Address,
        request: api::Request,
        then: impl FnOnce(&mut Service, Result<api::Reply, api::Trouble>) + Send + 'static,
    ) {
        if !self.is_ready() && self.back.begin_asking(&server) {
            self.set_up();
        }
        let tag = self.number();
        self.waiting.insert(tag, Box::new(then));
        self.outside.net.ask_server(server, tag, request);
    }

    fn respond(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    fn fail(&self, kind: &str, seq: u64, error: &str) {
        self.respond(kind, seq, &[val("error", error)]);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Save what has changed, and tell others about it.
    fn after(&mut self) {
        if std::mem::take(&mut self.dirty.network) {
            self.set_up();
        }
        self.save();
        if std::mem::take(&mut self.dirty.shown) {
            self.show();
        }
    }

    fn save(&mut self) {
        let mut results = Vec::new();
        if std::mem::take(&mut self.dirty.log) {
            results.push(self.store.set_log(self.log.as_ref()));
        }
        if std::mem::take(&mut self.dirty.notes) {
            results.push(self.store.set_notes(&self.people.notes));
        }
        for account in std::mem::take(&mut self.dirty.people) {
            if let Some(log) = self.people.log(&account) {
                results.push(self.store.set_person(log));
            }
        }
        for id in std::mem::take(&mut self.dirty.groups) {
            results.push(self.store.set_group(&id, self.groups.all.get(&id)));
        }
        if std::mem::take(&mut self.dirty.prekeys) {
            results.push(self.store.set_prekeys(&self.prekeys));
        }
        if std::mem::take(&mut self.dirty.kept) {
            results.push(self.store.set_kept(&self.kept));
        }
        for result in results {
            if let Err(e) = result {
                tracing::error!("what has changed can't be saved: {e}");
            }
        }
    }

    // -- Who is who --------------------------------------------------------------------------------------

    /// Whether this device is in an account
    fn is_ready(&self) -> bool {
        self.log.as_ref().is_some_and(|l| l.is_member(&self.keys))
    }

    fn me(&self) -> DeviceId {
        self.keys.id()
    }

    fn account(&self) -> Option<AccountId> {
        self.log.as_ref().map(Log::account)
    }

    fn is_own(&self, person: &AccountId) -> bool {
        self.account().as_ref() == Some(person)
    }

    fn who(&self, peer: &Peer) -> Option<Who> {
        let mut who = self
            .groups
            .all
            .who(self.log.as_ref()?, &self.people, peer)?;
        who.confirmed =
            who.own && self.kept.confirmed.has(&who.device) && !self.is_lost(&who.device);
        who.doubted |= !who.own && self.kept.recovered.contains(&who.person);
        Some(who)
    }

    /// One that is connected or was, by its key
    fn peer(&self, key: &TransportId) -> Option<Peer> {
        let known = self.device(key).map(|d| Peer {
            device: d.id,
            sign: d.sign.clone(),
            transport: d.transport,
        });
        known.or_else(|| {
            let (_, card) = self.card_of(key)?;
            Some(Peer {
                device: card.proven(),
                sign: card.sign().clone(),
                transport: *card.transport(),
            })
        })
    }

    fn who_is(&self, key: &TransportId) -> Option<Who> {
        self.who(&self.peer(key)?)
    }

    /// In our account, or that of a person
    fn device(&self, key: &TransportId) -> Option<&byo_link::account::Device> {
        let own = self.log.as_ref().and_then(|l| l.state().by_transport(key));
        own.or_else(|| {
            let mut logs = self.logs();
            logs.find_map(|l| l.state().by_transport(key))
        })
    }

    fn by_id(&self, id: &DeviceId) -> Option<&byo_link::account::Device> {
        let own = self.log.as_ref().and_then(|l| l.state().devices.get(id));
        own.or_else(|| self.logs().find_map(|l| l.state().devices.get(id)))
    }

    /// Those of the people that we have agreed to connect with
    fn logs(&self) -> impl Iterator<Item = &Log> {
        let people = self.people.notes.persons().into_iter();
        let people = people.filter(|p| p.state == PersonState::Accepted);
        people.filter_map(|p| self.people.log(&p.account))
    }

    /// Another device of ours that has all that we have
    fn is_full(&self, key: &TransportId) -> bool {
        let is_shared = self.is_shared();
        self.who_is(key)
            .is_some_and(|w| w.own && w.confirmed && !w.shared)
            && !is_shared
    }

    fn is_shared(&self) -> bool {
        let log = self.log.as_ref();
        log.and_then(|l| l.state().devices.get(&self.me()))
            .is_some_and(|d| d.shared)
    }

    fn answer(&self, who: &Who, feature: Feature) -> Answer {
        let at_least = self.at_least(who, feature);
        if at_least != Answer::Never && self.gives_to(who, feature) {
            return Answer::Always;
        }
        if feature == Feature::Control && self.may_want_control(who) {
            return Answer::Ask.max(at_least);
        }
        // Later ones are stricter.
        self.grants
            .answer(who, feature, clock::for_grants())
            .max(at_least)
    }

    /// What programs and people hear about someone
    fn shown_peer(&self, who: &Who, feature: Option<Feature>) -> Shown {
        let person = (!who.own).then_some(&who.person);
        let group = match who.own {
            true => "own".to_owned(),
            false => {
                let answer = |group: &&Membership| {
                    let alone = Who {
                        groups: vec![(*group).clone()],
                        ..who.clone()
                    };
                    feature.map(|f| self.answer(&alone, f))
                };
                // The strictest one is the one that has decided.
                let group = who.groups.iter().max_by_key(answer);
                group.map(|g| g.group.clone()).unwrap_or_default()
            }
        };
        Shown {
            device: who.device.to_string(),
            name: self.name_of_device(&who.device).unwrap_or_default(),
            person: person.map(ToString::to_string).unwrap_or_default(),
            person_name: person
                .and_then(|p| self.name_of_person(p))
                .unwrap_or_default(),
            group,
            feature: feature.map(|f| f.name().to_owned()).unwrap_or_default(),
            own: who.own,
            ask: false,
        }
    }

    // -- The network -------------------------------------------------------------------------------------

    /// Everyone that we want to be connected with, and where they may be
    fn set_up(&mut self) {
        let mut known = BTreeMap::new();
        // They can still come, but nobody goes looking for them.
        let mut quiet = BTreeSet::new();
        let is_on = !self.kept.is_paused;
        if is_on {
            let own = self.log.as_ref().filter(|_| self.is_ready());
            let people = self.logs().filter(|_| own.is_some());
            for log in own.iter().copied().chain(people) {
                let relay = log.state().servers.iter().find_map(|s| s.relay.clone());
                for device in log.state().devices.values() {
                    if device.id == self.me() || self.is_hidden_from(&device.transport) {
                        continue;
                    }
                    known.insert(
                        device.transport,
                        self.places(&device.transport, relay.clone()),
                    );
                }
            }
            for key in self.devices_of_members() {
                if own.is_some() && !known.contains_key(&key) && !self.is_hidden_from(&key) {
                    known.insert(key, self.places(&key, None));
                }
            }
            known.extend(self.returning());
            for key in self.watchers() {
                known.entry(key).or_insert_with(|| self.places(&key, None));
            }
            quiet.extend(
                self.groups
                    .closing()
                    .chain(self.former())
                    .chain(self.managed_for_teams())
                    .filter(|k| !known.contains_key(k))
                    .copied(),
            );
        }
        let is_searching =
            !self.invites.is_empty() || self.kept.back.is_some() || self.back.relay().is_some();
        let is_managed = self.manage.is_visiting() || !self.watchers().is_empty();
        let is_needed = self.is_ready()
            || self.visible.is_some()
            || is_searching
            || self.passes.is_visiting()
            || is_managed;
        self.outside
            .net
            .set_pairing(is_on && (self.visible.is_some() || !self.invites.is_empty()));
        self.outside
            .net
            .set_receiving(is_on && self.receiving.is_some());
        self.outside
            .net
            .set_guests(is_on && (self.passes.has_given() || self.has_codes()));
        self.outside.net.set_known(known, &quiet);
        let relay = self.relay();
        let setup = Setup {
            transport: self.keys.transport.to_bytes(),
            relay,
            near: self.show_near(),
            is_findable: self.outside.is_findable,
            port: self.kept.port,
            bind: self.outside.bind,
        };
        self.outside
            .net
            .set_up((is_on && is_needed).then_some(setup));
    }

    fn places(&self, key: &TransportId, relay: Option<String>) -> Places {
        let mut places: Places = self
            .kept
            .places
            .get(key)
            .map(Places::from)
            .unwrap_or_default();
        places.relay = relay.or(places.relay);
        if let Some(near) = self.nearby.get(key) {
            places
                .addresses
                .splice(0..0, near.addresses.iter().copied());
        }
        places
    }

    /// Someone who may not see whether we are online doesn't get a connection.
    fn is_hidden_from(&self, key: &TransportId) -> bool {
        let who = self.who_is(key);
        who.is_none_or(|w| !w.own && self.answer(&w, Feature::Presence) == Answer::Never)
    }

    fn relay(&self) -> Option<String> {
        let log = self.log.as_ref().filter(|_| self.is_ready());
        let own = log.and_then(|l| l.state().servers.iter().find_map(|s| s.relay.clone()));
        // A new device has none, but may need that of the one that it wants to reach.
        let wanted = || self.invites.values().find_map(|i| i.relay.clone());
        own.or_else(wanted)
            .or_else(|| self.back.relay())
            .or_else(|| self.passes.relay())
            .or_else(|| self.manage.relay())
            .or_else(|| {
                let mut managers = self.watchers().into_iter();
                managers.find_map(|k| self.kept.places.get(&k)?.relay.clone())
            })
    }

    fn show_near(&self) -> Near {
        if self.visible.is_some()
            || self.receiving.is_some()
            || self.invites.values().any(pair::Invite::is_shown)
        {
            return Near::Show(self.near_text());
        }
        // Those who know us find us with tags instead, so that nobody else can recognize this device.
        Near::Look
    }

    /// Something about our own account has changed.
    fn log_changed(&mut self) {
        self.dirty.log = true;
        self.dirty.network = true;
        self.dirty.shown = true;
        let time = now();
        if self.is_ready()
            && let Some(log) = &mut self.log
            && let Err(e) = log.tidy(&self.keys)
        {
            tracing::warn!("the key of the account can't be renewed at {time}: {e}");
        }
        if let Some(log) = &self.log {
            self.kept.confirmed.follow(log, &self.keys.id());
            self.dirty.kept = true;
        }
        self.look_for_removed();
        self.follow_groups();
        self.review();
        self.send_heads();
        self.greet_all();
        self.push_log();
    }

    fn people_changed(&mut self) {
        self.dirty.notes = true;
        self.dirty.network = true;
        self.dirty.shown = true;
        self.review();
        self.greet_all();
        self.send_notes();
        self.set_guests();
        self.trust_adults();
    }
}
