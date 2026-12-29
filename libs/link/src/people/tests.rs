use super::*;
use crate::account::{Certificate, Info};
use crate::channel::peer_of;
use crate::grants::Now;
use crate::keys::{DeviceKeys, RecoveryKey};
use crate::testing::{Dice, recovery};

const NOW: u64 = 1_800_000_000_000;

fn device(number: u8) -> DeviceId {
    DeviceId([number; 32])
}

fn account(number: u8) -> AccountId {
    AccountId([number; 32])
}

fn someone(number: u8, state: PersonState) -> Person {
    Person {
        account: account(number),
        name: format!("P{number}"),
        groups: Vec::new(),
        contact: None,
        verified: false,
        state,
        address: None,
    }
}

fn info(name: &str) -> Info {
    Info {
        name: name.into(),
        kind: "laptop".into(),
        system: "Linux".into(),
    }
}

fn start(name: &str) -> (DeviceKeys, Log) {
    let keys = DeviceKeys::generate();
    let log = Log::create(&keys, &info("One"), recovery(), name, 1).unwrap();
    (keys, log)
}

fn met(keys: &DeviceKeys, log: &Log, verified: bool) -> Met {
    Met {
        account: log.account(),
        log: log.clone(),
        device: keys.id(),
        name: log.state().name.clone(),
        verified,
    }
}

/// Whatever devices do, and in whatever order they hear of it: in the end, all have the same.
#[test]
fn all_come_to_the_same() {
    for seed in 0..60 {
        let mut dice = Dice::new(seed);
        let mut all: Vec<Notes> = (1..=4).map(|number| Notes::new(device(number))).collect();
        // Clocks that are a bit wrong.
        let wrong: Vec<u64> = (0..4).map(|_| dice.below(240_000) as u64).collect();
        for step in 0..120u64 {
            let at = dice.below(4);
            let now = NOW + step * 20_000 + wrong[at];
            let number = dice.below(5) as u8;
            match dice.below(9) {
                0 | 1 => {
                    let state = *dice.pick(&[
                        PersonState::Asked,
                        PersonState::Asks,
                        PersonState::Accepted,
                        PersonState::Blocked,
                    ]);
                    all[at].put_person(&someone(number, state), now).unwrap();
                }
                2 => all[at].remove_person(&account(number), now),
                3 => drop(all[at].put_group(None, "Club", now)),
                4 => {
                    let groups = all[at].groups();
                    let id = &dice.pick(&groups).id;
                    all[at].remove_group(id, now);
                }
                5 => {
                    let mut grants = Grants::new();
                    all[at].give_grants(&mut grants);
                    let answer = *dice.pick(Answer::ALL);
                    grants.set(Grant::new(
                        Subject::Person(account(number)),
                        *dice.pick(Feature::ALL),
                        answer,
                    ));
                    all[at].take_grants(&grants, now);
                }
                _ => {
                    let from = all[dice.below(4)].to_bytes();
                    all[at].merge(&from, now).unwrap();
                }
            }
        }
        let now = NOW + 10_000_000;
        for _ in 0..2 {
            for (one, two) in [(0, 1), (1, 2), (2, 3), (3, 0), (0, 2), (1, 3)] {
                let (first, second) = (all[one].to_bytes(), all[two].to_bytes());
                all[one].merge(&second, now).unwrap();
                all[two].merge(&first, now).unwrap();
            }
        }
        let mut files = Vec::new();
        for notes in &all {
            assert_eq!(notes.digest(), all[0].digest(), "seed {seed}");
            assert_eq!(notes.persons(), all[0].persons());
            let mut grants = Grants::new();
            notes.give_grants(&mut grants);
            files.push(grants.text());
            // What was given is nothing new.
            assert!(!notes.clone().take_grants(&grants, now), "seed {seed}");
            let again = Notes::from_bytes(device(9), &notes.to_bytes()).unwrap();
            assert_eq!(again.digest(), notes.digest());
        }
        assert!(files.iter().all(|file| *file == files[0]));
    }
}

