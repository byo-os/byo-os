//! Several devices that write to each other, without a network: packets are given from one to the other here, late, twice
//! or never.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use byo_kit::out::test_out;

use crate::core::{Core, Sender, State};
use crate::desk::{Desk, Input};
use crate::door::{self, Job, Trip};
use crate::files::Files;
use crate::people::{Device, Group, Person, Roster};
use crate::store::{Message, Part, Store};
use crate::wire::{Answer, Event, File, MOST_EVENTS, Packet, Place, What, Why};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// A day in 2027
const NOW: i64 = 20_900 * DAY;

/// Random numbers that are the same each time
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

/// People and their devices. The first device of `person` is `d<person>1`, and so on.
type Places<'a> = &'a [(&'a str, usize)];

/// What a device of `me` knows, if all are connected with each other, and those in `group` are in one
fn roster(me: &str, this: usize, all: Places, group: &[&str]) -> Roster {
    let mut roster = Roster {
        is_ready: true,
        ..Roster::default()
    };
    for (person, count) in all {
        for n in 1..=*count {
            let is_own = *person == me;
            let device = Device {
                name: format!("{person} {n}"),
                person: if is_own {
                    String::new()
                } else {
                    format!("a{person}")
                },
                is_own,
                is_this: is_own && n == this,
                is_online: true,
            };
            roster.devices.insert(format!("d{person}{n}"), device);
        }
        if *person != me {
            let known = Person {
                name: person.to_uppercase(),
                is_accepted: true,
                is_blocked: false,
            };
            roster.people.insert(format!("a{person}"), known);
        }
    }
    if group.contains(&me) {
        let members = group.iter().filter(|p| **p != me);
        let members = members.map(|p| (format!("a{p}"), p.to_uppercase()));
        let team = Group {
            name: "Team".into(),
            members: members.collect(),
        };
        roster.groups.insert("gteam".into(), team);
    }
    roster
}

struct World {
    cores: BTreeMap<String, Core>,
    owners: BTreeMap<String, String>,
}

impl World {
    fn new(all: Places, group: &[&str]) -> Self {
        let (mut cores, mut owners) = (BTreeMap::new(), BTreeMap::new());
        for (person, count) in all {
            for n in 1..=*count {
                let mut core = Core::new(Store::in_memory().unwrap());
                core.set_roster(roster(person, n, all, group), NOW);
                cores.insert(format!("d{person}{n}"), core);
                owners.insert(format!("d{person}{n}"), (*person).to_owned());
            }
        }
        Self { cores, owners }
    }

    fn at(&mut self, device: &str) -> &mut Core {
        self.cores.get_mut(device).unwrap()
    }

    /// Who `from` is for `to`
    fn sender(&self, from: &str, to: &str) -> Sender {
        let person = match self.owners[from] == self.owners[to] {
            true => String::new(),
            false => format!("a{}", self.owners[from]),
        };
        Sender {
            device: from.into(),
            person,
        }
    }

    /// Bring one packet to a device, if there is one.
    fn carry(&mut self, from: &str, to: &str, now: i64) -> bool {
        let sender = self.sender(from, to);
        let Some(packet) = self.at(from).packet(to, true, now) else {
            return false;
        };
        let answer = self.at(to).receive(&sender, packet.clone(), false, now);
        self.at(from).answered(to, &packet, answer, now);
        true
    }

    /// Until nobody has anything to say any more
    fn settle(&mut self, now: i64) {
        let all: Vec<_> = self.cores.keys().cloned().collect();
        for round in 0.. {
            assert!(round < 100, "it doesn't end");
            let mut is_busy = false;
            for from in &all {
                for to in all.iter().filter(|to| *to != from) {
                    is_busy |= self.carry(from, to, now);
                }
            }
            if !is_busy {
                return;
            }
        }
    }

    fn all(&self, device: &str, talk: &str) -> Vec<Message> {
        let core = &self.cores[device];
        core.messages(talk, &Part::Newest, 2000).unwrap().0
    }

    fn texts(&self, device: &str, talk: &str) -> Vec<String> {
        self.all(device, talk).into_iter().map(|m| m.text).collect()
    }

    fn state(&self, device: &str, id: &str) -> State {
        let core = &self.cores[device];
        let message = core.store.message(id).unwrap().unwrap();
        core.progress(&message).state.unwrap()
    }
}

fn say(core: &mut Core, talk: &str, text: &str, now: i64) -> String {
    core.write(talk, text, Vec::new(), None, now).unwrap()
}

/// Something from another device, as it could be made by anyone
fn event(id: &str, place: Place, what: What) -> Event {
    Event {
        id: id.into(),
        place,
        time: NOW,
        after: Vec::new(),
        by: String::new(),
        to: Vec::new(),
        what,
    }
}

fn text(text: &str) -> What {
    What::Text {
        text: text.into(),
        files: Vec::new(),
        reply: None,
    }
}

fn ana() -> Place {
    Place::With("aana".into())
}

fn packet(events: Vec<Event>) -> Packet {
    Packet {
        events,
        ..Packet::default()
    }
}

const PAIR: Places = &[("ana", 1), ("ben", 2)];

#[test]
fn from_one_to_the_other() {
    let mut world = World::new(PAIR, &[]);
    let id = say(world.at("dana1"), "p-aben", "Lunch?", NOW);
    assert_eq!(world.state("dana1", &id), State::Waiting);
    let progress = {
        let core = &world.cores["dana1"];
        core.progress(&core.store.message(&id).unwrap().unwrap())
    };
    assert_eq!(progress.people, ["aben"]);
    world.settle(NOW);
    assert_eq!(world.state("dana1", &id), State::Delivered);
    for device in ["dben1", "dben2"] {
        assert_eq!(world.texts(device, "p-aana"), ["Lunch?"]);
        assert_eq!(world.at(device).take_news(), [id.clone()]);
        assert_eq!(world.at(device).store.unread("p-aana").unwrap().0, 1);
    }
    // Reading it on one device is enough for the other, and Ana sees it.
    world.at("dben1").mark_read("p-aana", &id);
    world.settle(NOW);
    assert_eq!(world.at("dben2").store.unread("p-aana").unwrap().0, 0);
    assert_eq!(world.state("dana1", &id), State::Read);

    // An answer is on all devices of both, and is no news on one's own.
    let core = world.at("dben2");
    core.write("p-aana", "Yes", Vec::new(), Some(&id), NOW + MINUTE)
        .unwrap();
    world.settle(NOW + MINUTE);
    for (device, talk) in [
        ("dana1", "p-aben"),
        ("dben1", "p-aana"),
        ("dben2", "p-aana"),
    ] {
        assert_eq!(world.texts(device, talk), ["Lunch?", "Yes"]);
        assert_eq!(world.all(device, talk)[1].reply.as_ref(), Some(&id));
    }
    assert!(world.at("dben1").take_news().is_empty());
}

#[test]
fn nobody_tells_what_was_read() {
    let mut world = World::new(PAIR, &[]);
    let id = say(world.at("dana1"), "p-aben", "Hi", NOW);
    world.settle(NOW);
    world.at("dben1").options.receipts = false;
    world.at("dben1").mark_read("p-aana", &id);
    world.settle(NOW);
    assert_eq!(world.state("dana1", &id), State::Delivered);
    // Own devices know it anyway.
    assert_eq!(world.at("dben2").store.unread("p-aana").unwrap().0, 0);

    // Whoever doesn't tell others doesn't see it either.
    let other = say(world.at("dben1"), "p-aana", "Hi", NOW);
    world.settle(NOW);
    world.at("dana1").mark_read("p-aben", &other);
    world.settle(NOW);
    assert_eq!(world.state("dben1", &other), State::Delivered);
}

/// The same events in any order, some of them twice, and with clocks that are wrong
#[test]
fn the_same_order_everywhere() {
    for seed in 1..=25 {
        let mut dice = Dice(seed * 7919);
        let all: Places = &[("ana", 1), ("ben", 1), ("cid", 1)];
        let mut world = World::new(all, &["ana", "ben", "cid"]);
        let names = ["dana1", "dben1", "dcid1"];
        let clocks = [0, -400 * DAY, 3000 * DAY].map(|c| if seed % 3 == 0 { 0 } else { c });
        let mut ids: Vec<String> = Vec::new();
        for step in 0..60_i64 {
            let now = NOW + step * MINUTE;
            let who = dice.below(3);
            let time = now + clocks[who];
            let core = world.at(names[who]);
            match dice.below(6) {
                0..=2 => ids.push(say(core, "g-gteam", &format!("Message {step}"), time)),
                3 if !ids.is_empty() => {
                    let id = &ids[dice.below(ids.len())];
                    // Not all of them are there, or one's own.
                    let _ = core.edit(id, &format!("Changed {step}"), time);
                }
                4 if !ids.is_empty() => {
                    let id = &ids[dice.below(ids.len())];
                    let _ = core.react(id, ["👍", "🎉"][dice.below(2)], dice.below(3) == 0, time);
                }
                _ => {
                    let to = names[(who + 1 + dice.below(2)) % 3];
                    let sender = world.sender(names[who], to);
                    if let Some(packet) = world.at(names[who]).packet(to, true, i64::MAX / 2) {
                        let answer = world.at(to).receive(&sender, packet.clone(), false, now);
                        // Sometimes, nobody hears the answer, so all of it comes again.
                        if dice.below(2) == 0 {
                            world.at(names[who]).answered(to, &packet, answer, now);
                        }
                    }
                }
            }
        }
        world.settle(i64::MAX / 2);
        let order = |world: &World, device: &str| -> Vec<_> {
            let core = &world.cores[device];
            let all = world.all(device, "g-gteam").into_iter();
            all.map(|m| {
                let mut signs = core.store.reactions(&m.id).unwrap();
                let owner = format!("a{}", world.owners[device]);
                for (person, _) in signs.iter_mut().filter(|(p, _)| p.is_empty()) {
                    person.clone_from(&owner);
                }
                (m.id, m.spot, m.text, m.is_edited, signs)
            })
            .collect()
        };
        let expected = order(&world, "dana1");
        assert_eq!(expected.len(), ids.len(), "seed {seed}");
        for device in ["dben1", "dcid1"] {
            assert_eq!(order(&world, device), expected, "seed {seed}, {device}");
        }
        // What was found step by step is what one finds at once, too.
        let mut all = Vec::new();
        let mut page = world.cores["dana1"].store.page(0).unwrap();
        loop {
            all.append(&mut page.events);
            if !page.more {
                break;
            }
            page = world.cores["dana1"].store.page(page.next).unwrap();
        }
        for i in (1..all.len()).rev() {
            all.swap(i, dice.below(i + 1));
        }
        let mut store = Store::in_memory().unwrap();
        for chunk in all.chunks(7) {
            let done = store.change(|store| {
                for event in chunk {
                    let (id, event) = event.clone().check().unwrap();
                    store.add(&id, &event, NOW)?;
                }
                Ok(())
            });
            done.unwrap();
        }
        let (again, _) = store.messages("g-gteam", &Part::Newest, 2000).unwrap();
        let again: Vec<_> = again.into_iter().map(|m| (m.id, m.spot, m.text)).collect();
        let expected: Vec<_> = expected.into_iter().map(|m| (m.0, m.1, m.2)).collect();
        assert_eq!(again, expected, "seed {seed}");
    }
}

#[test]
fn only_the_author_can_change_a_message() {
    let mut world = World::new(PAIR, &[]);
    let id = say(world.at("dana1"), "p-aben", "Mine", NOW);
    world.settle(NOW);
    assert!(world.at("dben1").edit(&id, "Yours", NOW).is_err());
    assert!(world.at("dben1").delete(&id, NOW).is_err());
    // Someone who has changed the program can still say it.
    let of = id.clone();
    let wrong = [
        event(
            "dben1-900",
            ana(),
            What::Edit {
                of: of.clone(),
                text: "Yours".into(),
            },
        ),
        event("dben1-901", ana(), What::Delete { of }),
    ];
    let ben = Sender {
        device: "dben1".into(),
        person: "aben".into(),
    };
    world
        .at("dana1")
        .receive(&ben, packet(wrong.into()), false, NOW);
    assert_eq!(world.texts("dana1", "p-aben"), ["Mine"]);
    assert!(!world.all("dana1", "p-aben")[0].is_edited);

    // Another own device can.
    let own = say(world.at("dben1"), "p-aana", "Ours", NOW);
    world.settle(NOW);
    world
        .at("dben2")
        .edit(&own, "All of ours", NOW + 1)
        .unwrap();
    world.settle(NOW + 1);
    assert_eq!(world.texts("dana1", "p-aben")[1], "All of ours");
}

#[test]
fn nobody_can_write_as_someone_else() {
    let mut world = World::new(PAIR, &[]);
    let ben = Sender {
        device: "dben1".into(),
        person: "aben".into(),
    };
    let core = world.at("dana1");
    let mut as_own = event("dben1-3", ana(), text("From Ana?"));
    as_own.by = "aeve".into();
    let events = vec![
        event("dana1-1", ana(), text("Not mine")),
        event("dben2-1", ana(), text("Of my other device")),
        event("../x-1", ana(), text("Nothing")),
        as_own,
        event("dben1-4", Place::With("aeve".into()), text("Elsewhere")),
        event("dben1-5", Place::Group("gteam".into()), text("In a group")),
    ];
    let answer = core.receive(&ben, packet(events), false, NOW);
    assert_eq!(answer.taken, ["dben1-3", "dben1-4"]);
    let refused = [
        ("dana1-1".to_owned(), Why::Never),
        ("dben2-1".to_owned(), Why::Never),
        ("dben1-5".to_owned(), Why::Later),
    ];
    assert_eq!(answer.refused, refused);
    // Whatever they say, it is a conversation with them, and it is from them.
    let all = world.all("dana1", "p-aben");
    assert!(all.len() == 2 && all.iter().all(|m| m.author == "aben"));
    let core = world.at("dana1");
    assert_eq!(core.store.talks().unwrap(), ["p-aben"]);

    // Nobody gets what is for our own devices.
    let ask = Packet {
        history: Some(Default::default()),
        ..Packet::default()
    };
    assert_eq!(core.receive(&ben, ask.clone(), false, NOW).history, None);
    let stranger = Sender {
        device: "dnew".into(),
        person: String::new(),
    };
    assert_eq!(core.receive(&stranger, ask, false, NOW), Answer::default());
}

#[test]
fn numbers_that_go_back() {
    let mut world = World::new(PAIR, &[]);
    let first = say(world.at("dana1"), "p-aben", "Before", NOW);
    world.settle(NOW);
    // It was restored from a backup, and the clock is wrong as well.
    let mut core = Core::new(Store::in_memory().unwrap());
    core.set_roster(roster("ana", 1, PAIR, &[]), NOW);
    let same = say(&mut core, "p-aben", "After", NOW);
    assert_eq!(first, same);
    world.cores.insert("dana1".into(), core);
    world.settle(NOW);
    // The others keep the first one, and it doesn't happen again.
    assert_eq!(world.texts("dben1", "p-aana"), ["Before"]);
    assert_eq!(world.state("dana1", &same), State::Failed);
    let next = say(world.at("dana1"), "p-aben", "Again", 5);
    assert_ne!(next, same);
    world.settle(NOW);
    assert_eq!(world.texts("dben1", "p-aana"), ["Before", "Again"]);
}

#[test]
fn deleting_leaves_nothing() {
    let mut world = World::new(PAIR, &[]);
    let id = say(world.at("dana1"), "p-aben", "Secret", NOW);
    world
        .at("dana1")
        .edit(&id, "Secret as well", NOW + 1)
        .unwrap();
    world.settle(NOW + 1);
    assert_eq!(
        world
            .at("dben1")
            .store
            .search("secr", None, 9)
            .unwrap()
            .len(),
        1
    );
    world.at("dben1").react(&id, "👍", false, NOW + 1).unwrap();
    world.at("dana1").delete(&id, NOW + 2).unwrap();
    world.settle(NOW + 2);
    for device in ["dana1", "dben1", "dben2"] {
        let store = &world.cores[device].store;
        let page = store.page(0).unwrap();
        assert!(
            !serde_json::to_string(&page).unwrap().contains("Secret"),
            "{device}"
        );
        assert!(store.search("secret", None, 9).unwrap().is_empty());
        assert!(store.message(&id).unwrap().unwrap().is_gone);
        assert!(store.reactions(&id).unwrap().is_empty());
        assert_eq!(store.unread("p-aana").unwrap().0, 0);
    }
    assert!(world.at("dana1").edit(&id, "Back", NOW + 3).is_err());
}

#[test]
fn what_is_about_a_message_that_comes_later() {
    let mut world = World::new(PAIR, &[]);
    let ben = Sender {
        device: "dben1".into(),
        person: "aben".into(),
    };
    let of = "dben1-10".to_owned();
    let early = vec![
        event(
            "dben1-11",
            ana(),
            What::Edit {
                of: of.clone(),
                text: "New".into(),
            },
        ),
        event(
            "dben1-12",
            ana(),
            What::React {
                of: of.clone(),
                with: "👍".into(),
                gone: false,
            },
        ),
    ];
    let core = world.at("dana1");
    core.receive(&ben, packet(early), false, NOW);
    assert!(core.store.last("p-aben").unwrap().is_none());
    core.receive(
        &ben,
        packet(vec![event(&of, ana(), text("Old"))]),
        false,
        NOW,
    );
    let last = core.store.last("p-aben").unwrap().unwrap();
    assert!(last.text == "New" && last.is_edited);
    assert_eq!(
        core.store.reactions(&of).unwrap(),
        [("aben".to_owned(), "👍".to_owned())]
    );
    // The old text can't be found any more.
    assert!(core.store.search("old", None, 9).unwrap().is_empty());
}

#[test]
fn who_is_in_a_group() {
    let all: Places = &[("ana", 1), ("ben", 1), ("cid", 1)];
    let mut world = World::new(all, &["ana", "ben"]);
    let before = say(world.at("dana1"), "g-gteam", "Before", NOW);
    world.settle(NOW);
    assert!(
        world
            .at("dcid1")
            .write("g-gteam", "Hi", Vec::new(), None, NOW)
            .is_err()
    );

    // Cid joins, but Ben's device doesn't know yet.
    let both = ["ana", "ben", "cid"];
    world
        .at("dana1")
        .set_roster(roster("ana", 1, all, &both), NOW);
    world
        .at("dcid1")
        .set_roster(roster("cid", 1, all, &both), NOW);
    let joined = say(world.at("dcid1"), "g-gteam", "Hello", NOW + MINUTE);
    world.settle(NOW + MINUTE);
    assert_eq!(world.texts("dana1", "g-gteam"), ["Before", "Hello"]);
    assert_eq!(world.texts("dben1", "g-gteam"), ["Before"]);
    assert_eq!(world.state("dcid1", &joined), State::Waiting);
    world
        .at("dben1")
        .set_roster(roster("ben", 1, all, &both), NOW);
    world.settle(NOW + 10 * MINUTE);
    assert_eq!(world.texts("dben1", "g-gteam"), ["Before", "Hello"]);
    // What was there before isn't for Cid, nor is anything about it.
    world
        .at("dana1")
        .edit(&before, "Before Cid", NOW + 10 * MINUTE)
        .unwrap();
    world.settle(NOW + 10 * MINUTE);
    assert_eq!(world.texts("dcid1", "g-gteam"), ["Hello"]);
    let page = world.cores["dcid1"].store.page(0).unwrap();
    assert!(!serde_json::to_string(&page).unwrap().contains("Before Cid"));

    // Ben leaves while something is on the way, which doesn't arrive any more.
    let late = say(
        world.at("dana1"),
        "g-gteam",
        "Without Ben",
        NOW + 20 * MINUTE,
    );
    world
        .at("dana1")
        .set_roster(roster("ana", 1, all, &["ana", "cid"]), NOW);
    world
        .at("dcid1")
        .set_roster(roster("cid", 1, all, &["ana", "cid"]), NOW);
    world.settle(NOW + 20 * MINUTE);
    assert_eq!(world.texts("dben1", "g-gteam").len(), 2);
    assert_eq!(world.state("dana1", &late), State::Delivered);
    // Nor does anyone take what Ben still sends.
    say(
        world.at("dben1"),
        "g-gteam",
        "I'm still here",
        NOW + 21 * MINUTE,
    );
    world.settle(NOW + 21 * MINUTE);
    assert_eq!(world.texts("dana1", "g-gteam").len(), 3);
}

#[test]
fn while_the_service_starts_nobody_has_left() {
    let mut world = World::new(PAIR, &["ana", "ben"]);
    say(world.at("dana1"), "g-gteam", "One", NOW);
    let id = say(world.at("dana1"), "p-aben", "Two", NOW);
    world.at("dana1").set_roster(Roster::default(), NOW);
    let starting = Roster {
        is_ready: true,
        ..Roster::default()
    };
    world.at("dana1").set_roster(starting, NOW);
    assert_eq!(world.at("dana1").title("p-aben"), "BEN");
    world
        .at("dana1")
        .set_roster(roster("ana", 1, PAIR, &["ana", "ben"]), NOW);
    world.settle(NOW);
    assert_eq!(world.texts("dben1", "g-gteam"), ["One"]);
    assert_eq!(world.texts("dben2", "p-aana"), ["Two"]);
    assert_eq!(world.state("dana1", &id), State::Delivered);
}

#[test]
fn a_letter_and_its_receipt() {
    let mut world = World::new(&[("ana", 1), ("ben", 1)], &[]);
    let id = say(world.at("dana1"), "p-aben", "Later", NOW);
    let letter = world.at("dana1").packet("dben1", false, NOW).unwrap();
    world.at("dana1").posted("dben1", &letter, NOW);
    assert_eq!(world.state("dana1", &id), State::Sent);
    // It isn't put there again.
    assert_eq!(world.at("dana1").packet("dben1", false, NOW + DAY), None);
    let sender = world.sender("dana1", "dben1");
    for _ in 0..2 {
        let answer = world
            .at("dben1")
            .receive(&sender, letter.clone(), true, NOW + DAY);
        assert_eq!(answer.taken, [id.clone()]);
    }
    assert_eq!(world.texts("dben1", "p-aana"), ["Later"]);
    assert_eq!(world.at("dben1").take_news().len(), 1);
    // The receipt is a letter as well.
    let receipt = world.at("dben1").packet("dana1", false, NOW + DAY).unwrap();
    assert_eq!(receipt.got, [id.clone()]);
    world.at("dben1").posted("dana1", &receipt, NOW + DAY);
    assert_eq!(world.at("dben1").packet("dana1", false, NOW + DAY), None);
    let sender = world.sender("dben1", "dana1");
    world.at("dana1").receive(&sender, receipt, true, NOW + DAY);
    assert_eq!(world.state("dana1", &id), State::Delivered);
}

#[test]
fn a_letter_from_a_group_that_nobody_knows_yet() {
    let all: Places = &[("ana", 1), ("ben", 1)];
    let mut world = World::new(all, &[]);
    let ben = Sender {
        device: "dben1".into(),
        person: "aben".into(),
    };
    let team = || Place::Group("gteam".into());
    let many = |from: usize| -> Vec<_> {
        let ids = from..from + MOST_EVENTS;
        ids.map(|n| event(&format!("dben1-{n}"), team(), text("Hi")))
            .collect()
    };
    let core = world.at("dana1");
    assert_eq!(
        core.receive(&ben, packet(many(1)), true, NOW).taken.len(),
        200
    );
    // There is a limit to that.
    let answer = core.receive(&ben, packet(many(201)), true, NOW);
    assert!(answer.taken.is_empty() && answer.refused.len() == 200);
    assert!(core.store.talks().unwrap().is_empty());
    core.set_roster(roster("ana", 1, all, &["ana", "ben"]), NOW);
    assert_eq!(world.texts("dana1", "g-gteam").len(), 200);
    assert!(world.at("dana1").store.held().unwrap().is_empty());
}

#[test]
fn held_letters_are_forgotten() {
    let mut world = World::new(&[("ana", 1), ("ben", 1)], &[]);
    let ben = Sender {
        device: "dben1".into(),
        person: "aben".into(),
    };
    let one = event("dben1-1", Place::Group("gteam".into()), text("Hi"));
    let core = world.at("dana1");
    core.receive(&ben, packet(vec![one]), true, NOW);
    core.tidy(NOW + 6 * DAY);
    assert_eq!(core.store.held().unwrap().len(), 1);
    core.tidy(NOW + 8 * DAY);
    assert!(core.store.held().unwrap().is_empty());
}

#[test]
fn after_a_restart() {
    let mut name = [0; 8];
    getrandom::fill(&mut name).unwrap();
    let name = format!("byo-messages-{}", u64::from_ne_bytes(name));
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("messages.db");
    let mut world = World::new(PAIR, &[]);
    let start = |world: &mut World| {
        let mut core = Core::new(Store::open(&path).unwrap());
        core.set_roster(roster("ana", 1, PAIR, &[]), NOW);
        world.cores.insert("dana1".into(), core);
    };
    start(&mut world);
    let id = say(world.at("dana1"), "p-aben", "Still there", NOW);
    // Ben has it, but the answer never came.
    let sent = world.at("dana1").packet("dben1", true, NOW).unwrap();
    let sender = world.sender("dana1", "dben1");
    world.at("dben1").receive(&sender, sent, false, NOW);
    start(&mut world);
    assert_eq!(world.state("dana1", &id), State::Waiting);
    world.settle(NOW);
    assert_eq!(world.state("dana1", &id), State::Delivered);
    assert_eq!(world.texts("dben1", "p-aana"), ["Still there"]);
    assert_eq!(world.at("dben1").take_news().len(), 1);
    drop(world);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn it_fails_after_a_month() {
    let mut world = World::new(PAIR, &[]);
    let id = say(world.at("dana1"), "p-aben", "Hi", NOW);
    let core = world.at("dana1");
    core.tidy(NOW + 29 * DAY);
    assert_eq!(world.state("dana1", &id), State::Waiting);
    let core = world.at("dana1");
    core.tidy(NOW + 31 * DAY);
    let message = core.store.message(&id).unwrap().unwrap();
    let progress = core.progress(&message);
    assert_eq!(progress.state, Some(State::Failed));
    assert!(progress.reason.contains("30 days") && progress.people == ["aben"]);
    core.retry(&id, NOW + 31 * DAY).unwrap();
    world.settle(NOW + 31 * DAY);
    assert_eq!(world.state("dana1", &id), State::Delivered);
}

/// A new device gets all that was before, in parts, and goes on where it was cut off.
#[test]
fn history() {
    let all: Places = &[("ana", 1), ("ben", 1)];
    let mut world = World::new(all, &[]);
    let mut last = String::new();
    for i in 0..450 {
        last = say(world.at("dben1"), "p-aana", &format!("Number {i}"), NOW + i);
    }
    world.settle(NOW + 500);
    world
        .at("dben1")
        .set_roster(roster("ben", 1, PAIR, &[]), NOW);
    let mut new = Core::new(Store::in_memory().unwrap());
    new.set_roster(roster("ben", 2, PAIR, &[]), NOW);
    world.cores.insert("dben2".into(), new);
    world.owners.insert("dben2".into(), "ben".into());

    let ask = world.at("dben2").packet("dben1", true, NOW + 600).unwrap();
    let own = world.sender("dben2", "dben1");
    let answer = world
        .at("dben1")
        .receive(&own, ask.clone(), false, NOW + 600);
    assert!(answer.history.as_ref().unwrap().more);
    world.at("dben2").answered("dben1", &ask, answer, NOW + 600);
    assert_eq!(world.texts("dben2", "p-aana").len(), 200);
    // It isn't there for a while, and doesn't begin anew.
    let away = |is_online| {
        let mut roster = roster("ben", 2, PAIR, &[]);
        roster.devices.get_mut("dben1").unwrap().is_online = is_online;
        roster
    };
    world.at("dben2").set_roster(away(false), NOW);
    world.at("dben2").set_roster(away(true), NOW);
    let ask = world.at("dben2").packet("dben1", true, NOW + 700).unwrap();
    assert_eq!(ask.history.unwrap().after, 200);
    world.settle(NOW + 800);
    assert_eq!(
        world.texts("dben2", "p-aana"),
        world.texts("dben1", "p-aana")
    );
    // Old messages aren't news, and were read already.
    assert!(world.at("dben2").take_news().is_empty());
    assert_eq!(world.at("dben2").store.unread("p-aana").unwrap().0, 0);
    assert_eq!(world.all("dben2", "p-aana")[449].id, last);
}

/// Another device of ours can be faster than the mailbox. Someone still has to hear about it, but only of what is new.
#[test]
fn news_from_an_own_device() {
    let mut world = World::new(PAIR, &[]);
    world.settle(NOW - DAY);
    let read = say(world.at("dana1"), "p-aben", "Read", NOW);
    world.carry("dana1", "dben1", NOW);
    world.at("dben1").mark_read("p-aana", &read);
    let unread = say(world.at("dana1"), "p-aben", "Unread", NOW + 1);
    world.carry("dana1", "dben1", NOW + 1);
    for is_online in [false, true] {
        let mut roster = roster("ben", 2, PAIR, &[]);
        roster.devices.get_mut("dben1").unwrap().is_online = is_online;
        world.at("dben2").set_roster(roster, NOW + 1);
    }
    world.carry("dben2", "dben1", NOW + 2);
    assert_eq!(world.at("dben2").take_news(), [unread]);
    world.settle(NOW + 2);
    assert!(world.at("dben2").take_news().is_empty());
}

#[test]
fn a_new_device_of_someone_else() {
    let mut world = World::new(&[("ana", 1), ("ben", 1)], &[]);
    let mut without = roster("ana", 1, &[("ana", 1), ("ben", 1)], &[]);
    without.devices.remove("dben1");
    world.at("dana1").set_roster(without, NOW);
    let id = say(world.at("dana1"), "p-aben", "Hi", NOW);
    assert_eq!(world.state("dana1", &id), State::Waiting);
    let known = roster("ana", 1, &[("ana", 1), ("ben", 1)], &[]);
    world.at("dana1").set_roster(known, NOW);
    world.settle(NOW);
    assert_eq!(world.state("dana1", &id), State::Delivered);
}

#[test]
fn blocked() {
    let all: Places = &[("ana", 1), ("ben", 1), ("cid", 1)];
    let team = ["ana", "ben", "cid"];
    let mut world = World::new(all, &team);
    let id = say(world.at("dana1"), "p-aben", "Hi", NOW);
    let mut new = roster("ana", 1, all, &team);
    let ben = new.people.get_mut("aben").unwrap();
    (ben.is_accepted, ben.is_blocked) = (false, true);
    world.at("dana1").set_roster(new, NOW);
    assert_eq!(world.state("dana1", &id), State::Failed);
    let why = world
        .at("dana1")
        .write("p-aben", "Hi", Vec::new(), None, NOW);
    assert_eq!(why.unwrap_err(), "You have blocked BEN.");
    say(world.at("dana1"), "g-gteam", "To Cid", NOW);
    let theirs = say(world.at("dben1"), "g-gteam", "From Ben", NOW + 1);
    world.settle(NOW + 1);
    assert_eq!(world.texts("dana1", "g-gteam"), ["To Cid"]);
    assert_eq!(world.texts("dben1", "g-gteam"), ["From Ben"]);
    // Ben doesn't notice.
    assert_eq!(world.state("dben1", &theirs), State::Delivered);
}

#[test]
fn limits() {
    let mut world = World::new(PAIR, &[]);
    let core = world.at("dana1");
    assert!(
        core.write("p-aben", &"x".repeat(70_000), Vec::new(), None, NOW)
            .is_err()
    );
    assert!(core.write("p-aben", " \n ", Vec::new(), None, NOW).is_err());
    assert!(
        core.write("p-aben", "", vec![File::default(); 21], None, NOW)
            .is_err()
    );
    assert!(core.write("x", "Hi", Vec::new(), None, NOW).is_err());
    let id = say(core, "p-aben", "Hi", NOW);
    assert!(core.react(&id, "not a reaction", false, NOW).is_err());

    let ben = Sender {
        device: "dben1".into(),
        person: "aben".into(),
    };
    let many = (1..=MOST_EVENTS + 1).map(|n| event(&format!("dben1-{n}"), ana(), text("x")));
    let answer = core.receive(&ben, packet(many.collect()), false, NOW);
    assert_eq!(answer, Answer::default());
    // One person can't fill a message with reactions, or the disk with messages.
    let signs = (1..=100).map(|n| {
        let with = char::from_u32(0x1F600 + n).unwrap().to_string();
        event(
            &format!("dben1-{n}"),
            ana(),
            What::React {
                of: id.clone(),
                with,
                gone: false,
            },
        )
    });
    core.receive(&ben, packet(signs.collect()), false, NOW);
    assert_eq!(core.store.reactions(&id).unwrap().len(), 20);
    let mut taken = 100;
    for i in 1..40_usize {
        let ids = i * 1000..i * 1000 + MOST_EVENTS;
        let many = ids.map(|n| event(&format!("dben1-{n}"), ana(), text("x")));
        taken += core
            .receive(&ben, packet(many.collect()), false, NOW)
            .taken
            .len();
    }
    assert_eq!(taken, 5000);
}

#[test]
fn searching() {
    let mut world = World::new(PAIR, &[]);
    let core = world.at("dana1");
    say(core, "p-aben", "Café at \"noon\"", NOW);
    say(core, "p-aben", "Something else", NOW + 1);
    let count = |text: &str| core.store.search(text, None, 9).unwrap().len();
    assert_eq!(count("cafe noo"), 1);
    assert_eq!(count("noon caf"), 1);
    // Nothing in it is an operator.
    for odd in ["NOT", "\"", "a AND", "text:noon", "*", "(", "noon OR else"] {
        assert_eq!(count(odd), 0, "{odd}");
    }
    assert!(
        core.store
            .search("noon", Some("p-aeve"), 9)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn older_messages() {
    let mut world = World::new(PAIR, &[]);
    let core = world.at("dana1");
    let ids: Vec<_> = (0..50).map(|i| say(core, "p-aben", "x", NOW + i)).collect();
    let (newest, is_more) = core.messages("p-aben", &Part::Newest, 20).unwrap();
    assert!(is_more && newest.len() == 20 && newest[0].id == ids[30]);
    let before = Part::Before(ids[30].clone());
    let (older, is_more) = core.messages("p-aben", &before, 30).unwrap();
    assert!(!is_more && older.len() == 30 && older[29].id == ids[29]);
    let from = Part::From(ids[10].clone());
    let (rest, is_more) = core.messages("p-aben", &from, 100).unwrap();
    assert!(is_more && rest.len() == 40 && rest[0].id == ids[10]);
}

#[test]
fn times_that_are_shown() {
    let mut world = World::new(PAIR, &[]);
    let ben = Sender {
        device: "dben1".into(),
        person: "aben".into(),
    };
    let core = world.at("dana1");
    let far = Event {
        time: NOW + 4000 * DAY,
        ..event("dben1-1", ana(), text("Far"))
    };
    core.receive(&ben, packet(vec![far]), false, NOW);
    let message = core.store.last("p-aben").unwrap().unwrap();
    assert_eq!(core.time_of(&message), NOW);
    // What is written after it comes after it, and isn't in the future either.
    let id = say(core, "p-aben", "Near", NOW + 5);
    let last = core.store.last("p-aben").unwrap().unwrap();
    assert!(last.id == id && core.time_of(&last) == NOW + 5);
}

// -- What other programs see ---------------------------------------------------------------------

#[derive(Clone, Default)]
struct Sent(Arc<Mutex<Vec<String>>>);

impl Files for Sent {
    fn send(&self, key: &str, path: &std::path::Path, devices: &[String]) {
        let line = format!("{key} {} {}", path.display(), devices.join(" "));
        self.0.lock().unwrap().push(line);
    }

    fn accept(&self, transfer: &str) {
        self.0.lock().unwrap().push(format!("accept {transfer}"));
    }
}

struct Office {
    desk: Desk,
    out: Box<dyn Fn() -> String>,
    files: Sent,
    jobs: Receiver<(String, Receiver<Job>)>,
    lanes: Vec<(String, Receiver<Job>)>,
    letters: Receiver<String>,
    now: i64,
}

const PEOPLE: &str = r#"
    +link-account devices:account state=ready
    +linked-device devices:dana1 name=Desk own this state=online
    +linked-device devices:dben1 name="Ben's phone" person=devices:aben state=online
    +linked-person devices:aben name=Ben state=accepted
    +linked-person devices:acid name=Cid state=accepted
    +linked-device devices:dcid1 name=Desk person=devices:acid state=offline
    +linked-group devices:gteam name=Team shared state=member
    +group-member devices:m1 group=devices:gteam person=devices:aben state=member
    +group-member devices:m2 group=devices:gteam person=devices:acid state=member
    +opener apps:opener
"#;

impl Office {
    fn new() -> Self {
        let (out, take) = test_out();
        let (sender, jobs) = channel();
        let files = Sent::default();
        let (asked, letters) = channel();
        let start = move |device, jobs| drop(sender.send((device, jobs)));
        let desk = Desk::new(
            out.clone(),
            Core::new(Store::in_memory().unwrap()),
            door::asker(out),
            Box::new(files.clone()),
            (
                Box::new(start),
                Box::new(move |id: &str| drop(asked.send(id.to_owned()))),
            ),
        );
        let mut office = Self {
            desk,
            out: Box::new(take),
            files,
            jobs,
            lanes: Vec::new(),
            letters,
            now: NOW,
        };
        office.desk.start(NOW);
        office.send(PEOPLE);
        office
    }

    fn turn(&mut self) -> String {
        self.desk.tick(self.now);
        self.desk.tell(self.now);
        self.lanes.extend(self.jobs.try_iter());
        (self.out)()
    }

    fn send(&mut self, payload: &str) -> String {
        let commands = byo::parser::parse(payload).unwrap();
        self.desk.take(Input::Commands(commands), self.now);
        self.turn()
    }

    /// The next thing that goes to a device
    fn job(&mut self, device: &str) -> Option<Job> {
        let lane = self.lanes.iter().find(|(d, _)| d == device)?;
        lane.1.try_recv().ok()
    }

    fn done(&mut self, device: &str, job: Job, trip: Trip) -> String {
        self.desk
            .take(Input::Done(device.into(), job, trip), self.now);
        self.turn()
    }

    fn from_ben(&mut self, events: Vec<Event>) -> String {
        let (sender, answer) = channel();
        let ben = Sender {
            device: "dben1".into(),
            person: "aben".into(),
        };
        self.desk
            .take(Input::Packet(ben, packet(events), sender), self.now);
        assert!(answer.try_recv().is_ok());
        self.turn()
    }
}

fn has(out: &str, all: &[&str]) {
    for one in all {
        assert!(out.contains(one), "{one} isn't in {out}");
    }
}

#[test]
fn objects_and_notifications() {
    let mut office = Office::new();
    let out = office.from_ben(vec![
        event("dben1-1", ana(), text("Lunch?")),
        event("dben1-2", ana(), text("\u{1b}_B -view x \u{1b}\\")),
    ]);
    has(
        &out,
        &[
            "+conversation p-aben title=Ben",
            "unread=2",
            "last-by=Ben",
            "+notification new-p-aben",
            "category=im.received",
            "+action reply-p-aben label=Reply",
            "same=message-dben1-2",
        ],
    );
    // Text of others can't end a sequence and begin another one.
    assert!(!out.contains("\u{1b}_B -view"), "{out}");
    let out = office.send("?messages 5 messages:all conversation=p-aben");
    has(
        &out,
        &[
            ".messages 5 messages=",
            "Lunch?",
            "unread=2",
            "first-unread=dben1-1",
        ],
    );
    let out = office.send("!activate 0 reply-p-aben seat=compositor:seat");
    has(
        &out,
        &[
            "!ack activate 0",
            "?open",
            "apps:opener url=byo-chat:p-aben",
            "-notification new-p-aben",
        ],
    );

    // Nobody has to hear about what is on the screen.
    office.send("?look 6 messages:all conversation=p-aben");
    let out = office.from_ben(vec![event("dben1-3", ana(), text("Now?"))]);
    assert!(!out.contains("+notification"), "{out}");
    office.now += 2 * MINUTE;
    let out = office.from_ben(vec![event("dben1-4", ana(), text("Hello?"))]);
    has(&out, &["+notification new-p-aben"]);
    let out = office.send("?mark-read 7 messages:all conversation=p-aben");
    has(&out, &["-notification new-p-aben", "unread=0"]);
    office.send("?mute 8 messages:all conversation=p-aben");
    let out = office.from_ben(vec![event("dben1-5", ana(), text("Quiet"))]);
    assert!(
        out.contains(" muted") && !out.contains("+notification"),
        "{out}"
    );
    has(&out, &["@messages all version=", "unread=0"]);
}

#[test]
fn requests() {
    let mut office = Office::new();
    let out = office.send("?write 1 messages:all conversation=g-gteam text=\"Hi all\"");
    has(
        &out,
        &[
            ".write 1 message=dana1-",
            "+conversation g-gteam title=Team",
            "last-own",
        ],
    );
    // Ben is there, and Cid gets a letter.
    let direct = office.job("dben1").unwrap();
    assert!(!direct.is_letter && direct.packet.events.len() == 1);
    let id = direct.packet.events[0].id.clone();
    let taken = Answer {
        taken: vec![id.clone()],
        ..Answer::default()
    };
    office.done("dben1", direct, Trip::Answered(taken));
    let letter = office.job("dcid1").unwrap();
    assert!(letter.is_letter);
    office.done("dcid1", letter, Trip::Failed(byo_peers::Error::NotReady));
    let out = office.send("?messages 2 messages:all conversation=g-gteam");
    has(&out, &["waiting", "Cid"]);
    // It doesn't try all the time.
    assert!(office.job("dcid1").is_none());
    office.now += MINUTE;
    office.turn();
    let letter = office.job("dcid1").unwrap();
    office.done("dcid1", letter, Trip::Posted);
    let out = office.send(&format!("?edit 3 messages:all message={id} text=Hello"));
    assert!(out.contains(".edit 3") && !out.contains("error"), "{out}");
    let out = office.send("?find 4 messages:all text=hell");
    has(&out, &["Hello", "Team"]);
    let out = office.send("?write 5 messages:all conversation=p-anobody text=Hi");
    has(&out, &[".write 5 error="]);
    let out = office.send("?dance 6 messages:all ?write 7 messages:other text=Hi");
    has(
        &out,
        &[".dance 6 error=unhandled", ".write 7 error=unhandled"],
    );
}

#[test]
fn a_device_that_was_there() {
    let mut office = Office::new();
    office.send("?write 1 messages:all conversation=p-aben text=Hi");
    let job = office.job("dben1").unwrap();
    office.done("dben1", job, Trip::Failed(byo_peers::Error::Lost));
    let job = office.job("dben1").unwrap();
    assert!(job.is_letter && job.packet.events.len() == 1);
    let out = office.done("dben1", job, Trip::Posted);
    has(&out, &["+conversation p-aben"]);
    has(
        &office.send("?messages 2 messages:all conversation=p-aben"),
        &["sent"],
    );
    // Once it is there again, it doesn't have to wait for its mailbox.
    office.send("@linked-device devices:dben1 state=offline");
    office.send("@linked-device devices:dben1 state=online");
    let job = office.job("dben1").unwrap();
    assert!(!job.is_letter && job.packet.events.len() == 1);
}

#[test]
fn a_device_that_was_reported_as_lost() {
    let mut office = Office::new();
    office.send("?write 1 messages:all conversation=p-aben text=Hi");
    let job = office.job("dben1").unwrap();
    office.done("dben1", job, Trip::Failed(byo_peers::Error::ReportedLost));
    // There is no letter to it, either.
    assert!(office.job("dben1").is_none());
    office.now += MINUTE;
    office.turn();
    let job = office.job("dben1").unwrap();
    assert!(!job.is_letter && job.packet.events.len() == 1);
}

#[test]
fn who_is_writing() {
    let mut office = Office::new();
    let (sender, _answer) = channel();
    let ben = Sender {
        device: "dben1".into(),
        person: "aben".into(),
    };
    let writing = Packet {
        writing: Some(ana()),
        ..Packet::default()
    };
    office.desk.take(Input::Packet(ben, writing, sender), NOW);
    has(&office.turn(), &["writing=Ben"]);
    office.now += 10_000;
    let out = office.turn();
    assert!(
        out.contains("+conversation p-aben") && !out.contains("writing"),
        "{out}"
    );
    office.send("?writing 1 messages:all conversation=p-aben");
    assert!(office.job("dben1").unwrap().packet.writing.is_some());
    assert!(office.job("dcid1").is_none());
}

#[test]
fn files() {
    let mut office = Office::new();
    let file = std::env::current_exe().unwrap();
    let path = file.to_str().unwrap();
    let out = office.send(&format!(
        "?write 1 messages:all conversation=p-aben paths=\"{path}\""
    ));
    has(&out, &[".write 1 message="]);
    let sent = office.files.0.lock().unwrap().join("\n");
    assert!(
        sent.contains("/0 ") && sent.contains(path) && sent.ends_with("dben1"),
        "{sent}"
    );
    let out = office.send("?write 2 messages:all conversation=p-aben paths=/surely/not");
    has(&out, &["“not” can’t be read."]);

    // A small picture comes by itself, and anything else only if someone wants it.
    let files = ["a.png image/png", "b.zip application/zip"].map(|f| {
        let (name, kind) = f.split_once(' ').unwrap();
        File {
            name: name.into(),
            size: 100,
            kind: kind.into(),
        }
    });
    let what = What::Text {
        text: String::new(),
        files: files.into(),
        reply: None,
    };
    office.from_ben(vec![event("dben1-1", ana(), what)]);
    office.send(
        "+transfer transfer:t1 for=\"dben1-1/0\" device=devices:dben1 direction=in state=asks total=100
         +transfer transfer:t2 for=\"dben1-1/1\" device=devices:dben1 direction=in state=asks total=100",
    );
    let all = office.files.0.lock().unwrap().join("\n");
    assert!(
        all.contains("accept transfer:t1") && !all.contains("t2"),
        "{all}"
    );
    office.send("?save 3 messages:all message=dben1-1 file=1");
    let all = office.files.0.lock().unwrap().join("\n");
    assert!(all.contains("accept transfer:t2"), "{all}");
    let state = format!("@transfer transfer:t1 state=done path=\"{path}\"");
    has(&office.send(&state), &["+conversation p-aben"]);
    has(
        &office.send("?messages 4 messages:all conversation=p-aben"),
        &[path],
    );
}

#[test]
fn letters_that_have_come() {
    let mut office = Office::new();
    office.send(
        "+mail-item devices:m1 service=chat device=devices:dben1
         +mail-item devices:m2 service=other device=devices:dben1
         +mail-item devices:m3 service=chat device=devices:dgone",
    );
    assert_eq!(
        office.letters.try_iter().collect::<Vec<_>>(),
        ["devices:m1", "devices:m3"]
    );
    // Nobody asks twice.
    office.send("@linked-person devices:aben name=Benjamin");
    assert!(office.letters.try_recv().is_err());

    let letter = || Ok(Some(packet(vec![event("dben1-1", ana(), text("Later"))])));
    office
        .desk
        .take(Input::Letter("devices:m1".into(), letter()), NOW);
    let out = office.turn();
    has(
        &out,
        &[".mail-done devices:link id=devices:m1", "last=Later"],
    );
    // What nobody knows the sender of is only thrown away.
    office
        .desk
        .take(Input::Letter("devices:m3".into(), letter()), NOW);
    let out = office.turn();
    has(&out, &[".mail-done devices:link id=devices:m3"]);
    // One that can't be read now is asked for again.
    office.send("+mail-item devices:m4 service=chat device=devices:dben1");
    let failed = Err(byo_peers::Error::NotReady);
    office
        .desk
        .take(Input::Letter("devices:m4".into(), failed), NOW);
    assert!(!office.turn().contains("mail-done"));
    office.letters.try_iter().for_each(drop);
    office.now += 2 * 60 * MINUTE;
    office.turn();
    assert!(office.letters.try_iter().any(|id| id == "devices:m4"));
}
