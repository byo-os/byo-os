//! Streams: who may open one here, what programs open elsewhere, and when they end.

use std::time::{Duration, Instant};

use byo_kit::files;
use byo_kit::out::val;
use byo_kit::props::get;
use byo_link::channel::{self, Side};
use byo_link::frame::{ACCOUNT, Class, Header, PAIR, Refusal};
use byo_link::grants::{Answer, Decision, Feature, Role, Who};
use byo_link::{DeviceId, TransportId};
use byo_peers::{Error, wire};
use serde_json::{Map, Value};

use super::questions::{About, Decided};
use super::{Line, Service, now, pair};
use crate::folder;
use crate::net::{self, Asked, Channel, Held, Knock, Knocked, Open, Places, Verdict};

/// The service that makes streams programs of our orchestrator
pub(super) const OBJECTS: &str = "objects";
/// How long a program can take to use the word that it got
const TOKEN: Duration = Duration::from_secs(300);
const MOST_TOKENS: usize = 1000;
/// How long to wait before devices that are connected try to talk again
const AGAIN: Duration = Duration::from_secs(2);
/// How long to wait for a device at most
const REACH: Duration = Duration::from_secs(120);
/// How long after the last stream of a feature another one can begin without a question
const RECENT: Duration = Duration::from_secs(60);
const USES: usize = 5;
/// What people should know about afterwards. Our daemons open all others by themselves, as soon as two devices are connected.
const NOTED: [Feature; 9] = [
    Feature::Send,
    Feature::Screen,
    Feature::Control,
    Feature::App,
    Feature::Manage,
    Feature::Shell,
    Feature::Agents,
    Feature::Search,
    Feature::Store,
];
const MOST_STRANGERS: usize = 32;
/// What someone from afar could use to press buttons here, or to see what is asked
const REMOTE_HANDS: [Feature; 2] = [Feature::Control, Feature::Screen];

pub(super) struct Stream {
    pub peer: TransportId,
    pub held: Held,
    pub what: What,
}

pub(super) enum What {
    /// Both show who they are.
    Channel {
        channel: Option<channel::Channel>,
        is_pairing: bool,
    },
    Account,
    Pair(u64),
    /// Someone is asked whether it may begin.
    Waiting {
        feature: Feature,
        header: Box<Header>,
    },
    /// It belongs to a program, and is from someone whom we don't know: a guest, or anyone nearby.
    Near {
        feature: Feature,
        is_guest: bool,
    },
    /// Someone shows a guest pass.
    Guest,
    /// We show one that we have.
    Visit(u64),
    /// It belongs to a program.
    Used {
        feature: Feature,
        device: DeviceId,
        /// What the program was told about the groups of the other side
        roles: Vec<(String, Role)>,
    },
    /// The new device of our recovered account reads the backups that are stored here.
    Reading,
}

impl Stream {
    /// Whether that device sees or controls this one with it
    pub fn is_hands_of(&self, of: &DeviceId) -> bool {
        matches!(&self.what, What::Used { feature, device, .. } if device == of && REMOTE_HANDS.contains(feature))
    }

    fn is_control_of(&self, of: &DeviceId) -> bool {
        matches!(&self.what, What::Used { feature: Feature::Control, device, .. } if device == of)
    }
}

pub(super) struct Token {
    pub until: Instant,
    pub what: Allowed,
}

pub(super) enum Allowed {
    Open {
        device: TransportId,
        feature: Feature,
        service: String,
    },
    Serve(String),
}

/// A stream that a program wants to another device, which waits for something
pub(super) struct Wanted {
    pub to: TransportId,
    pub feature: Feature,
    pub open: Box<Open>,
    pub answer: tokio::sync::mpsc::UnboundedSender<Knocked>,
}

pub(super) fn is_service(name: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    (1..=40).contains(&name.len()) && name.bytes().all(is_fine)
}

impl Service {
    // -- Connections -------------------------------------------------------------------------------------