#[test]
fn who_was_blocked_stays_that() {
    let (mut one, mut two) = (Notes::new(device(1)), Notes::new(device(2)));
    one.put_person(&someone(7, PersonState::Accepted), NOW)
        .unwrap();
    two.merge(&one.to_bytes(), NOW).unwrap();
    one.set_state(&account(7), PersonState::Blocked, NOW + 1)
        .unwrap();
    // Later, but only the name.
    let person = Person {
        name: "Ben".into(),
        ..two.person(&account(7)).unwrap()
    };
    two.put_person(&person, NOW + 5000).unwrap();
    one.merge(&two.to_bytes(), NOW + 6000).unwrap();
    two.merge(&one.to_bytes(), NOW + 6000).unwrap();
    for notes in [&one, &two] {
        let person = notes.person(&account(7)).unwrap();
        assert_eq!(
            (person.state, &person.name[..]),
            (PersonState::Blocked, "Ben")
        );
    }
    // Nobody becomes verified by a note.
    two.put_person(
        &Person {
            verified: true,
            ..person
        },
        NOW + 7000,
    )
    .unwrap();
    assert!(!two.person(&account(7)).unwrap().verified);
}

#[test]
fn wrong_clocks() {
    let (mut one, mut two) = (Notes::new(device(1)), Notes::new(device(2)));
    let year = 365 * 24 * 3600 * 1000;
    one.put_group(None, "First", NOW + year).unwrap();
    one.put_person(&someone(1, PersonState::Asked), NOW + year)
        .unwrap();
    // Others don't take it.
    let merged = two.merge(&one.to_bytes(), NOW).unwrap();
    assert_eq!((merged.changed, two.persons().len()), (0, 0));
    assert!(merged.early >= 2);
    // Until its clock is right again.
    one.put_person(&someone(1, PersonState::Accepted), NOW + 10)
        .unwrap();
    assert_eq!(two.merge(&one.to_bytes(), NOW + 10).unwrap().early, 0);
    assert_eq!((two.digest(), two.groups().len()), (one.digest(), 2));
    assert!(!one.repair(NOW + 20));

    // A clock that is slow: what is written after something else counts, even so.
    let mut slow = Notes::new(device(3));
    slow.merge(&two.to_bytes(), NOW + 20).unwrap();
    slow.put_person(&someone(1, PersonState::Blocked), NOW - year)
        .unwrap();
    slow.put_person(&someone(1, PersonState::Asks), NOW - year)
        .unwrap();
    two.merge(&slow.to_bytes(), NOW + 30).unwrap();
    assert_eq!(two.person(&account(1)).unwrap().state, PersonState::Asks);
}

#[test]
fn notes_that_are_wrong() {
    let mut notes = Notes::new(device(1));
    for text in [
        "",
        "{}",
        "[]",
        "{\"version\":1}",
        "{\"version\":1,\"entries\":[{}]}",
    ] {
        assert!(notes.merge(text.as_bytes(), NOW).is_err(), "{text}");
    }
    assert_eq!(notes.merge(b"{\"version\":2}", NOW), Err(Error::Newer));
    let line = |key: &str, value: &str| {
        let stamp = Stamp {
            time: NOW,
            count: 0,
            by: device(2),
        };
        let entries = vec![Line {
            key: key.to_owned().into(),
            stamp,
            value: Some(value.to_owned().into()),
        }];
        serde_json::to_vec(&File {
            version: 1,
            entries,
        })
        .unwrap()
    };
    let person = format!("state:{}", account(1));
    let grant = format!("grant:shell:person:{}", account(1));
    for (key, value) in [
        ("", "1"),
        ("state:x", "\"accepted\""),
        (&person[..], "\"king\""),
        ("group:own", "{\"name\":\"x\"}"),
        ("group:../x", "{\"name\":\"x\"}"),
        (&grant[..], "{\"answer\":\"always\",\"until\":\"soon\"}"),
    ] {
        assert_eq!(
            notes.merge(&line(key, value), NOW),
            Ok(Merged::default()),
            "{key}"
        );
    }
    // From a newer version: it is for others.
    assert_eq!(notes.merge(&line("pets:1", "{}"), NOW).unwrap().changed, 1);
    assert_eq!(notes.entries.len(), 1);
    assert!(
        notes
            .merge(
                &line(
                    "group:a",
                    &format!("{{\"name\":\"{}\"}}", "x".repeat(LARGEST_ENTRY))
                ),
                NOW
            )
            .unwrap()
            .changed
            == 0
    );
}

