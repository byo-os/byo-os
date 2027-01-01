//! The passphrase for remote access: asked for here, checked there, and never sent.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use byo_kit::out::val;
use byo_kit::tr;
use byo_link::grants::{Answer, Feature, Who};
use byo_link::passphrase::{Check, Context, Keeper, Prove, Proving, Refused};
use byo_link::{DeviceId, TransportId, password};
use byo_peers::Error;
use zeroize::Zeroizing;

use super::questions::About;
use super::streams::Wanted;
use super::talk::Say;
use super::{Service, now};
use crate::clock;
use crate::net::Knocked;
use crate::store::When;

/// How long to wait for what the other device says about it. If it says nothing, it is just asked for the stream.
const ANSWER: Duration = Duration::from_secs(5);
/// How long both can take to prove that they know the passphrase
const PROVING: Duration = Duration::from_secs(60);
const MONTH: u64 = 30 * 86_400;
const MOST: usize = 16;

/// What is going on
#[derive(Default)]
pub(super) struct Work {
    /// Streams that programs here want
    wanted: std::collections::BTreeMap<u64, Waiting>,
    /// Devices that prove to us that they know it. One at a time for each.
    checks: std::collections::BTreeMap<TransportId, (Feature, Check, Instant)>,
}

struct Waiting {
    wanted: Wanted,
    device: DeviceId,
    since: Instant,
    typed: Option<Zeroizing<String>>,
    proving: Option<Proving>,
    is_asked: bool,
}

fn key(device: &DeviceId, feature: Feature) -> String {
    format!("{device} {}", feature.name())
}

impl Service {
    fn keeper(&self) -> Option<&Keeper> {
        self.kept.remote.keepers.get(&self.me())
    }

    // -- For what someone wants from here -----------------------------------------------------------------------

    /// Whether what can control this device was allowed already. `is_agreed` says that someone has agreed at some time.
    pub(super) fn is_passed(&self, who: &Who, feature: Feature, is_agreed: bool) -> bool {
        if self.is_recent(&who.device, feature) {
            return true;
        }
        let until = self.kept.allowed.get(&key(&who.device, feature));
        match (self.keeper().is_some(), self.kept.remote.when) {
            (true, When::Always) => false,
            (true, When::Month) => until.is_some_and(|u| *u > now()),
            _ => is_agreed,
        }
    }

    /// Someone has agreed, or knew the passphrase.
    pub(super) fn allowed(&mut self, who: &Who, feature: Feature) {
        self.remember(who, feature);
        self.recent.insert((who.device, feature), Instant::now());
        // It can open this by itself from now on.
        self.greet_all();
    }

    pub(super) fn remember(&mut self, who: &Who, feature: Feature) {
        self.kept.memory.agreed(who, feature);
        let until = now().saturating_add(MONTH);
        self.kept.allowed.insert(key(&who.device, feature), until);
        self.dirty.kept = true;
    }

