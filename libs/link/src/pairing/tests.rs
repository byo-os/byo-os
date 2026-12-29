use std::collections::VecDeque;

use super::*;
use crate::channel::peer_of;
use crate::testing::{Dice, recovery};

const NOW: u64 = 50_000;

struct Someone {
    keys: DeviceKeys,
    log: Option<Log>,
    info: Info,
}

fn info(name: &str) -> Info {
    Info {
        name: name.into(),
        kind: "laptop".into(),
        system: "Linux".into(),
    }
}

fn member(name: &str) -> Someone {
    let keys = DeviceKeys::generate();
    let log = Log::create(&keys, &info("Desk"), recovery(), name, 1).unwrap();
    Someone {
        keys,
        log: Some(log),
        info: info("Desk"),
    }
}

fn new(name: &str) -> Someone {
    Someone {
        keys: DeviceKeys::generate(),
        log: None,
        info: info(name),
    }
}

impl Someone {
    fn me(&self) -> Me<'_> {
        match &self.log {
            Some(log) => Me::Member {
                log,
                keys: &self.keys,
            },
            None => Me::New {
                keys: &self.keys,
                info: &self.info,
            },
        }
    }

    fn peer(&self) -> Peer {
        peer_of(&self.keys)
    }

    fn meeting(&self) -> Meeting {
        Meeting {
            key: self.keys.transport.id(),
            device: self.keys.id(),
            relay: Some("https://relay.example.org/".into()),
            addresses: vec![
                "192.168.1.7:4000".parse().unwrap(),
                "[fd00::7]:4001".parse().unwrap(),
            ],
        }
    }

    fn text(&self, purpose: Purpose) -> Invitation {
        Invitation::text(purpose, self.meeting(), NOW).unwrap()
    }
}

/// One side while both talk.
struct Side<'a> {
    who: &'a mut Someone,
    pairing: Pairing,
    question: Option<Question>,
    outcome: Option<Outcome>,
    error: Option<Error>,
    frames: VecDeque<Vec<u8>>,
    agrees: bool,
    /// What it was told if neither has an account.
    neither: Option<Question>,
    /// Whether someone enters a name then.
    founds: bool,
}

impl<'a> Side<'a> {
    fn new(who: &'a mut Someone, pairing: Pairing) -> Self {
        let frames = VecDeque::new();
        Self {
            who,
            pairing,
            question: None,
            outcome: None,
            error: None,
            frames,
            agrees: true,
            neither: None,
            founds: true,
        }
    }

    /// Does what it is told, and gives what is to be sent.
    fn take(&mut self, outputs: Vec<Output>, to: &mut VecDeque<Vec<u8>>) {
        for output in outputs {
            match output {
                Output::Send(frame) => {
                    assert!(frame.len() <= crate::frame::LARGEST);
                    to.push_back(frame);
                }
                Output::Ask(question) => {
                    self.question = Some(question);
                    let next = if self.agrees {
                        self.pairing.confirm(NOW)
                    } else {
                        self.pairing.cancel()
                    };
                    self.take(next, to);
                }
                Output::Neither(question) => {
                    // Nobody can agree to anything yet.
                    assert!(self.question.is_none() && self.pairing.confirm(NOW).is_empty());
                    let is_ours = question.joins;
                    self.neither = Some(question);
                    if is_ours && self.founds {
                        self.who.log = Some(
                            Log::create(&self.who.keys, &self.who.info, recovery(), "Ana", 1)
                                .unwrap(),
                        );
                        let next = self.pairing.founded(self.who.log.as_ref().unwrap(), NOW);
                        self.take(next, to);
                    }
                }
                Output::Add(certificate) => {
                    let log = self.who.log.as_mut().unwrap();
                    log.add(&self.who.keys, &certificate, false).unwrap();
                    let next = self.pairing.added(self.who.log.as_ref().unwrap(), NOW);
                    self.take(next, to);
                }
                Output::Done(outcome) => assert!(self.outcome.replace(outcome).is_none()),
                Output::Failed(error) => assert!(self.error.replace(error).is_none()),
            }
        }
    }
}