#[test]
fn groups() {
    let mut notes = Notes::new(device(1));
    let names = |notes: &Notes| {
        notes
            .groups()
            .into_iter()
            .map(|group| group.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&notes), ["Friends"]);
    let id = notes.put_group(None, " Book\nClub ", NOW).unwrap();
    assert!(is_group_id(&id));
    assert_eq!(names(&notes), ["Friends", "Book Club"]);
    let groups = vec![id.clone(), "friends".into(), "nothing".into(), id.clone()];
    notes
        .put_person(
            &Person {
                groups,
                ..someone(1, PersonState::Accepted)
            },
            NOW,
        )
        .unwrap();
    assert_eq!(notes.person(&account(1)).unwrap().groups.len(), 2);
    assert_eq!(notes.put_group(Some(&id), "Books", NOW + 1), Ok(id.clone()));
    assert!(
        notes.put_group(Some("nothing"), "x", NOW).is_err()
            && notes.put_group(None, "\n", NOW).is_err()
    );
    assert!(
        notes.remove_group(&id, NOW + 2)
            && !notes.remove_group(&id, NOW + 3)
            && !notes.remove_group("friends", NOW + 3)
    );
    assert_eq!(notes.person(&account(1)).unwrap().groups, ["friends"]);
}

/// What can do the most is only allowed where someone has said that. But it can be forbidden from everywhere.
#[test]
fn grants_that_stay_here() {
    let to = || Subject::Device(device(5));
    let grant = |feature, answer| Grant::new(to(), feature, answer);
    let (mut one, mut two) = (Notes::new(device(1)), Notes::new(device(2)));
    let (mut here, mut there) = (Grants::new(), Grants::new());
    here.set(grant(Feature::Shell, Answer::Always));
    here.set(grant(Feature::Manage, Answer::Once));
    here.set(grant(Feature::Send, Answer::Always));
    assert!(one.take_grants(&here, NOW));
    two.merge(&one.to_bytes(), NOW).unwrap();
    assert!(two.give_grants(&mut there));
    assert_eq!(there.list(), [grant(Feature::Send, Answer::Always)]);
    assert!(!two.give_grants(&mut there) && !two.take_grants(&there, NOW + 1));
    assert!(!one.give_grants(&mut here));

    there.set(grant(Feature::Shell, Answer::Never));
    there.clear(&to(), Feature::Send);
    assert!(two.take_grants(&there, NOW + 2));
    one.merge(&two.to_bytes(), NOW + 2).unwrap();
    assert!(one.give_grants(&mut here));
    assert_eq!(
        here.list(),
        [
            grant(Feature::Shell, Answer::Never),
            grant(Feature::Manage, Answer::Once)
        ]
    );

    // Allowed here again: the other one only hears that it isn't forbidden any more.
    here.set(Grant {
        user: Some("guest".into()),
        ..grant(Feature::Shell, Answer::Always)
    });
    assert!(one.take_grants(&here, NOW + 3));
    assert!(!one.give_grants(&mut here));
    two.merge(&one.to_bytes(), NOW + 3).unwrap();
    assert!(two.give_grants(&mut there));
    assert!(there.list().is_empty());

    // Someone sends it anyway.
    let key = grant_key(Feature::Shell, &to());
    two.put(
        key,
        &Allowed {
            answer: Answer::Always,
            until: None,
        },
        NOW + 4,
    )
    .unwrap();
    assert!(!two.give_grants(&mut there) && there.list().is_empty());
    // A file that can't be read says nothing.
    assert!(
        !one.take_grants(&Grants::locked(), NOW + 5) && !one.give_grants(&mut Grants::locked())
    );
}