    pub(super) fn channel(&mut self, new: Channel) {
        let side = match new.is_ours {
            true => Side::Dialed,
            false => Side::Accepted,
        };
        let begun = channel::Channel::new(&self.keys, side, &new.binding, new.peer);
        let Ok((channel, frame)) = begun else {
            return;
        };
        new.held.say(Verdict::Frame(frame));
        let stream = Stream {
            peer: new.peer,
            held: new.held,
            what: What::Channel {
                channel: Some(channel),
                is_pairing: new.is_pairing,
            },
        };
        self.streams.insert(new.stream, stream);
    }

    /// The other side says who it is. If that isn't right, letting go of the stream ends the connection.
    fn prove(&mut self, stream: u64, frame: &[u8]) {
        let Some(mut there) = self.streams.remove(&stream) else {
            return;
        };
        let What::Channel {
            channel,
            is_pairing,
        } = &mut there.what
        else {
            return;
        };
        let peer = match channel.take().map(|c| c.message(frame)) {
            Some(Ok(peer)) if peer.transport == there.peer => peer,
            _ => return tracing::warn!("a device couldn't show who it is"),
        };
        if *is_pairing {
            // Some have shown who they are, but have no stream yet.
            if self.strangers.len() >= MOST_STRANGERS {
                self.strangers
                    .retain(|key, _| self.streams.values().any(|s| s.peer == *key));
            }
            self.strangers.insert(peer.transport, peer);
        } else if self.who(&peer).is_none()
            && !self.is_returning(&peer)
            && !self.is_former_peer(&peer)
            && !self.is_for_management(&peer)
        {
            return tracing::warn!("a device has the wrong keys");
        }
        there.held.say(Verdict::Proven);
    }

    pub(super) fn up(&mut self, peer: TransportId, binding: [u8; 32]) {
        self.asleep.remove(&peer);
        self.drop_talk(&peer);
        let line = Line {
            binding,
            route: None,
            talk: None,
            again: None,
            sent: Default::default(),
            groups: Default::default(),
            answered: Default::default(),
            answered_groups: Default::default(),
        };
        self.lines.insert(peer, line);
        self.begin_talk(peer);
        self.dirty.shown = true;
    }

    /// One of both begins, so that there is only one of these streams.
    fn begin_talk(&mut self, peer: TransportId) {
        let is_ours = self.keys.transport.id() < peer;
        let Some(line) = self.lines.get_mut(&peer).filter(|_| is_ours) else {
            return;
        };
        line.again = None;
        let header = Header::new(None, ACCOUNT);
        let (stream, held) = self.outside.net.talk(peer, line.binding, header);
        let what = What::Account;
        self.streams.insert(stream, Stream { peer, held, what });
    }

    pub(super) fn tick_talks(&mut self) {
        let time = Instant::now();
        let due = self.lines.iter();
        let due = due.filter(|(_, l)| l.again.is_some_and(|a| a <= time));
        let due: Vec<TransportId> = due.map(|(peer, _)| *peer).collect();
        for peer in due {
            self.drop_talk(&peer);
            self.begin_talk(peer);
        }
    }

    pub(super) fn down(&mut self, peer: TransportId, is_asleep: bool) {
        self.drop_talk(&peer);
        self.lines.remove(&peer);
        match is_asleep {
            true => self.asleep.insert(peer),
            false => self.asleep.remove(&peer),
        };
        self.kept.seen.insert(peer, now());
        self.dirty.kept = true;
        self.dirty.shown = true;
        self.lost_talk(&peer);
    }

    fn drop_talk(&mut self, peer: &TransportId) {
        self.streams
            .retain(|_, s| s.peer != *peer || !matches!(s.what, What::Account));
    }

    // -- What others want --------------------------------------------------------------------------------