/// Lets both talk until nobody has anything to say, or the connection is cut after some frames.
fn talk(one: &mut Side, two: &mut Side, begin: Vec<Output>, cut: usize) -> usize {
    let mut count = 0;
    one.take(begin, &mut two.frames);
    loop {
        if count == cut {
            let (mut none, mut nothing) = (VecDeque::new(), VecDeque::new());
            let lost = one.pairing.lost();
            one.take(lost, &mut none);
            let lost = two.pairing.lost();
            two.take(lost, &mut nothing);
            return count;
        }
        if let Some(frame) = two.frames.pop_front() {
            let outputs = two.pairing.message(&frame, NOW);
            two.take(outputs, &mut one.frames);
        } else if let Some(frame) = one.frames.pop_front() {
            let outputs = one.pairing.message(&frame, NOW);
            one.take(outputs, &mut two.frames);
        } else {
            return count;
        }
        count += 1;
    }
}

const ALL: usize = usize::MAX;

/// Both ends of one that has just begun.
fn begin<'a>(
    way: Way,
    purpose: Purpose,
    joins: &'a mut Someone,
    shows: &'a mut Someone,
) -> (Side<'a>, Side<'a>, Vec<Output>) {
    let (them, us) = (shows.peer(), joins.peer());
    let ((first, begin), second) = match way {
        Way::Near => (
            Pairing::near(purpose, joins.me(), &them, NOW).unwrap(),
            Pairing::near_answer(purpose, shows.me(), &us, NOW).unwrap(),
        ),
        _ => {
            let invitation = if way == Way::Text {
                shows.text(purpose)
            } else {
                Invitation::code(purpose, 7421, NOW).unwrap()
            };
            let ticket = Ticket::parse(&invitation.shown(), purpose, Origin::Typed).unwrap();
            (
                Pairing::join(&ticket, joins.me(), &them, NOW).unwrap(),
                Pairing::shown(&invitation, shows.me(), &us, NOW).unwrap(),
            )
        }
    };
    (Side::new(joins, first), Side::new(shows, second), begin)
}

#[test]
fn a_new_device() {
    for way in [Way::Text, Way::Code, Way::Near] {
        for joins_shows in [false, true] {
            // Either of them can show it.
            let (mut old, mut fresh) = (member("Ana"), new("Phone"));
            let (added, account) = (fresh.keys.id(), old.log.as_ref().unwrap().account());
            let (mut one, mut two, start) = if joins_shows {
                begin(way, Purpose::Device, &mut old, &mut fresh)
            } else {
                begin(way, Purpose::Device, &mut fresh, &mut old)
            };
            talk(&mut one, &mut two, start, ALL);
            let (old, fresh) = if joins_shows { (one, two) } else { (two, one) };
            assert!(
                old.error.is_none() && fresh.error.is_none(),
                "{way:?}: {:?} {:?}",
                old.error,
                fresh.error
            );
            assert!(matches!(old.outcome, Some(Outcome::Added(device)) if device == added));
            let Some(Outcome::SignedIn(log)) = &fresh.outcome else {
                panic!("{way:?}")
            };
            assert_eq!(log.account(), account);
            assert!(
                log.key(&fresh.who.keys).unwrap()
                    == old.who.log.as_ref().unwrap().key(&old.who.keys).unwrap()
            );
            let (asked, told) = (old.question.unwrap(), fresh.question.unwrap());
            assert_eq!(
                (&asked.name[..], asked.joins, &told.name[..], told.joins),
                ("Phone", true, "Ana", false)
            );
            assert_eq!(asked.digits, told.digits);
            assert_eq!(asked.digits.is_some(), way == Way::Near);
            assert!(old.pairing.is_over() && fresh.pairing.is_over());
        }
    }
}

/// The first thing that anyone does: two new devices.
#[test]
fn neither_has_an_account() {
    for way in [Way::Text, Way::Code, Way::Near] {
        let (mut phone, mut desk) = (new("Phone"), new("Desk"));
        let (mut one, mut two, start) = begin(way, Purpose::Device, &mut phone, &mut desk);
        talk(&mut one, &mut two, start, ALL);
        assert!(
            one.error.is_none() && two.error.is_none(),
            "{way:?}: {:?} {:?}",
            one.error,
            two.error
        );
        let (waits, makes) = (one.neither.unwrap(), two.neither.unwrap());
        assert_eq!(
            (&waits.name[..], waits.joins, &makes.name[..], makes.joins),
            ("Desk", false, "Phone", true)
        );
        // Then, both are asked as always.
        let (told, asked) = (one.question.unwrap(), two.question.unwrap());
        assert_eq!(
            (&told.name[..], told.joins, &asked.name[..], asked.joins),
            ("Ana", false, "Phone", true)
        );
        assert_eq!(told.digits, asked.digits);
        assert_eq!(told.digits.is_some(), way == Way::Near);
        let Some(Outcome::SignedIn(log)) = &one.outcome else {
            panic!("{way:?}")
        };
        assert!(matches!(two.outcome, Some(Outcome::Added(device)) if device == one.who.keys.id()));
        let made = two.who.log.as_ref().unwrap();
        assert_eq!(
            (log.account(), log.state().devices.len()),
            (made.account(), 2)
        );
        assert!(log.key(&one.who.keys).unwrap() == made.key(&two.who.keys).unwrap());
    }
}