#[test]
fn who_that_is() {
    let ((me, own), (ben, bens), (eve, _)) = (start("Ana"), start("Ben"), start("Eve"));
    let mut people = People::new(Notes::new(me.id()));
    let peer = peer_of(&ben);
    assert_eq!(people.who(&own, &peer), None);
    people.met(met(&ben, &bens, true), &[], NOW).unwrap();
    let who = people.who(&own, &peer).unwrap();
    assert!(!who.own && !who.doubted && who.person == bens.account());
    assert_eq!(
        who.groups,
        [Membership {
            group: "friends".into(),
            kind: Kind::List,
            role: Role::Member
        }]
    );
    assert!(people.is_verified(&bens.account()));
    assert_eq!(people.who(&own, &peer_of(&eve)), None);
    // The ID of Ben with another key.
    assert_eq!(
        people.who(
            &own,
            &Peer {
                device: ben.id(),
                ..peer_of(&eve)
            }
        ),
        None
    );
    let mine = people.who(&own, &peer_of(&me)).unwrap();
    assert!(mine.own && !mine.confirmed && mine.groups.is_empty());

    people.block(&bens.account(), NOW).unwrap();
    assert_eq!(people.who(&own, &peer), None);
    assert!(people.accept(&bens.account(), NOW).is_err());
    people.remove(&bens.account(), NOW);
    assert!(people.log(&bens.account()).is_none() && people.notes.persons().is_empty());
    assert!(people.add_log(bens.clone(), NOW).is_err());
}

#[test]
fn asking_by_address() {
    let ((me, _), (ben, bens), (_, evas)) = (start("Ana"), start("Ben"), start("Eva"));
    let mut people = People::new(Notes::new(me.id()));
    let request = |log: &Log| Request {
        id: [1; 16],
        account: log.account(),
        name: log.state().name.clone(),
        log: log.clone(),
        device: ben.id(),
    };
    people.ask(bens.clone(), "ben@example.org", NOW).unwrap();
    assert_eq!(
        people.notes.person(&bens.account()).unwrap().state,
        PersonState::Asked
    );
    assert_eq!(
        people.check_address("Ben@example.org", &evas.account()),
        Err(Error::AddressChanged)
    );
    assert_eq!(
        people.ask(evas.clone(), "ben@example.org", NOW),
        Err(Error::AddressChanged)
    );
    // They have asked us, too.
    assert_eq!(people.asks(&request(&bens), NOW), Ok(PersonState::Accepted));
    assert_eq!(
        people.notes.person(&bens.account()).unwrap().groups,
        ["friends"]
    );

    assert_eq!(people.asks(&request(&evas), NOW), Ok(PersonState::Asks));
    assert_eq!(people.asks(&request(&evas), NOW), Ok(PersonState::Asks));
    assert!(
        people.unconfirmed(NOW + REMIND).contains(&bens.account())
            && people.unconfirmed(NOW + REMIND - 1).is_empty()
    );
    assert!(!people.unconfirmed(NOW + REMIND).contains(&evas.account()));
    people.block(&evas.account(), NOW).unwrap();
    assert_eq!(people.asks(&request(&evas), NOW), Ok(PersonState::Blocked));
    assert!(people.ask(evas.clone(), "eva@example.org", NOW).is_err());
}