    pub(super) fn asked(&mut self, asked: Asked) {
        let Asked {
            stream,
            peer,
            header,
            pairing,
            is_visit,
            is_local,
            binding,
            held,
        } = asked;
        if is_visit {
            return self.stranger_asked(stream, peer, &header, is_local, held);
        }
        if pairing.is_some() || header.service == PAIR {
            return self.asked_to_pair(stream, peer, &header, held);
        }
        if header.service == ACCOUNT {
            // In a connection that has been replaced
            if self.lines.get(&peer).map(|l| l.binding) != binding {
                return held.say(Verdict::No(Refusal::Busy));
            }
            held.say(Verdict::Talk);
            let what = What::Account;
            self.streams.insert(stream, Stream { peer, held, what });
            return self.greet(&peer, stream);
        }
        let Some(who) = self.who_is(&peer) else {
            return self.reader_asked(stream, peer, &header, held);
        };
        let Some(feature) = header.feature else {
            return held.say(Verdict::No(Refusal::Unknown));
        };
        match self.decide(&who, feature, &header) {
            Ok(true) => self.give(stream, peer, &who, feature, &header, held),
            Ok(false) => {
                held.say(Verdict::Asking);
                let header = Box::new(header);
                let what = What::Waiting { feature, header };
                self.streams.insert(stream, Stream { peer, held, what });
                self.ask(About::Stream(stream));
            }
            Err(why) => {
                if why == Refusal::Denied {
                    self.refused(who.device, feature);
                }
                held.say(Verdict::No(why));
            }
        }
    }

    /// People can look up who was refused, and allow it after all.
    fn refused(&mut self, device: DeviceId, feature: Feature) {
        const MOST: usize = 20;
        self.refusals.retain(|r| (r.1, r.2) != (device, feature));
        if self.refusals.len() >= MOST {
            self.refusals.remove(0);
        }
        let number = self.number();
        self.refusals.push((number, device, feature, now()));
        self.dirty.shown = true;
    }

    /// Whether a stream can begin, or someone has to be asked first
    fn decide(&self, who: &Who, feature: Feature, header: &Header) -> Result<bool, Refusal> {
        let is_there = header.service == OBJECTS || {
            let features = self.served.get(&header.service);
            features.is_some_and(|f| f.contains(&feature)) && self.serving.contains(&header.service)
        };
        if who.own && !who.confirmed {
            return Err(Refusal::Other("unconfirmed".into()));
        }
        let decision = self.decision(who, feature);
        if decision == Decision::Refuse {
            return Err(Refusal::Denied);
        }
        // Only those who may have it learn that it isn't there.
        if !is_there {
            return Err(Refusal::Unknown);
        }
        if self.asks_itself(who, feature) {
            return Ok(true);
        }
        if REMOTE_HANDS.contains(&feature) && self.is_asked_in_person() {
            return Err(Refusal::Busy);
        }
        if feature == Feature::Control && self.is_held_by_other(who) {
            return Err(Refusal::Busy);
        }
        let is_large = header.class == Class::Bulk && self.is_metered();
        let is_ready = match is_large {
            true if self.metered == Some(false) => return Err(Refusal::Busy),
            true => self.metered == Some(true),
            false => true,
        };
        if decision == Decision::Allow && is_ready {
            return Ok(true);
        }
        if self.is_locked() {
            return Err(Refusal::Locked);
        }
        match self.can_ask(&who.device) {
            true => Ok(false),
            false => Err(Refusal::Busy),
        }
    }

    pub(super) fn decision(&self, who: &Who, feature: Feature) -> Decision {
        let time = crate::clock::for_grants();
        // Others would be the user of this computer, as nothing that serves this knows how to be another one yet.
        if feature == Feature::Shell && !who.own {
            return Decision::Refuse;
        }
        // Adults may have decided about this one.
        if self.at_least(who, feature) == Answer::Never {
            return Decision::Refuse;
        }
        if self.gives_to(who, feature) {
            return Decision::Allow;
        }
        if feature == Feature::Control && self.may_want_control(who) {
            // Without an end to the questions, someone would say yes one day only to be left alone.
            return match self.kept.memory.silent(who, time) {
                true => Decision::Refuse,
                false => Decision::Ask { once: false },
            };
        }
        let decision = self.grants.decide(who, feature, time, &self.kept.memory);
        if decision == Decision::Refuse {
            return decision;
        }
        if who.can_use_passphrase() {
            // For what can control this device, the passphrase or someone here has the last word.
            return match self.answer(who, feature) {
                Answer::Once if self.is_passed(who, feature, decision == Decision::Allow) => {
                    Decision::Allow
                }
                Answer::Once => Decision::Ask { once: true },
                _ => decision,
            };
        }
        decision
    }