#[test]
fn neither_has_an_account_and_it_is_cut() {
    let mut cut = 0;
    loop {
        let (mut phone, mut desk) = (new("Phone"), new("Desk"));
        let (mut one, mut two, start) = begin(Way::Code, Purpose::Device, &mut phone, &mut desk);
        let count = talk(&mut one, &mut two, start, cut);
        assert!(
            one.outcome.is_some() != one.error.is_some()
                && two.outcome.is_some() != two.error.is_some(),
            "after {cut}"
        );
        assert!(one.outcome.is_none() || two.outcome.is_some());
        if count < cut {
            break;
        }
        cut += 1;
    }
    assert!(cut > 9);
}

/// Two that wait for a name.
fn waiting<'a>(phone: &'a mut Someone, desk: &'a mut Someone) -> (Side<'a>, Side<'a>) {
    let (mut one, mut two, start) = begin(Way::Code, Purpose::Device, phone, desk);
    two.founds = false;
    talk(&mut one, &mut two, start, ALL);
    for side in [&one, &two] {
        assert!(
            side.neither.is_some()
                && side.question.is_none()
                && side.outcome.is_none()
                && !side.pairing.is_over()
        );
    }
    (one, two)
}

#[test]
fn nobody_enters_a_name() {
    for by_first in [true, false] {
        for is_late in [true, false] {
            let (mut phone, mut desk) = (new("Phone"), new("Desk"));
            let (one, two) = waiting(&mut phone, &mut desk);
            let (mut side, mut other) = if by_first { (one, two) } else { (two, one) };
            assert!(side.pairing.tick(NOW + PATIENCE - 1).is_empty());
            let outputs = if is_late {
                side.pairing.tick(NOW + PATIENCE)
            } else {
                side.pairing.cancel()
            };
            side.take(outputs, &mut other.frames);
            let frame = other.frames.pop_front().unwrap();
            let outputs = other.pairing.message(&frame, NOW);
            other.take(outputs, &mut side.frames);
            let expected = if is_late {
                [Error::TimedOut, Error::TimedOut]
            } else {
                [Error::Cancelled, Error::CancelledThere]
            };
            assert_eq!([side.error.unwrap(), other.error.unwrap()], expected);
            // Too late.
            let log = Log::create(&other.who.keys, &info("Late"), recovery(), "Late", 1).unwrap();
            assert!(other.pairing.founded(&log, NOW).is_empty());
        }
    }
    // Entering a name begins the time anew, on both sides.
    let (mut phone, mut desk) = (new("Phone"), new("Desk"));
    let (mut one, two) = waiting(&mut phone, &mut desk);
    let (mut pairing, later) = (two.pairing, NOW + PATIENCE - 1);
    let log = Log::create(&two.who.keys, &two.who.info, recovery(), "Ana", 1).unwrap();
    let frames = sent(pairing.founded(&log, later));
    assert!(
        matches!(&one.pairing.message(&frames[0], later)[..], [Output::Ask(question)] if question.name == "Ana")
    );
    assert!(pairing.tick(NOW + PATIENCE).is_empty() && one.pairing.tick(NOW + PATIENCE).is_empty());
}