    /// What a device has to do before it can use this
    fn access(&self, who: &Who, feature: Feature) -> &'static str {
        if !who.confirmed {
            return "unconfirmed";
        }
        let is_once = self.answer(who, feature) == Answer::Once;
        let is_passed = || {
            let decision = self.decision(who, feature);
            decision == byo_link::grants::Decision::Allow
        };
        let remote = &self.kept.remote;
        let can_try = || self.kept.tries.wait(&who.device, now()).is_none();
        match () {
            () if !is_once || is_passed() => "go",
            () if self.keeper().is_some() && remote.when != When::Here && can_try() => "passphrase",
            () => "ask",
        }
    }

    pub(super) fn access_asked(&mut self, peer: &TransportId, who: &Who, feature: Feature) {
        let answer = self.access(who, feature).to_owned();
        self.say(peer, &Say::May { feature, answer });
    }

    /// A device wants to prove that someone there knows it.
    pub(super) fn begin_check(&mut self, peer: &TransportId, who: &Who, feature: Feature) {
        let can_try = match feature {
            Feature::Manage => self.keeper().is_some() && self.can_check_manager(who),
            _ => self.access(who, feature) == "passphrase",
        };
        if !can_try {
            return self.say(peer, &Say::Wrong { feature });
        }
        let context = self.context(peer, feature, false);
        let (Some(keeper), Some(context)) = (self.keeper().cloned(), context) else {
            return;
        };
        let begun = Check::begin(&keeper, context, &mut self.kept.tries, now());
        // It counts as a try from now on, so a crash or a cut doesn't give another one.
        self.dirty.kept = true;
        self.save();
        match begun {
            Ok((check, data)) => {
                self.remote
                    .checks
                    .insert(*peer, (feature, check, Instant::now()));
                self.say(peer, &Say::Check { feature, data });
            }
            Err(_) => self.say(peer, &Say::Wrong { feature }),
        }
    }

    pub(super) fn check(&mut self, peer: &TransportId, who: &Who, data: &[u8]) {
        let Some((feature, check, since)) = self.remote.checks.remove(peer) else {
            return;
        };
        let result = check.message(&mut self.kept.tries, data);
        self.dirty.kept = true;
        match result {
            Ok(data) if since.elapsed() < PROVING && feature == Feature::Manage => {
                let what = match self.begin_managing(peer, who) {
                    true => Say::Proven { feature, data },
                    false => Say::Managing {
                        error: Some("not-managed".into()),
                    },
                };
                self.say(peer, &what);
            }
            Ok(data) if since.elapsed() < PROVING => {
                self.allowed(who, feature);
                self.say(peer, &Say::Proven { feature, data });
            }
            _ => {
                self.say(peer, &Say::Wrong { feature });
                // With the first one that is locked, someone should know.
                if self.kept.tries.wait(&who.device, now()).is_some() {
                    let name = self.shown_peer(who, None).name;
                    let here = self.own_name();
                    self.tried(&name, &here);
                    self.say_to_full(&Say::Tried {
                        device: name,
                        there: here,
                    });
                }
            }
        }
    }

    pub(super) fn tried(&mut self, device: &str, there: &str) {
        let title = tr!("Wrong passphrases for “{device}”", device = there);
        let body = tr!(
            "They came from “{device}”. If that wasn’t you, remove that device.",
            device
        );
        self.notify(&title, &body);
    }

    pub(super) fn context(
        &self,
        peer: &TransportId,
        feature: Feature,
        is_asking: bool,
    ) -> Option<Context> {
        let line = self.lines.get(peer)?;
        let (me, them) = (self.me(), self.device(peer)?.id);
        let (asking, checking) = if is_asking { (me, them) } else { (them, me) };
        Some(Context {
            asking,
            checking,
            feature,
            channel: line.binding,
        })
    }

    // -- For what a program here wants ----------------------------------------------------------------------------

    /// A program wants a stream. If the other device is ours and there, it says first whether it needs the passphrase.
    pub(super) fn open(&mut self, wanted: Wanted, who: &Who) {
        let is_there = self.lines.get(&wanted.to).is_some_and(|l| l.talk.is_some());
        let about = self.kept.abouts.get(&wanted.to);
        if who.own && about.is_some_and(|a| a.is_unconfirmed) && is_there {
            return drop(wanted.answer.send(Knocked::No(Error::Unconfirmed)));
        }
        let is_strong = who.own && byo_link::grants::usual_own(wanted.feature) == Answer::Once;
        if !is_strong || !is_there || self.remote.wanted.len() >= MOST {
            return drop(wanted.answer.send(Knocked::Open(wanted.open)));
        }
        let number = self.number();
        let (to, feature) = (wanted.to, wanted.feature);
        let waiting = Waiting {
            wanted,
            device: who.device,
            since: Instant::now(),
            typed: None,
            proving: None,
            is_asked: false,
        };
        self.remote.wanted.insert(number, waiting);
        self.say(&to, &Say::Access { feature });
    }

    pub(super) fn wanted_device(&self, number: u64) -> Option<DeviceId> {
        self.remote.wanted.get(&number).map(|w| w.device)
    }

    pub(super) fn open_wanted(&mut self, number: u64) {
        if let Some(waiting) = self.remote.wanted.remove(&number) {
            let _ = waiting
                .wanted
                .answer
                .send(Knocked::Open(waiting.wanted.open));
        }
    }

    pub(super) fn drop_wanted(&mut self, number: u64) {
        if let Some(waiting) = self.remote.wanted.remove(&number) {
            let _ = waiting.wanted.answer.send(Knocked::No(Error::Denied));
        }
    }

    /// These may not begin any more.
    pub(super) fn refuse_wanted(&mut self, is_over: &BTreeSet<DeviceId>, may: fn(Feature) -> bool) {
        let over = self
            .remote
            .wanted
            .iter()
            .filter(|(_, w)| is_over.contains(&w.device) && !may(w.wanted.feature));
        for number in over.map(|(n, _)| *n).collect::<Vec<_>>() {
            self.end_questions(|a| matches!(a, About::Passphrase(n) if *n == number));
            if let Some(waiting) = self.remote.wanted.remove(&number) {
                let _ = waiting.wanted.answer.send(Knocked::No(Error::ReportedLost));
            }
        }
    }

    fn all_wanted(&self, peer: &TransportId, feature: Feature) -> Vec<u64> {
        let is_it = |w: &&Waiting| w.wanted.to == *peer && w.wanted.feature == feature;
        let all = self.remote.wanted.iter().filter(|(_, w)| is_it(w));
        all.map(|(n, _)| *n).collect()
    }

    /// The other device says what it needs.
    pub(super) fn may(&mut self, peer: &TransportId, feature: Feature, answer: &str) {
        let all = self.all_wanted(peer, feature);
        match answer {
            "passphrase" => {
                // One question is enough for all streams of a feature.
                let Some(first) = all.first().copied() else {
                    return;
                };
                let is_asked = |n: &u64| self.remote.wanted.get(n).is_some_and(|w| w.is_asked);
                if all.iter().any(is_asked) {
                    return;
                }
                if let Some(waiting) = self.remote.wanted.get_mut(&first) {
                    waiting.is_asked = true;
                    let _ = waiting.wanted.answer.send(Knocked::Asking);
                }
                self.ask(About::Passphrase(first));
            }
            "unconfirmed" => {
                for number in all {
                    if let Some(waiting) = self.remote.wanted.remove(&number) {
                        let _ = waiting.wanted.answer.send(Knocked::No(Error::Unconfirmed));
                    }
                }
            }
            _ => all.into_iter().for_each(|n| self.open_wanted(n)),
        }
    }

    pub(super) fn passphrase_typed(&mut self, number: u64, typed: Zeroizing<String>) {
        let Some(waiting) = self.remote.wanted.get_mut(&number) else {
            return;
        };
        waiting.typed = Some(typed);
        waiting.since = Instant::now();
        let (to, feature) = (waiting.wanted.to, waiting.wanted.feature);
        self.say(&to, &Say::Begin { feature });
    }

    /// The first message of the check there
    pub(super) fn prove_it(&mut self, peer: &TransportId, feature: Feature, data: &[u8]) {
        if feature == Feature::Manage {
            return self.prove_for_session(peer, data);
        }
        let all = self.all_wanted(peer, feature);
        let typed = all.into_iter().find_map(|n| {
            let waiting = self.remote.wanted.get_mut(&n)?;
            waiting.typed.take().map(|t| (n, t))
        });
        let Some((number, typed)) = typed else {
            return;
        };
        let (Some(context), Some(account)) = (self.context(peer, feature, true), self.account())
        else {
            return;
        };
        let Ok(prove) = Prove::begin(context, data) else {
            return self.wrong(peer, feature);
        };
        let peer = *peer;
        self.work(move || {
            let result = prove.enter(&typed, &account);
            move |service: &mut Self| match result {
                Ok((proving, data)) => {
                    if let Some(waiting) = service.remote.wanted.get_mut(&number) {
                        waiting.proving = Some(proving);
                        service.say(&peer, &Say::Prove { data });
                    }
                }
                Err(_) => service.wrong(&peer, feature),
            }
        });
    }

    /// It was right, and the other side has shown that it knows it, too.
    pub(super) fn proven(&mut self, peer: &TransportId, feature: Feature, data: &[u8]) {
        if feature == Feature::Manage {
            return self.session_proven(peer, data);
        }
        let all = self.all_wanted(peer, feature);
        let proving = all
            .iter()
            .find_map(|n| self.remote.wanted.get_mut(n)?.proving.take());
        match proving.map(|p| p.message(data)) {
            Some(Ok(())) => all.into_iter().for_each(|n| self.open_wanted(n)),
            // That isn't the device that it says it is.
            _ => all.into_iter().for_each(|n| self.drop_wanted(n)),
        }
    }

    pub(super) fn wrong(&mut self, peer: &TransportId, feature: Feature) {
        if feature == Feature::Manage {
            return self.session_refused(&[*peer]);
        }
        for number in self.all_wanted(peer, feature) {
            let is_first = self.remote.wanted.get_mut(&number).is_some_and(|w| {
                w.typed = None;
                w.proving = None;
                w.since = Instant::now();
                w.is_asked
            });
            if is_first {
                let next = self.ask(About::Passphrase(number));
                self.note(
                    next,
                    tr!("The passphrase is incorrect, or was entered incorrectly too many times."),
                );
            }
        }
    }

    pub(super) fn lost_wanted(&mut self, peer: &TransportId) {
        self.remote.checks.remove(peer);
        let gone = self
            .remote
            .wanted
            .iter()
            .filter(|(_, w)| w.wanted.to == *peer);
        for number in gone.map(|(n, _)| *n).collect::<Vec<_>>() {
            // It waits for the device as usual, which then asks there.
            self.end_questions(|a| matches!(a, About::Passphrase(n) if *n == number));
            self.open_wanted(number);
        }
    }

    pub(super) fn tick_remote(&mut self) {
        self.remote
            .checks
            .retain(|_, (_, _, since)| since.elapsed() < PROVING);
        let is_late = |w: &Waiting| match (w.is_asked, w.typed.is_some() || w.proving.is_some()) {
            (false, _) => w.since.elapsed() > ANSWER,
            (true, is_proving) => is_proving && w.since.elapsed() > PROVING,
        };
        let late = self
            .remote
            .wanted
            .iter()
            .filter(|(_, w)| is_late(w) || w.wanted.answer.is_closed());
        for number in late.map(|(n, _)| *n).collect::<Vec<_>>() {
            self.end_questions(|a| matches!(a, About::Passphrase(n) if *n == number));
            self.open_wanted(number);
        }
    }

    // -- Choosing it ----------------------------------------------------------------------------------------------

    pub(super) fn first_passphrase(&mut self, seq: u64, typed: Zeroizing<String>) {
        let name = self
            .log
            .as_ref()
            .map(|l| l.state().name.clone())
            .unwrap_or_default();
        let problem = password::problem(&typed, &[&name, &self.kept.ways.email]);
        let first = problem.is_none().then_some(typed);
        let next = self.ask(About::NewPassphrase { seq, first });
        if let Some(problem) = problem {
            self.note(next, &problem.to_string());
        }
    }

    pub(super) fn set_passphrase(&mut self, seq: u64, typed: Zeroizing<String>) {
        let Some(account) = self.account().filter(|_| self.is_ready()) else {
            return self.fail("set-passphrase", seq, "not-ready");
        };
        let log = self.log.as_ref();
        let devices = log.into_iter().flat_map(|l| l.state().devices.values());
        let devices: Vec<DeviceId> = devices.filter(|d| !d.shared).map(|d| d.id).collect();
        let name = log.map(|l| l.state().name.clone()).unwrap_or_default();
        let email = self.kept.ways.email.clone();
        let account_password = self.back.password();
        self.work(move || {
            let password = account_password.as_deref().map(|p| &**p);
            let about = [&*name, &*email];
            let new = |d: &DeviceId| Ok((*d, Keeper::new(&typed, &account, d, password, &about)?));
            let result: Result<std::collections::BTreeMap<_, _>, Refused> =
                devices.iter().map(new).collect();
            move |service: &mut Self| match result {
                Ok(keepers) => {
                    service.kept.remote.keepers = keepers;
                    service.remote_changed();
                    service.respond("set-passphrase", seq, &[]);
                }
                Err(Refused::Weak(_) | Refused::Same) => {
                    service.fail("set-passphrase", seq, "weak")
                }
                Err(Refused::Failed(e)) => {
                    tracing::error!("the passphrase can't be kept: {e}");
                    service.respond("set-passphrase", seq, &[val("error", "failed")]);
                }
            }
        });
    }

    /// All our devices that are confirmed get it. Whoever was allowed with the old one is asked again.
    pub(super) fn remote_changed(&mut self) {
        self.kept.remote.time = clock::wall();
        self.forget_allowed();
        self.dirty.kept = true;
        self.dirty.shown = true;
        self.send_remote();
    }

    pub(super) fn forget_allowed(&mut self) {
        self.kept.allowed.clear();
        self.recent.clear();
        let own = self
            .log
            .as_ref()
            .map(|l| l.state().devices.keys().copied().collect::<Vec<_>>());
        for device in own.unwrap_or_default() {
            self.kept.memory.forget(&device);
        }
    }
}