    /// Files and backups: those who take them ask by themselves, and say what it is.
    fn asks_itself(&self, who: &Who, feature: Feature) -> bool {
        matches!(feature, Feature::Send | Feature::Store)
            && matches!(self.decision(who, feature), Decision::Ask { .. })
    }

    /// Whether there is or was a stream of this just now. One answer is enough for all that belong together.
    pub(super) fn is_recent(&self, device: &DeviceId, feature: Feature) -> bool {
        let last = self.recent.get(&(*device, feature));
        let is_open = |s: &Stream| matches!(s.what, What::Used { feature: f, device: d, .. } if f == feature && d == *device);
        last.is_some_and(|l| l.elapsed() < RECENT || self.streams.values().any(is_open))
    }

    /// Someone has answered a question about a stream.
    pub(super) fn answer_stream(&mut self, stream: u64, answer: Decided) {
        if answer == Decided::Later {
            return self.nobody_answered(stream);
        }
        let Some(there) = self.streams.remove(&stream) else {
            return;
        };
        let What::Waiting { feature, header } = there.what else {
            return;
        };
        let Some(who) = self.who_is(&there.peer) else {
            return;
        };
        let is_large = header.class == Class::Bulk && self.is_metered();
        if is_large && answer != Decided::Once {
            self.metered = Some(answer.is_yes());
        }
        if !answer.is_yes() {
            self.kept.memory.refused(&who, crate::clock::for_grants());
            self.dirty.kept = true;
            self.refused(who.device, feature);
            return there.held.say(Verdict::No(Refusal::Denied));
        }
        if feature == Feature::Control {
            self.control_given(&who);
        }
        if answer == Decided::Allow {
            if matches!(self.decision(&who, feature), Decision::Ask { once: true }) {
                self.allowed(&who, feature);
            }
            self.recent.insert((who.device, feature), Instant::now());
        }
        self.give(stream, there.peer, &who, feature, &header, there.held);
    }

    pub(super) fn nobody_answered(&mut self, stream: u64) {
        if let Some(there) = self.streams.remove(&stream) {
            let why = Refusal::Other(Error::Unanswered.word().into());
            there.held.say(Verdict::No(why));
        }
    }

    /// The stream begins.
    fn give(
        &mut self,
        stream: u64,
        peer: TransportId,
        who: &Who,
        feature: Feature,
        header: &Header,
        held: Held,
    ) {
        let mut shown = self.shown_peer(who, Some(feature));
        shown.ask = self.asks_itself(who, feature);
        if header.service == OBJECTS {
            if !self.start_pipe(stream, who, &shown, &held) {
                return held.say(Verdict::No(Refusal::Busy));
            }
        } else {
            held.say(Verdict::Give {
                service: header.service.clone(),
                peer: shown,
            });
        }
        let device = who.device;
        if self.recent.contains_key(&(device, feature)) {
            self.recent.insert((device, feature), Instant::now());
        }
        let what = What::Used {
            feature,
            device,
            roles: Self::roles_of(who),
        };
        self.streams.insert(stream, Stream { peer, held, what });
        if NOTED.contains(&feature) {
            self.note_use(device, feature);
        }
        self.dirty.shown = true;
    }

    pub(super) fn note_use(&mut self, device: DeviceId, feature: Feature) {
        self.uses.retain(|(d, f, _)| (*d, *f) != (device, feature));
        self.uses.push((device, feature, now()));
        let count = self.uses.iter().filter(|u| u.0 == device).count();
        if count > USES
            && let Some(oldest) = self.uses.iter().position(|u| u.0 == device)
        {
            self.uses.remove(oldest);
        }
    }