#[test]
fn only_whoever_shows_the_code_makes_the_account() {
    let frame = |frame: Frame| serde_json::to_vec(&frame).unwrap();
    let founded = |log: &Log| {
        frame(Frame::Founded {
            member: Member {
                account: log.account(),
                era: log.state().era,
                name: "Eve".into(),
            },
        })
    };
    let is_refused = |outputs: Vec<Output>| {
        matches!(
            outputs[..],
            [Output::Send(_), Output::Failed(Error::Unexpected)]
        )
    };

    let (mut phone, mut desk) = (new("Phone"), new("Desk"));
    let (mut one, mut two) = waiting(&mut phone, &mut desk);
    let log = Log::create(&one.who.keys, &info("Phone"), recovery(), "Eve", 1).unwrap();
    assert!(one.pairing.founded(&log, NOW).is_empty() && !one.pairing.is_over());
    assert!(is_refused(two.pairing.message(&founded(&log), NOW)));

    // An account that this device isn't in.
    let (mut phone, mut desk) = (new("Phone"), new("Desk"));
    let (_, mut two) = waiting(&mut phone, &mut desk);
    assert!(matches!(
        two.pairing.founded(&log, NOW)[..],
        [Output::Send(_), Output::Failed(Error::NotMember)]
    ));

    // Agreeing before there is an account, on either side.
    for by_first in [true, false] {
        let (mut phone, mut desk) = (new("Phone"), new("Desk"));
        let (one, two) = waiting(&mut phone, &mut desk);
        let mut side = if by_first { one } else { two };
        assert!(is_refused(
            side.pairing
                .message(&frame(Frame::Agree { certificate: None }), NOW)
        ));
    }

    // Twice, or by someone who has said that there is one already.
    let (mut phone, mut desk) = (new("Phone"), new("Desk"));
    let (mut one, _) = waiting(&mut phone, &mut desk);
    assert!(matches!(
        one.pairing.message(&founded(&log), NOW)[..],
        [Output::Ask(_)]
    ));
    assert!(is_refused(one.pairing.message(&founded(&log), NOW)));
}

#[test]
fn a_person() {
    for way in [Way::Text, Way::Code, Way::Near] {
        let (mut ana, mut ben) = (member("Ana"), member("Ben"));
        let (mut one, mut two, start) = begin(way, Purpose::Person, &mut ana, &mut ben);
        talk(&mut one, &mut two, start, ALL);
        for (side, other) in [(&one, &two), (&two, &one)] {
            let Some(Outcome::Person(met)) = &side.outcome else {
                panic!("{way:?}: {:?}", side.error)
            };
            assert_eq!(met.account, other.who.log.as_ref().unwrap().account());
            assert_eq!(met.device, other.who.keys.id());
            assert!(met.verified);
            assert!(met.log.state().by_peer(&other.who.peer()).is_some());
            assert_eq!(side.question.as_ref().unwrap().name, met.name);
        }
        assert_eq!(one.who.log.as_ref().unwrap().state().devices.len(), 1);
    }
}

#[test]
fn someone_says_no() {
    for first in [true, false] {
        let (mut ana, mut ben) = (member("Ana"), member("Ben"));
        let (mut one, mut two, start) = begin(Way::Near, Purpose::Person, &mut ana, &mut ben);
        *(if first {
            &mut one.agrees
        } else {
            &mut two.agrees
        }) = false;
        talk(&mut one, &mut two, start, ALL);
        let mut errors = [one.error.unwrap(), two.error.unwrap()];
        if !first {
            errors.reverse();
        }
        assert_eq!(errors, [Error::Cancelled, Error::CancelledThere]);
        assert!(one.outcome.is_none() && two.outcome.is_none());
    }
}

/// Wherever the connection ends, both notice, and nobody has something that the other one doesn't know of. Then it works the next time.
#[test]
fn cut_at_every_point() {
    let (mut old, mut fresh) = (member("Ana"), new("Phone"));
    let mut cut = 0;
    loop {
        let (mut one, mut two, start) = begin(Way::Code, Purpose::Device, &mut fresh, &mut old);
        let count = talk(&mut one, &mut two, start, cut);
        let is_in = one.outcome.is_some();
        assert!(
            one.outcome.is_some() != one.error.is_some()
                && two.outcome.is_some() != two.error.is_some(),
            "after {cut}"
        );
        // Whoever is signed in was added.
        assert!(!is_in || two.outcome.is_some());
        if count < cut {
            assert!(is_in);
            break;
        }
        cut += 1;
    }
    assert!(cut > 8);
    let mut cut = 0;
    loop {
        let (mut ana, mut ben) = (member("Ana"), member("Ben"));
        let (mut one, mut two, start) = begin(Way::Text, Purpose::Person, &mut ana, &mut ben);
        let count = talk(&mut one, &mut two, start, cut);
        assert!(
            one.outcome.is_some() != one.error.is_some()
                && two.outcome.is_some() != two.error.is_some(),
            "after {cut}"
        );
        if count < cut {
            break;
        }
        cut += 1;
    }
}