/// Someone gets back in to the account of a person that we know. It could be them, or a thief.
#[test]
fn another_era() {
    let ((me, own), (ben, bens)) = (start("Ana"), start("Ben"));
    let account = bens.account();
    let mut people = People::new(Notes::new(me.id()));
    people.met(met(&ben, &bens, true), &[], NOW).unwrap();
    let mut other = people.clone();

    let new = DeviceKeys::generate();
    let mut later = bens.clone();
    later
        .recover(
            recovery(),
            &RecoveryKey::from_bytes(&[43; 32]),
            &new,
            &info("New"),
            5,
        )
        .unwrap();
    people.add_log(later.clone(), NOW + 1).unwrap();
    assert!(!people.is_verified(&account) && !people.notes.person(&account).unwrap().verified);
    let at = Now::default();
    for keys in [&ben, &new] {
        let who = people.who(&own, &peer_of(keys)).unwrap();
        assert!(who.doubted);
        // Friends can always see that, otherwise.
        assert_eq!(
            Grants::new().answer(&who, Feature::Presence, at),
            Answer::Ask
        );
    }
    // A link proves nothing.
    people.met(met(&new, &later, false), &[], NOW + 2).unwrap();
    assert!(people.who(&own, &peer_of(&new)).unwrap().doubted);

    // It was Ben. The device that was stolen gets nothing any more.
    people.met(met(&new, &later, true), &[], NOW + 3).unwrap();
    assert!(people.is_verified(&account) && !people.who(&own, &peer_of(&new)).unwrap().doubted);
    assert_eq!(people.who(&own, &peer_of(&ben)), None);

    // Another own device hears of that, before it has the log and after it.
    other
        .notes
        .merge(&people.notes.to_bytes(), NOW + 4)
        .unwrap();
    other.follow();
    assert!(!other.is_verified(&account) && other.who(&own, &peer_of(&ben)).is_none());
    other.add_log(later.clone(), NOW + 5).unwrap();
    assert!(!other.who(&own, &peer_of(&new)).unwrap().doubted);
    assert_eq!(other.who(&own, &peer_of(&ben)), None);
    assert_eq!(other.log(&account).unwrap().state().era, later.state().era);
}

#[test]
fn it_was_not_them() {
    let ((me, own), (ben, mut bens)) = (start("Ana"), start("Ben"));
    let mut people = People::new(Notes::new(me.id()));
    people.met(met(&ben, &bens, true), &[], NOW).unwrap();
    let thief = DeviceKeys::generate();
    let mut stolen = bens.clone();
    stolen
        .recover(
            recovery(),
            &RecoveryKey::from_bytes(&[44; 32]),
            &thief,
            &info("Thief"),
            5,
        )
        .unwrap();
    people.add_log(stolen.clone(), NOW).unwrap();
    // Ben goes on with another device, and compares the digits there.
    let phone = DeviceKeys::generate();
    bens.add(
        &ben,
        &Certificate::new(&phone, &info("Phone"), &bens.account(), &bens.state().era).unwrap(),
        false,
    )
    .unwrap();
    people.met(met(&phone, &bens, true), &[], NOW + 1).unwrap();
    assert!(people.is_verified(&bens.account()));
    assert!(!people.who(&own, &peer_of(&phone)).unwrap().doubted);
    assert_eq!(people.who(&own, &peer_of(&thief)), None);
}

#[test]
fn a_device_changes_its_account() {
    let ((one, _), (ben, bens)) = (start("Ana"), start("Ben"));
    let mut old = People::new(Notes::new(one.id()));
    let club = old.notes.put_group(None, "Club", NOW).unwrap();
    old.met(met(&ben, &bens, true), &[&club], NOW).unwrap();
    old.notes
        .put_person(&someone(1, PersonState::Blocked), NOW)
        .unwrap();
    old.notes
        .put_person(&someone(2, PersonState::Accepted), NOW)
        .unwrap();
    old.notes
        .put_person(&someone(3, PersonState::Accepted), NOW)
        .unwrap();
    let mut new = Notes::new(one.id());
    new.put_person(&someone(1, PersonState::Accepted), NOW)
        .unwrap();
    new.put_person(&someone(2, PersonState::Blocked), NOW)
        .unwrap();
    // The third is the account that it comes into.
    assert_eq!(new.take_over(&old.notes, &account(3), NOW + 1), Ok(1));
    let state = |number: u8| new.person(&account(number)).map(|person| person.state);
    assert_eq!(
        [state(1), state(2), state(3)],
        [Some(PersonState::Blocked), Some(PersonState::Blocked), None]
    );
    let person = new.person(&bens.account()).unwrap();
    assert!(person.verified && person.groups == [club]);
    assert_eq!(new.take_over(&old.notes, &account(3), NOW + 2), Ok(0));
}