    /// Shared folders are always connected, so only the program that has them knows when someone opens a file.
    pub(super) fn used(&mut self, props: &[byo::Prop]) -> Result<(), &'static str> {
        let device = get(props, "device")
            .and_then(|d| d.rsplit(':').next()?.parse::<DeviceId>().ok())
            .ok_or("unknown")?;
        if get(props, "feature") != Some(Feature::Shares.name()) {
            return Err("wrong");
        }
        let is_it = |s: &Stream| matches!(s.what, What::Used { feature: Feature::Shares, device: d, .. } if d == device);
        if !self.streams.values().any(is_it) {
            return Err("unknown");
        }
        self.note_use(device, Feature::Shares);
        self.dirty.shown = true;
        Ok(())
    }

    /// The orchestrator starts a program for it, with the rules of the feature.
    fn start_pipe(&mut self, stream: u64, who: &Who, peer: &wire::Peer, held: &Held) -> bool {
        let Some(expected) = self.outside.net.expect() else {
            return false;
        };
        let file = self.outside.folder.join(format!("pipe-{stream}"));
        if let Err(e) = files::store(&file, &expected.token) {
            tracing::error!("{} can't be written: {e}", file.display());
            return false;
        }
        held.say(Verdict::Pipe(expected));
        let pipe = self.outside.pipe.to_string_lossy();
        let Ok(command) = shlex::try_quote(&pipe) else {
            return false;
        };
        // A dot would end the name of an app, and all of these are only letters, digits and `-`.
        let is_plain = |c: &char| c.is_ascii_alphanumeric() || *c == '-';
        let part = |text: &str| text.chars().filter(is_plain).take(60).collect::<String>();
        let role = who
            .groups
            .iter()
            .find(|g| g.group == peer.group && g.role != Role::Member);
        let role = role
            .map(|g| format!("-{}", g.role.name()))
            .unwrap_or_default();
        let (feature, group) = (part(&peer.feature), part(&peer.group) + &role);
        let name = format!("peer-{feature}_{group}_{}", part(&peer.device));
        self.seq += 1;
        let seq = self.seq;
        self.pipes.insert(seq, stream);
        let props = [
            val("name", name),
            val("command", format!("{command} --objects {stream}")),
        ];
        self.out
            .batch(|em| em.request("start", seq, "orchestrator:session", &props));
        true
    }

    pub(super) fn pipe_started(&mut self, seq: u64, props: &[byo::Prop]) {
        let Some(stream) = self.pipes.remove(&seq) else {
            return;
        };
        if let Some(error) = get(props, "error") {
            tracing::error!("byo-devices-pipe can't be started: {error}");
            self.streams.remove(&stream);
            let _ = std::fs::remove_file(self.outside.folder.join(format!("pipe-{stream}")));
        }
    }

    /// What may be done has changed, so what may not go on ends now.
    pub(super) fn review(&mut self) {
        let mut over = Vec::new();
        for (number, stream) in &self.streams {
            if matches!(stream.what, What::Reading) && !self.may_read_backups(&stream.peer) {
                over.push(*number);
            }
            let (feature, roles) = match &stream.what {
                What::Used { feature, roles, .. } => (*feature, Some(roles)),
                What::Waiting { feature, .. } => (*feature, None),
                _ => continue,
            };
            let who = self.who_is(&stream.peer);
            let is_fine = who.is_some_and(|w| {
                let is_same = roles.is_none_or(|r| *r == Self::roles_of(&w));
                (!w.own || w.confirmed) && is_same && self.answer(&w, feature) != Answer::Never
            });
            if !is_fine {
                over.push(*number);
            }
        }
        for number in over {
            self.streams.remove(&number);
        }
        self.follow_managers();
    }

    pub(super) fn has_remote_hands(&self) -> bool {
        let is_one = |s: &Stream| matches!(&s.what, What::Used { feature, .. } if REMOTE_HANDS.contains(feature));
        self.streams.values().any(is_one)
    }

    pub(super) fn has_control(&self, device: &DeviceId) -> bool {
        self.streams.values().any(|s| s.is_control_of(device))
    }

    pub(super) fn end_hands_of(&mut self, device: &DeviceId) {
        self.streams.retain(|_, s| !s.is_hands_of(device));
        self.dirty.shown = true;
    }

    /// Everyone from elsewhere has the same seat, so nobody else may use it while someone has more rights.
    pub(super) fn end_control_of_others(&mut self, but: &DeviceId) {
        self.streams.retain(|_, s| {
            !matches!(&s.what, What::Used { feature: Feature::Control, device, .. } if device != but)
        });
        self.dirty.shown = true;
    }

    /// Nobody from afar should see or press anything here now. Returns whether there was someone.
    pub(super) fn end_remote_hands(&mut self) -> bool {
        let before = self.streams.len();
        self.streams.retain(
            |_, s| !matches!(&s.what, What::Used { feature, .. } if REMOTE_HANDS.contains(feature)),
        );
        let is_any = self.streams.len() < before;
        self.dirty.shown |= is_any;
        is_any
    }

    // -- Streams that we handle ----------------------------------------------------------------------------

    pub(super) fn started(&mut self, stream: u64) {
        let Some(there) = self.streams.get(&stream) else {
            return;
        };
        let peer = there.peer;
        match there.what {
            What::Account => self.greet(&peer, stream),
            What::Pair(invite) => self.pair_started(invite, &peer),
            What::Visit(number) => self.visit_started(number, stream, &peer),
            _ => {}
        }
    }

    pub(super) fn said(&mut self, stream: u64, data: &[u8]) {
        let Some(there) = self.streams.get(&stream) else {
            return;
        };
        let peer = there.peer;
        match there.what {
            What::Channel { .. } => self.prove(stream, data),
            What::Account => self.talked(&peer, data),
            What::Pair(invite) => self.pair_said(invite, data),
            What::Guest => self.guest_said(stream, data),
            What::Visit(number) => self.visit_said(number, &peer, data),
            _ => {}
        }
    }

    pub(super) fn ended(&mut self, stream: u64, why: Option<&Refusal>) {
        let Some(there) = self.streams.remove(&stream) else {
            return;
        };
        match there.what {
            What::Account => {
                if let Some(line) = self.lines.get_mut(&there.peer) {
                    if self.keys.transport.id() < there.peer {
                        line.again = Some(Instant::now() + AGAIN);
                    }
                    if line.talk == Some(stream) {
                        line.talk = None;
                        self.lost_talk(&there.peer);
                    }
                }
            }
            What::Pair(invite) => self.pair_ended(invite, why),
            What::Visit(number) => self.visit_failed(number, why.map_or("offline", Refusal::name)),
            What::Used {
                feature, device, ..
            } => {
                if let Some(last) = self.recent.get_mut(&(device, feature)) {
                    *last = Instant::now();
                }
                self.dirty.shown = true;
            }
            _ => {}
        }
    }

    pub(super) fn send(&self, stream: u64, frame: Vec<u8>) {
        if let Some(there) = self.streams.get(&stream) {
            there.held.say(Verdict::Frame(frame));
        }
    }

    // -- What programs want ------------------------------------------------------------------------------

    /// A word that a program can use once at the socket
    pub(super) fn token(&mut self, what: Allowed) -> Option<String> {
        self.tokens.retain(|_, t| t.until > Instant::now());
        if self.tokens.len() >= MOST_TOKENS {
            return None;
        }
        let word = folder::token()?;
        let until = Instant::now() + TOKEN;
        self.tokens.insert(word.clone(), Token { until, what });
        Some(word)
    }

    pub(super) fn knock(&mut self, knock: Knock) {
        let Knock {
            hello,
            from,
            answer,
        } = knock;
        let say = |what: Knocked| drop(answer.send(what));
        if hello.service == "confirm" && hello.token.is_empty() {
            return self.confirm_by_command(&hello, from, answer);
        }
        // Everything else is only for programs of the same person.
        if from.user != rustix::process::getuid().as_raw() {
            return say(Knocked::No(Error::NotAllowed));
        }
        if hello.service == "manage" && hello.token.is_empty() {
            return self.manage_by_command(&hello, answer);
        }
        let allowed = match hello.token.is_empty() {
            false => self
                .tokens
                .remove(&hello.token)
                .filter(|t| t.until > Instant::now()),
            // `byo-devices-pipe` for `ssh`, which asks for a key of its own
            true => {
                let is_shell = matches!(&*hello.service, "shell" | "shell-keys");
                let device = self.key_of(&hello.device).filter(|_| is_shell);
                device.map(|device| Token {
                    until: Instant::now(),
                    what: Allowed::Open {
                        device,
                        feature: Feature::Shell,
                        service: hello.service.clone(),
                    },
                })
            }
        };
        let (to, feature, service) = match allowed.map(|t| t.what) {
            None => return say(Knocked::No(Error::NotAllowed)),
            Some(Allowed::Serve(service)) => return say(Knocked::Serve(service)),
            Some(Allowed::Open {
                device,
                feature,
                service,
            }) => (device, feature, service),
        };
        let who = self.who_is(&to);
        let near = self
            .nearby
            .get(&to)
            .filter(|_| who.is_none() && feature == Feature::Send && !hello.datagrams);
        let near = near.filter(|_| self.can_send_near(&to)).map(|n| {
            let places = Places {
                relay: None,
                addresses: n.addresses.clone(),
            };
            (places, self.shown_stranger(&to, n.name.clone()))
        });
        let host = || {
            self.way_to_host(&to, feature)
                .filter(|_| who.is_none() && !hello.datagrams)
        };
        let near = near.or_else(host);
        let source = self
            .source_peer(&to, feature, &service)
            .filter(|_| who.is_none() && !hello.datagrams);
        if who.is_none() && near.is_none() && source.is_none() {
            return say(Knocked::No(Error::Unknown));
        }
        let mut header = Header::new(Some(feature), &service);
        header.class = match hello.class {
            wire::Class::Input => Class::Input,
            wire::Class::Live => Class::Live,
            wire::Class::Normal => Class::Normal,
            wire::Class::Bulk => Class::Bulk,
        };
        header.args = match hello.args {
            Value::Object(args) => args,
            _ => Map::new(),
        };
        if let Some(peer) = source {
            return say(Knocked::Open(Box::new(Open {
                to,
                near: None,
                header,
                has_datagrams: false,
                wait: Duration::from_secs(hello.wait.into()).min(REACH),
                peer,
                held: None,
            })));
        }
        if let Some((places, peer)) = near {
            self.say_own_name(&mut header);
            return say(Knocked::Open(Box::new(Open {
                to,
                near: Some(places),
                header,
                has_datagrams: false,
                wait: REACH,
                peer,
                held: None,
            })));
        }
        let Some(who) = who else {
            return;
        };
        // It may have been marked as lost after the program was told how to get there.
        if self.gives_to_lost(&who, feature) {
            return say(Knocked::No(Error::ReportedLost));
        }
        let (holds, held) = net::hold();
        self.lost.hold(who.device, feature, holds);
        let open = Open {
            to,
            near: None,
            header,
            has_datagrams: hello.datagrams,
            wait: Duration::from_secs(hello.wait.into()).min(REACH),
            peer: self.shown_peer(&who, Some(feature)),
            held: Some(held),
        };
        let wanted = Wanted {
            to,
            feature,
            open: Box::new(open),
            answer,
        };
        self.open(wanted, &who);
    }

    /// The transport key of a `linked-device`, by its ID with or without `devices:`
    pub(super) fn key_of(&self, id: &str) -> Option<TransportId> {
        let id = id.rsplit(':').next()?.parse::<DeviceId>().ok()?;
        self.peer_by_id(&id)
            .filter(|p| p.device != self.me())
            .map(|p| p.transport)
    }

    pub(super) fn asked_to_pair(
        &mut self,
        stream: u64,
        peer: TransportId,
        header: &Header,
        held: Held,
    ) {
        match self.pair_with(stream, &peer, header) {
            Ok(invite) => {
                held.say(Verdict::Talk);
                let what = What::Pair(invite);
                self.streams.insert(stream, Stream { peer, held, what });
            }
            Err(error) => held.say(Verdict::No(Refusal::Other(pair::word(&error).into()))),
        }
    }
}