/// Frames that come twice or are changed never lead to anything but an end.
#[test]
fn frames_that_are_wrong() {
    let mut dice = Dice::new(3);
    for turn in 0..60 {
        let (mut ana, mut ben) = (member("Ana"), member("Ben"));
        let way = *dice.pick(&[Way::Text, Way::Code, Way::Near]);
        let (mut one, mut two, start) = begin(way, Purpose::Person, &mut ana, &mut ben);
        let before = dice.below(8);
        one.take(start, &mut two.frames);
        for step in 0..40 {
            let (side, other) = if step % 2 == 0 {
                (&mut two, &mut one)
            } else {
                (&mut one, &mut two)
            };
            let Some(mut frame) = side.frames.pop_front() else {
                continue;
            };
            if step == before {
                if turn % 2 == 0 {
                    side.frames.push_front(frame.clone());
                } else {
                    let at = dice.below(frame.len());
                    frame[at] = frame[at].wrapping_add(1);
                }
            }
            let outputs = side.pairing.message(&frame, NOW);
            side.take(outputs, &mut other.frames);
        }
        for (side, other) in [(&one, &two), (&two, &one)] {
            // Names aren't protected here, but the connection does that.
            if let Some(Outcome::Person(met)) = &side.outcome {
                assert_eq!(met.account, other.who.log.as_ref().unwrap().account());
            }
        }
    }
}

#[test]
fn a_code_is_void_after_three_wrong_ones() {
    let mut old = member("Ana");
    let invitation = Invitation::code(Purpose::Device, 7421, NOW).unwrap();
    let right = invitation.shown();
    let wrong = if right.ends_with("zoo") {
        "7421-zone-zone"
    } else {
        "7421-zoo-zoo"
    };
    for turn in 1..=3 {
        assert!(invitation.is_open(NOW));
        let mut fresh = new("Eve");
        let ticket = Ticket::parse(wrong, Purpose::Device, Origin::Typed).unwrap();
        let (pairing, start) = Pairing::join(&ticket, fresh.me(), &old.peer(), NOW).unwrap();
        let shown = Pairing::shown(&invitation, old.me(), &fresh.peer(), NOW).unwrap();
        let (mut one, mut two) = (Side::new(&mut fresh, pairing), Side::new(&mut old, shown));
        talk(&mut one, &mut two, start, ALL);
        let expected = if turn == 3 {
            Error::TooManyTries
        } else {
            Error::WrongCode
        };
        assert_eq!(
            (one.error, two.error),
            (Some(expected.clone()), Some(expected))
        );
        assert!(two.question.is_none());
    }
    assert!(!invitation.is_open(NOW));
    assert_eq!(
        Pairing::shown(&invitation, old.me(), &new("Phone").peer(), NOW).err(),
        Some(Error::TooManyTries)
    );
}

/// Two connections with the right code at the same time: only one gets anywhere.
#[test]
fn once() {
    for way in [Way::Text, Way::Code] {
        let old = member("Ana");
        let invitation = if way == Way::Text {
            old.text(Purpose::Device)
        } else {
            Invitation::code(Purpose::Device, 7, NOW).unwrap()
        };
        let ticket = Ticket::parse(&invitation.qr(), Purpose::Device, Origin::Scanned).unwrap();
        let mut results = Vec::new();
        let mut both: Vec<(Pairing, Pairing, Vec<Vec<u8>>)> = (0..2)
            .map(|_| {
                let fresh = new("Phone");
                let (pairing, start) =
                    Pairing::join(&ticket, fresh.me(), &old.peer(), NOW).unwrap();
                (
                    pairing,
                    Pairing::shown(&invitation, old.me(), &fresh.peer(), NOW).unwrap(),
                    sent(start),
                )
            })
            .collect();
        for _ in 0..3 {
            for (one, two, frames) in &mut both {
                for frame in std::mem::take(frames) {
                    for output in two.message(&frame, NOW) {
                        match output {
                            Output::Send(frame) => frames.extend(sent(one.message(&frame, NOW))),
                            Output::Ask(_) => results.push(None),
                            Output::Failed(error) => results.push(Some(error)),
                            _ => panic!(),
                        }
                    }
                }
            }
        }
        assert_eq!(results.len(), 2, "{way:?}");
        assert!(results.contains(&None) && results.contains(&Some(Error::Used)));
        assert!(!invitation.is_open(NOW));
    }
}

fn sent(outputs: Vec<Output>) -> Vec<Vec<u8>> {
    outputs
        .into_iter()
        .filter_map(|output| {
            if let Output::Send(frame) = output {
                Some(frame)
            } else {
                None
            }
        })
        .collect()
}

/// Someone who is in between can't have both sides see the same digits.
#[test]
fn someone_in_between_sees_other_digits() {
    let (ana, ben, eve, eve_too) = (member("Ana"), member("Ben"), member("Eve"), member("Eve"));
    // Ana ↔ Eve, and Eve ↔ Ben, with frames passed on as they are where that is possible.
    let (mut to_eve, start) = Pairing::near(Purpose::Person, ana.me(), &eve.peer(), NOW).unwrap();
    let mut from_eve =
        Pairing::near_answer(Purpose::Person, ben.me(), &eve_too.peer(), NOW).unwrap();
    let number = sent(from_eve.message(&sent(start)[0], NOW)).remove(0);
    let open = sent(to_eve.message(&number, NOW)).remove(0);
    let outputs = from_eve.message(&open, NOW);
    assert!(matches!(
        outputs.last(),
        Some(Output::Failed(Error::WrongPeer))
    ));

    let (mut first, start) =
        Pairing::near(Purpose::Person, eve_too.me(), &ben.peer(), NOW).unwrap();
    let mut second = Pairing::near_answer(Purpose::Person, ben.me(), &eve_too.peer(), NOW).unwrap();
    let number = sent(second.message(&sent(start)[0], NOW)).remove(0);
    let open = sent(first.message(&number, NOW)).remove(0);
    second.message(&open, NOW);
    assert_eq!(first.digits, second.digits);
    assert_ne!(to_eve.digits, second.digits);
}

#[test]
fn texts_are_for_one_device_and_purpose() {
    let (ana, ben, fresh) = (member("Ana"), member("Ben"), new("Phone"));
    let invitation = ana.text(Purpose::Device);
    let shown = invitation.shown();
    assert!(
        shown.starts_with("byo1:")
            && invitation
                .qr()
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b':')
    );
    assert!(shown.len() < 300, "{} letters", shown.len());
    assert_eq!(purpose_of(&invitation.qr()), Some(Purpose::Device));
    let ticket = Ticket::parse(&shown, Purpose::Device, Origin::Scanned).unwrap();
    assert_eq!(ticket.meeting(), Some(&ana.meeting()));
    assert_eq!(
        Ticket::parse(&shown, Purpose::Person, Origin::Scanned).err(),
        Some(Error::WrongPurpose)
    );
    assert_eq!(
        Ticket::parse(&shown, Purpose::Device, Origin::Link).err(),
        Some(Error::Link)
    );
    assert_eq!(
        Ticket::parse(&shown, Purpose::Person, Origin::Link).err(),
        Some(Error::WrongPurpose)
    );
    // Another device answers.
    assert_eq!(
        Pairing::join(&ticket, fresh.me(), &ben.peer(), NOW).err(),
        Some(Error::WrongPeer)
    );
    for at in 0..shown.len() {
        let mut broken = shown.clone().into_bytes();
        broken[at] = if broken[at] == b'q' { b'r' } else { b'q' };
        assert!(
            Ticket::parse(
                &String::from_utf8(broken).unwrap(),
                Purpose::Device,
                Origin::Typed
            )
            .is_err()
        );
        assert!(Ticket::parse(&shown[..at], Purpose::Device, Origin::Typed).is_err());
    }
    // For how long.
    assert_eq!(invitation.until(), NOW + OPEN);
    assert!(
        invitation.is_open(NOW + OPEN - 1)
            && !invitation.is_open(NOW + OPEN)
            && !invitation.is_open(NOW - 1)
    );
    assert_eq!(
        Pairing::shown(&invitation, ana.me(), &fresh.peer(), NOW + OPEN).err(),
        Some(Error::Expired)
    );
    invitation.clone().cancel();
    assert!(!invitation.is_open(NOW));
}

#[test]
fn after_a_link_nobody_is_verified() {
    let (mut ana, mut ben) = (member("Ana"), member("Ben"));
    let invitation = ben.text(Purpose::Person);
    let ticket = Ticket::parse(&invitation.shown(), Purpose::Person, Origin::Link).unwrap();
    let (first, start) = Pairing::join(&ticket, ana.me(), &ben.peer(), NOW).unwrap();
    let second = Pairing::shown(&invitation, ben.me(), &ana.peer(), NOW).unwrap();
    let (mut one, mut two) = (Side::new(&mut ana, first), Side::new(&mut ben, second));
    talk(&mut one, &mut two, start, ALL);
    for side in [&one, &two] {
        assert!(matches!(&side.outcome, Some(Outcome::Person(met)) if !met.verified));
    }
}

/// Codes for a person and for a device are different, also if both sides show a window.
#[test]
fn purposes_can_not_be_mixed_up() {
    let (mut ana, mut ben) = (member("Ana"), member("Ben"));
    for way in [Way::Code, Way::Near] {
        let ((first, start), second) = if way == Way::Code {
            let invitation = Invitation::code(Purpose::Device, 5, NOW).unwrap();
            let ticket =
                Ticket::parse(&invitation.shown(), Purpose::Person, Origin::Typed).unwrap();
            (
                Pairing::join(&ticket, ana.me(), &ben.peer(), NOW).unwrap(),
                Pairing::shown(&invitation, ben.me(), &ana.peer(), NOW).unwrap(),
            )
        } else {
            (
                Pairing::near(Purpose::Person, ana.me(), &ben.peer(), NOW).unwrap(),
                Pairing::near_answer(Purpose::Device, ben.me(), &ana.peer(), NOW).unwrap(),
            )
        };
        let (mut one, mut two) = (Side::new(&mut ana, first), Side::new(&mut ben, second));
        talk(&mut one, &mut two, start, ALL);
        assert_eq!(
            (one.error, two.error),
            (Some(Error::WrongPurpose), Some(Error::WrongPurpose))
        );
    }
}

#[test]
fn who_can_pair_with_whom() {
    let try_both = |one: &mut Someone, two: &mut Someone| {
        let (mut one, mut two, start) = begin(Way::Near, Purpose::Device, one, two);
        talk(&mut one, &mut two, start, ALL);
        (one.error, two.error)
    };
    let both = Some(Error::BothInAccount);
    assert_eq!(
        try_both(&mut member("Ana"), &mut member("Ben")),
        (both.clone(), both)
    );
    let (ana, fresh) = (member("Ana"), new("Phone"));
    assert_eq!(
        Pairing::near(Purpose::Person, fresh.me(), &ana.peer(), NOW).err(),
        Some(Error::NotMember)
    );
    assert_eq!(
        Pairing::near(Purpose::Person, ana.me(), &ana.peer(), NOW).err(),
        Some(Error::Self_)
    );

    // Another device of the same account isn't another person.
    let mut ana = ana;
    let log = ana.log.as_mut().unwrap();
    let certificate =
        Certificate::new(&fresh.keys, &fresh.info, &log.account(), &log.state().era).unwrap();
    log.add(&ana.keys, &certificate, false).unwrap();
    let mut phone = Someone {
        log: ana.log.clone(),
        ..fresh
    };
    let (mut one, mut two, start) = begin(Way::Near, Purpose::Person, &mut ana, &mut phone);
    talk(&mut one, &mut two, start, ALL);
    assert_eq!(one.error, Some(Error::Self_));
}

/// Someone says that they are in the account of somebody else.
#[test]
fn a_foreign_account() {
    let (mut ana, ben) = (member("Ana"), member("Ben"));
    let mut eve = member("Eve");
    let (mut one, mut two, start) = begin(Way::Near, Purpose::Person, &mut eve, &mut ana);
    let bens = ben.log.as_ref().unwrap();
    // What Eve says, and the log that she sends.
    one.pairing.own.member = Some(Member {
        account: bens.account(),
        era: bens.state().era,
        name: "Ben".into(),
    });
    one.pairing.own.log = Some(bens.clone());
    talk(&mut one, &mut two, start, ALL);
    assert_eq!(two.error, Some(Error::NotTheirs));
    assert!(two.outcome.is_none());
}

#[test]
fn nobody_waits_forever() {
    let (ana, ben) = (member("Ana"), member("Ben"));
    let (mut pairing, _) = Pairing::near(Purpose::Person, ana.me(), &ben.peer(), NOW).unwrap();
    assert!(pairing.tick(NOW + PATIENCE - 1).is_empty() && pairing.tick(0).is_empty());
    assert!(matches!(
        &pairing.tick(NOW + PATIENCE)[..],
        [Output::Send(_), Output::Failed(Error::TimedOut)]
    ));
    assert!(
        pairing.is_over()
            && pairing.tick(u64::MAX).is_empty()
            && pairing.cancel().is_empty()
            && pairing.lost().is_empty()
    );
}

#[test]
fn codes_as_people_type_them() {
    let invitation = Invitation::code(Purpose::Person, 21, NOW).unwrap();
    let shown = invitation.shown();
    let spaced = shown.replace('-', " ").to_uppercase();
    for text in [&shown, &spaced, &format!("  {shown} ")] {
        let ticket = Ticket::parse(text, Purpose::Person, Origin::Typed).unwrap();
        assert_eq!(ticket.number(), Some(21));
        assert!(matches!(ticket, Ticket::Code(ticket) if ticket.code.text() == shown));
    }
    for wrong in [
        "",
        "21",
        "21-guitar",
        "guitar-orbit-21",
        "21-guitar-orbit-more",
        "1000000-guitar-orbit",
        "https://example.org",
    ] {
        assert!(
            Ticket::parse(wrong, Purpose::Person, Origin::Typed).is_err(),
            "{wrong}"
        );
    }
    assert_eq!(
        Ticket::parse("21-guitar-orbitt", Purpose::Person, Origin::Typed).err(),
        Some(Error::UnknownWord(2))
    );
    assert!(Invitation::code(Purpose::Person, NUMBERS, NOW).is_err());
}

#[test]
fn where_someone_is() {
    let meeting = member("Ana").meeting();
    assert_eq!(Meeting::parse(&meeting.to_text()), Ok(meeting.clone()));
    let bare = Meeting {
        relay: None,
        addresses: Vec::new(),
        ..meeting.clone()
    };
    assert_eq!(Meeting::parse(&bare.to_text()), Ok(bare));
    let strange = Meeting {
        relay: Some("http://example.org".into()),
        ..meeting.clone()
    };
    assert_eq!(Meeting::parse(&strange.to_text()).unwrap().relay, None);
    assert!(Invitation::text(Purpose::Person, strange, NOW).is_err());
    let text = meeting.to_text();
    assert!((0..text.len()).all(|at| Meeting::parse(&text[..at]).is_err()));
}

#[test]
fn by_address() {
    let (ana, ben, eve) = (member("Ana"), member("Ben"), member("Eve"));
    let log = |one: &Someone| one.log.clone().unwrap();
    let (asked, letters) = request(&ana.keys, &log(&ana), &log(&ben)).unwrap();
    assert_eq!(
        (letters.len(), letters[0].0, asked.account),
        (1, ben.keys.id(), log(&ben).account())
    );
    let got = read_request(&ben.keys, &log(&ben), &letters[0].1).unwrap();
    assert_eq!(
        (got.account, &got.name[..], got.id, got.device),
        (log(&ana).account(), "Ana", asked.id, ana.keys.id())
    );
    assert!(read_request(&eve.keys, &log(&eve), &letters[0].1).is_err());
    for accept in [true, false] {
        let answers = answer(&ben.keys, &log(&ben), &got, accept).unwrap();
        assert_eq!(
            read_answer(&ana.keys, &asked, &log(&ben), &answers[0].1),
            Ok(accept)
        );
        // To another question.
        let other = Asked {
            id: [1; 16],
            ..asked.clone()
        };
        assert_eq!(
            read_answer(&ana.keys, &other, &log(&ben), &answers[0].1),
            Err(Error::Unexpected)
        );
        assert!(read_answer(&ana.keys, &asked, &log(&eve), &answers[0].1).is_err());
    }
    // Eve answers for Ben, or asks as if she were Ana.
    let forged = answer(&eve.keys, &log(&eve), &got, true).unwrap();
    assert_eq!(
        read_answer(&ana.keys, &asked, &log(&ben), &forged[0].1),
        Err(Error::NotTheirs)
    );
    let mut message = Writer::default();
    message.raw(&[0; 16]);
    message.raw(&log(&ben).account().0);
    message.raw(&log(&ana).account().0);
    message.raw(&log(&ana).to_bytes());
    let forged = keys::seal(&eve.keys, ben.keys.box_key.public(), REQUEST, &message.0).unwrap();
    assert_eq!(
        read_request(&ben.keys, &log(&ben), &forged).err(),
        Some(Error::NotTheirs)
    );
    assert_eq!(
        request(&ana.keys, &log(&ana), &log(&ana)).err(),
        Some(Error::Self_)
    );
    assert!(request(&eve.keys, &log(&ana), &log(&ben)).is_err());
}
