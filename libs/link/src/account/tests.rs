use std::sync::OnceLock;

use super::operation::{Action, Signed};
use super::*;
use crate::channel::peer_of;
use crate::keys::{DeviceKeys, RecoveryKey, TransportSecret};
use crate::testing::Dice;
use crate::{AccountId, DeviceId, Error, OpHash};

/// Making the public part takes a while, so all tests share them.
fn recovery(number: usize) -> &'static RecoveryKey {
    static KEYS: [OnceLock<RecoveryKey>; 3] = [const { OnceLock::new() }; 3];
    KEYS[number].get_or_init(|| RecoveryKey::from_bytes(&[number as u8 + 1; 32]))
}

fn info(name: &str) -> Info {
    Info {
        name: name.into(),
        kind: "laptop".into(),
        system: "Linux".into(),
    }
}

fn start() -> (DeviceKeys, Log) {
    let keys = DeviceKeys::generate();
    let log = Log::create(&keys, &info("One"), recovery(0), "Ana", 1000).unwrap();
    (keys, log)
}

fn certificate(log: &Log, keys: &DeviceKeys, name: &str) -> Certificate {
    Certificate::new(keys, &info(name), &log.account(), &log.state().era).unwrap()
}

fn join(log: &mut Log, by: &DeviceKeys, name: &str) -> DeviceKeys {
    let keys = DeviceKeys::generate();
    let new = certificate(log, &keys, name);
    log.add(by, &new, false).unwrap();
    keys
}

fn give(to: &mut Log, from: &Log) -> Report {
    let operations = from.since(&to.heads());
    to.insert_all(operations.iter().map(|operation| &operation[..]))
}

fn both(one: &mut Log, two: &mut Log) {
    give(one, two);
    give(two, one);
    assert_eq!(one.heads(), two.heads());
}

fn devices(log: &Log) -> Vec<DeviceId> {
    log.state().devices.keys().copied().collect()
}

fn sorted(keys: &[&DeviceKeys]) -> Vec<DeviceId> {
    let mut ids: Vec<DeviceId> = keys.iter().map(|keys| keys.id()).collect();
    ids.sort();
    ids
}

fn forge(keys: &DeviceKeys, parents: Vec<OpHash>, action: Action) -> Vec<u8> {
    Signed::new(&Signer::Device(keys), parents, action)
        .unwrap()
        .bytes
}

#[test]
fn a_new_device_gets_all() {
    let (one, mut log) = start();
    let first = log.key(&one).unwrap();
    let two = join(&mut log, &one, "Two");
    assert_eq!(devices(&log), sorted(&[&one, &two]));
    assert_eq!(
        log.state().devices[&two.id()].added,
        Added::Device(one.id())
    );
    assert_eq!(log.state().devices[&one.id()].added, Added::First);
    assert!(
        log.state()
            .key
            .as_ref()
            .is_some_and(|key| key.clean && key.missing.is_empty())
    );
    // The same key, as nobody is gone.
    assert!(log.key(&two).unwrap() == first);
    let what: Vec<What> = log.history().into_iter().map(|entry| entry.what).collect();
    assert_eq!(
        what,
        [What::Created, What::Key, What::Added(two.id()), What::Key]
    );
    // Again is fine, and nothing happens.
    let length = log.len();
    let again = certificate(&log, &two, "Two");
    log.add(&one, &again, false).unwrap();
    assert_eq!(log.len(), length);
    let stranger = DeviceKeys::generate();
    assert_eq!(log.add(&stranger, &again, false), Err(Error::NotMember));
    assert_eq!(log.rename(&stranger, "Eve"), Err(Error::NotMember));
    assert!(log.key(&stranger).is_err());
}

/// The laptop of Ben never signed that it belongs to Eve.
#[test]
fn nobody_can_claim_the_device_of_another() {
    let (ben, bens) = start();
    let (eve, mut eves) = start();
    let for_ben = certificate(&bens, &DeviceKeys::generate(), "Two");
    assert_eq!(eves.add(&eve, &for_ben, false), Err(Error::WrongAccount));
    let genesis = Certificate::aimed(
        &ben,
        &info("One"),
        &AccountId([0; 32]),
        super::operation::Aim::New,
    )
    .unwrap();
    assert_eq!(eves.add(&eve, &genesis, false), Err(Error::WrongAccount));
    let wrong_era = Certificate::new(
        &DeviceKeys::generate(),
        &info("Two"),
        &eves.account(),
        &OpHash([1; 32]),
    )
    .unwrap();
    assert_eq!(eves.add(&eve, &wrong_era, false), Err(Error::WrongAccount));
    // Someone with exchanged keys says that they are another device.
    let renewed = certificate(&eves, &DeviceKeys::generate().renewed(), "Two");
    assert_eq!(eves.add(&eve, &renewed, false), Err(Error::Signature));
    // The connection of a device that is there already.
    let mut twin = DeviceKeys::generate();
    twin.transport = TransportSecret::from_bytes(&eve.transport.to_bytes());
    let twin = certificate(&eves, &twin, "Two");
    assert!(matches!(
        eves.add(&eve, &twin, false),
        Err(Error::NotAllowed(_))
    ));
    assert_eq!(devices(&eves), [eve.id()]);
}

#[test]
fn removing() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    let old = log.key(&two).unwrap();
    let sealed = old.seal("test", b"notes").unwrap();
    let mut far = log.clone();
    log.remove(&one, &two.id()).unwrap();
    assert_eq!(devices(&log), [one.id()]);
    assert!(log.state().removed.contains(&two.id()));
    let new = log.key(&one).unwrap();
    assert!(new != old && new.generation == old.generation + 1);
    assert_eq!(log.key(&two).err(), Some(Error::NotMember));
    // With its key it can open the old one, but not the new one.
    assert!(log.keys(&two).iter().all(|key| *key != new));
    assert!(
        log.keys(&one)
            .iter()
            .any(|key| key.open("test", &sealed).is_ok_and(|text| text == b"notes"))
    );

    // What it does without knowing that doesn't count, and neither do the devices that it adds.
    far.rename(&two, "Mallory").unwrap();
    let three = join(&mut far, &two, "Three");
    far.remove(&three, &one.id()).unwrap();
    both(&mut log, &mut far);
    assert_eq!(log.state(), far.state());
    assert_eq!(devices(&log), [one.id()]);
    assert_eq!(log.state().name, "Ana");
    assert!(
        log.history()
            .iter()
            .any(|entry| !entry.counts && entry.what == What::Renamed)
    );
    // It never comes back.
    let again = certificate(&log, &two, "Two");
    assert!(matches!(
        log.add(&one, &again, false),
        Err(Error::NotAllowed(_))
    ));
    assert_eq!(
        log.remove(&one, &DeviceId([1; 32])),
        Err(Error::UnknownDevice)
    );
}

#[test]
fn signing_out() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    log.remove(&two, &two.id()).unwrap();
    assert!(!log.is_member(&two));
    assert!(!log.state().key.as_ref().unwrap().clean);
    assert_eq!(log.tidy(&one), Ok(true));
    assert_eq!(log.tidy(&one), Ok(false));
    assert!(log.state().key.as_ref().unwrap().clean);
}

#[test]
fn both_are_gone_if_they_remove_each_other() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    let three = join(&mut log, &one, "Three");
    let mut other = log.clone();
    log.remove(&one, &two.id()).unwrap();
    other.remove(&two, &one.id()).unwrap();
    both(&mut log, &mut other);
    assert_eq!(log.state(), other.state());
    assert_eq!(devices(&log), [three.id()]);
    // Both know keys that were made, so the last one makes another.
    log.tidy(&three).unwrap();
    assert!(log.key(&three).is_ok() && log.state().key.as_ref().unwrap().clean);
    assert!(log.key(&one).is_err() && log.key(&two).is_err());
}

#[test]
fn taking_back_what_a_thief_did() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    log.rename(&two, "Good").unwrap();
    let last = log.history().last().unwrap().hash;
    log.rename(&two, "Bad").unwrap();
    let three = join(&mut log, &two, "Three");
    assert_eq!(devices(&log).len(), 3);
    // Whoever is only there because of it can't be the one who does it.
    assert!(matches!(
        log.clone()
            .remove_since(&three, &one.id(), Some(OpHash(log.account().0))),
        Err(Error::NotAllowed(_))
    ));
    log.remove_since(&one, &two.id(), Some(last)).unwrap();
    assert_eq!(devices(&log), [one.id()]);
    assert_eq!(log.state().name, "Good");
}

/// A removed device pretends that it did something before.
#[test]
fn nothing_is_dated_back() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    let before = log.heads();
    log.remove(&one, &two.id()).unwrap();
    let state = log.state().clone();
    let late = forge(&two, before, Action::Name("Mallory".into()));
    assert_eq!(log.insert(&late), Ok(Inserted::New));
    assert_eq!(log.state(), &state);
    let after = forge(&two, log.heads(), Action::Name("Mallory".into()));
    assert_eq!(log.insert(&after), Err(Error::NotMember));
}

#[test]
fn at_the_same_time() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    let mut other = log.clone();
    log.rename(&one, "Left").unwrap();
    other.rename(&two, "Right").unwrap();
    let change = Change {
        name: Some("Desk".into()),
        ..Change::default()
    };
    other.update(&two, &one.id(), &change).unwrap();
    both(&mut log, &mut other);
    assert_eq!(log.state(), other.state());
    assert!(["Left", "Right"].contains(&&log.state().name[..]));
    assert_eq!(log.state().devices[&one.id()].name, "Desk");
    // Whoever has seen both decides.
    log.rename(&one, "Ana Lima").unwrap();
    assert_eq!(log.state().name, "Ana Lima");
}

#[test]
fn shared_devices_can_not_do_much() {
    let (one, mut log) = start();
    let tv = DeviceKeys::generate();
    let new = certificate(&log, &tv, "TV");
    log.add(&one, &new, true).unwrap();
    assert!(log.state().devices[&tv.id()].shared);
    assert!(log.key(&tv).is_err());
    assert_eq!(log.tidy(&tv), Ok(false));
    assert!(matches!(log.rename(&tv, "TV"), Err(Error::NotAllowed(_))));
    assert!(matches!(
        log.remove(&tv, &one.id()),
        Err(Error::NotAllowed(_))
    ));
    let own = Change {
        shared: Some(false),
        ..Change::default()
    };
    assert!(matches!(
        log.update(&tv, &tv.id(), &own),
        Err(Error::NotAllowed(_))
    ));
    let name = Change {
        name: Some("Kitchen".into()),
        ..Change::default()
    };
    log.update(&tv, &tv.id(), &name).unwrap();
    assert!(matches!(
        log.update(&tv, &one.id(), &name),
        Err(Error::NotAllowed(_))
    ));
    assert_eq!(log.state().devices[&tv.id()].name, "Kitchen");

    // A device that becomes one had the key.
    let two = join(&mut log, &one, "Two");
    let old = log.key(&one).unwrap();
    log.update(
        &one,
        &two.id(),
        &Change {
            shared: Some(true),
            ..Change::default()
        },
    )
    .unwrap();
    assert!(log.key(&one).unwrap() != old);
    assert!(log.key(&two).is_err());
}

#[test]
fn new_keys_for_the_same_device() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    let old = log.key(&two).unwrap();
    let before = log.heads();
    let new = two.renewed();
    log.new_keys(&two, &new).unwrap();
    assert!(log.is_member(&new) && !log.is_member(&two));
    assert_eq!(devices(&log), sorted(&[&one, &new]));
    assert!(log.key(&new).unwrap() != old);
    assert!(
        log.keys(&new).iter().any(|key| *key == old),
        "what was sealed before can still be opened"
    );
    // Whoever has the old key can't do anything with it, now or earlier.
    assert_eq!(log.rename(&two, "Mallory"), Err(Error::NotMember));
    let late = forge(&two, before, Action::Name("Mallory".into()));
    log.insert(&late).unwrap();
    assert_eq!(log.state().name, "Ana");
    // Only the device itself, with keys that are its own.
    assert_eq!(
        log.new_keys(&one, &new.renewed()),
        Err(Error::UnknownDevice)
    );

    let mut moved = new.clone();
    moved.transport = TransportSecret::generate();
    log.new_transport(&new, &moved.transport).unwrap();
    assert!(log.state().by_peer(&peer_of(&moved)).is_some());
    assert!(log.state().by_peer(&peer_of(&new)).is_none());
    assert!(matches!(
        log.new_transport(&new, &one.transport),
        Err(Error::NotAllowed(_))
    ));
}

#[test]
fn all_three_keys_have_to_be_right() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    let right = peer_of(&two);
    assert!(log.state().by_peer(&right).is_some());
    let wrong = peer_of(&one);
    let mixed = [
        crate::channel::Peer {
            transport: wrong.transport,
            ..right.clone()
        },
        crate::channel::Peer {
            sign: wrong.sign.clone(),
            ..right.clone()
        },
        crate::channel::Peer {
            device: wrong.device,
            ..right
        },
    ];
    assert!(mixed.iter().all(|peer| log.state().by_peer(peer).is_none()));
}

#[test]
fn the_recovery_key_for_other_devices() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    let shared = log.share_recovery(&one, recovery(0)).unwrap();
    assert_eq!(shared.len(), 1);
    assert_eq!(
        *log.open_recovery(&two, &shared[0].1).unwrap().to_bytes(),
        *recovery(0).to_bytes()
    );
    assert!(log.open_recovery(&one, &shared[0].1).is_err());
    assert!(matches!(
        log.share_recovery(&one, recovery(1)),
        Err(Error::OtherRecovery)
    ));
    let mut changed = log.clone();
    changed.set_recovery(&two, recovery(1)).unwrap();
    assert!(matches!(
        changed.open_recovery(&two, &shared[0].1),
        Err(Error::OtherRecovery)
    ));
    assert!(
        changed.state().key.as_ref().unwrap().clean,
        "the old recovery key can't open the new key"
    );
    assert!(matches!(
        changed.set_recovery(&two, recovery(1)),
        Err(Error::NotAllowed(_))
    ));
}

/// All about getting back in, in one test, as each signature takes a second.
#[test]
fn eras() {
    let (one, mut ones) = start();
    let two = join(&mut ones, &one, "Two");
    let three = join(&mut ones, &one, "Three");
    let old = ones.state().era;
    let old_key = ones.key(&one).unwrap();
    let (mut twos, mut threes) = (ones.clone(), ones.clone());

    // Someone gets back in, from what the server has.
    let new = DeviceKeys::generate();
    let mut news = Log::read(&ones.account(), &ones.to_bytes()).unwrap();
    assert!(matches!(
        news.clone()
            .recover(recovery(1), recovery(2), &new, &info("New"), 5),
        Err(Error::OtherRecovery)
    ));
    assert!(matches!(
        news.clone()
            .recover(recovery(0), recovery(0), &new, &info("New"), 5),
        Err(Error::NotAllowed(_))
    ));
    news.recover(recovery(0), recovery(1), &new, &info("New"), 5)
        .unwrap();
    let era = news.state().era;
    assert_eq!(devices(&news), [new.id()]);
    assert_eq!(news.state().devices[&new.id()].added, Added::Recovery);
    assert_eq!(news.state().name, "Ana");
    assert!(
        news.keys(&new).iter().any(|key| *key == old_key),
        "backups can be opened"
    );
    assert!(news.key(&new).unwrap() != old_key);
    assert!(
        news.eras().is_empty(),
        "the one before isn't another way that it could be"
    );

    // The others see it, and nothing changes for them.
    let state = ones.state().clone();
    give(&mut ones, &news);
    assert_eq!(ones.state(), &state);
    assert!(ones.state().by_peer(&peer_of(&new)).is_none());
    assert_eq!(ones.elsewhere(&peer_of(&new)), Some(era));
    assert_eq!(ones.elsewhere(&peer_of(&two)), None);
    let seen = ones.eras();
    assert_eq!(
        (
            seen.len(),
            seen[0].id,
            seen[0].device.id,
            seen[0].time,
            seen[0].current
        ),
        (1, era, new.id(), 5, true)
    );
    // They still do things together, which the new one doesn't take part in.
    ones.rename(&one, "Ana Lima").unwrap();
    both(&mut ones, &mut twos);
    assert_eq!(twos.state().name, "Ana Lima");
    give(&mut news, &ones);
    assert_eq!(
        (&news.state().name[..], devices(&news)),
        ("Ana", vec![new.id()])
    );
    assert_eq!(news.state_in(&old).unwrap(), ones.state());
    // Nobody can be brought there, and nobody can bring themselves there or the new one here.
    assert_eq!(ones.enter(&one, &era), Err(Error::NotMember));
    let theirs = certificate(&ones, &DeviceKeys::generate(), "Four");
    assert_eq!(news.add(&new, &theirs, false), Err(Error::WrongAccount));
    let mixed = forge(&one, ones.heads(), Action::Name("Both".into()));
    assert!(ones.insert(&mixed).is_err(), "nothing connects two eras");

    // “This Wasn't Me” is a message to the others.
    twos.refuse(&two, &era).unwrap();
    twos.refuse(&two, &era).unwrap();
    both(&mut ones, &mut twos);
    assert_eq!(
        ones.state().refused[&era]
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [two.id()]
    );
    assert!(twos.refuse(&two, &OpHash([1; 32])).is_err());

    // One rejoins. The others don't, and still trust each other.
    let agreed = ones.rejoin(&one, &info("One"), &era).unwrap();
    news.add(&new, &agreed, false).unwrap();
    give(&mut ones, &news);
    assert!(
        ones.state().by_peer(&peer_of(&new)).is_none(),
        "not before it is said here"
    );
    ones.enter(&one, &era).unwrap();
    assert_eq!(devices(&ones), sorted(&[&one, &new]));
    assert!(ones.key(&one).unwrap() == news.key(&new).unwrap());
    assert!(ones.state().by_peer(&peer_of(&two)).is_none());
    give(&mut twos, &ones);
    give(&mut threes, &twos);
    assert_eq!(devices(&threes), sorted(&[&one, &two, &three]));
    assert_eq!(threes.state(), twos.state());
    // The new key isn't for those that stayed.
    assert!(
        twos.keys(&two)
            .iter()
            .all(|key| *key != news.key(&new).unwrap())
    );

    // A thief has the old recovery key, and a server shows each device something else.
    let thief = DeviceKeys::generate();
    let mut thiefs = twos.clone();
    thiefs
        .recover(recovery(0), recovery(2), &thief, &info("Thief"), 6)
        .unwrap();
    let other = thiefs.state().era;
    let tricked = threes.rejoin(&three, &info("Three"), &era).unwrap();
    assert!(
        thiefs.add(&thief, &tricked, false).is_err(),
        "agreeing to one era isn't agreeing to another"
    );
    give(&mut threes, &thiefs);
    assert_eq!(threes.eras().len(), 2);
    assert!(threes.state().by_peer(&peer_of(&thief)).is_none());
    // Whoever falls for it is in that one, and the others don't trust it more or less than before.
    let tricked = threes.rejoin(&three, &info("Three"), &other).unwrap();
    thiefs.add(&thief, &tricked, false).unwrap();
    give(&mut threes, &thiefs);
    threes.enter(&three, &other).unwrap();
    both(&mut ones, &mut threes);
    both(&mut twos, &mut threes);
    both(&mut news, &mut threes);
    both(&mut twos, &mut news);
    assert_eq!(devices(&ones), sorted(&[&one, &new]));
    assert_eq!(devices(&threes), sorted(&[&three, &thief]));
    assert_eq!(devices(&twos), sorted(&[&one, &two, &three]));
    assert!(
        ones.state().by_peer(&peer_of(&thief)).is_none()
            && ones.state().by_peer(&peer_of(&three)).is_none()
    );
    assert_eq!(ones.elsewhere(&peer_of(&thief)), Some(other));
    for era in [old, era, other] {
        assert_eq!(ones.state_in(&era), threes.state_in(&era));
        assert_eq!(ones.state_in(&era), twos.state_in(&era));
    }

    // It is still so after a restart, also in another order.
    let again = Log::from_bytes(&ones.to_bytes()).unwrap();
    assert_eq!((again.state(), again.heads()), (ones.state(), ones.heads()));
    let mut mixed = ones.since(&[]);
    let mut other_way = Log::from_bytes(&start_of(&ones)).unwrap();
    mixed.reverse();
    assert_eq!(
        other_way
            .insert_all(mixed.iter().map(|one| &one[..]))
            .refused,
        0
    );
    assert_eq!(other_way.heads(), ones.heads());
    assert_eq!(other_way.state_in(&era), ones.state_in(&era));

    // Where the recovery key was replaced before, everybody sees that an old one was used.
    let mut changed = Log::from_bytes(&start_of(&ones)).unwrap();
    let before = changed.clone();
    let late = DeviceKeys::generate();
    let mut lates = before;
    lates
        .recover(recovery(0), recovery(2), &late, &info("Late"), 7)
        .unwrap();
    changed.set_recovery(&one, recovery(1)).unwrap();
    give(&mut changed, &lates);
    assert!(!changed.eras()[0].current);
}

/// A log with only its first operation.
fn start_of(log: &Log) -> Vec<u8> {
    let first = &log.since(&[])[0];
    let mut bytes = b"byo-log-v1\0".to_vec();
    bytes.extend(log.account().0);
    bytes.extend((first.len() as u32).to_be_bytes());
    bytes.extend(first);
    bytes
}

#[test]
fn what_is_read_is_checked() {
    let (one, mut log) = start();
    join(&mut log, &one, "Two");
    let bytes = log.to_bytes();
    assert_eq!(
        Log::read(&log.account(), &bytes).unwrap().state(),
        log.state()
    );
    assert!(matches!(
        Log::read(&AccountId([3; 32]), &bytes),
        Err(Error::WrongAccount)
    ));
    let mut dice = Dice::new(1);
    for _ in 0..60 {
        let mut broken = bytes.clone();
        let at = dice.below(broken.len());
        broken[at] ^= 1 << dice.below(8);
        assert!(Log::read(&log.account(), &broken).is_err(), "byte {at}");
        assert!(
            Log::from_bytes(&bytes[..at]).is_err()
                || Log::from_bytes(&bytes[..at]).unwrap().len() < log.len()
        );
    }
    // From the account of someone else.
    let (_, other) = start();
    let foreign = other.since(&[]);
    assert_eq!(log.insert(&foreign[0]), Err(Error::WrongAccount));
    assert_eq!(log.insert(&foreign[1]), Ok(Inserted::Waiting));
    assert_eq!(log.missing(), [OpHash(other.account().0)]);
}

#[test]
fn a_copy_of_a_device() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    let mut copy = log.clone();
    copy.rename(&one, "Copy").unwrap();
    log.rename(&two, "Other").unwrap();
    let new = |from: &Log, to: &Log| from.since(&to.heads());
    let is_copy = |log: &Log, keys, operations: Vec<Vec<u8>>| {
        log.is_from_a_copy(keys, operations.iter().map(|one| &one[..]))
    };
    assert!(is_copy(&log, &one, new(&copy, &log)));
    assert!(!is_copy(&copy, &one, new(&log, &copy)));
    assert!(!is_copy(&log, &two, new(&copy, &log)));
    give(&mut log, &copy);
    assert!(!is_copy(&log, &one, copy.since(&[])));
}

#[test]
fn whatever_waits_is_limited() {
    let (one, mut log) = start();
    for number in 0..400u32 {
        let mut parent = [7; 32];
        parent[..4].copy_from_slice(&number.to_be_bytes());
        let lost = forge(&one, vec![OpHash(parent)], Action::Name("x".into()));
        assert_eq!(log.insert(&lost), Ok(Inserted::Waiting));
    }
    assert!(log.missing().len() <= 256);
}

/// A device can't keep others from removing it by filling the log.
#[test]
fn a_full_log() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    let mut count = 0;
    while log.rename(&two, &format!("Name {count}")).is_ok() {
        count += 1;
        assert!(count <= MOST_OPERATIONS);
    }
    assert_eq!(log.rename(&one, "Ana"), Err(Error::Full));
    log.remove(&one, &two.id()).unwrap();
    assert_eq!(devices(&log), [one.id()]);
    assert!(log.key(&one).is_ok());
}

#[test]
fn comparing_and_completing() {
    let (one, mut log) = start();
    let mut other = log.clone();
    for number in 0..12 {
        join(&mut log, &one, &format!("Device {number}"));
    }
    let Sync::Heads { heads, .. } = Sync::heads(&other) else {
        panic!()
    };
    let parts = Sync::answers(&log, &heads);
    for (at, part) in parts.iter().enumerate() {
        let json = serde_json::to_vec(part).unwrap();
        assert!(json.len() < crate::frame::LARGEST);
        assert!(matches!(part, Sync::Operations { more, .. } if *more == (at + 1 < parts.len())));
        serde_json::from_slice::<Sync>(&json)
            .unwrap()
            .take(&mut other)
            .unwrap();
    }
    assert_eq!(other.heads(), log.heads());
    assert_eq!(other.state(), log.state());
    let (_, mut stranger) = start();
    assert_eq!(parts[0].take(&mut stranger), Err(Error::WrongAccount));
}

/// Devices do random things without knowing of each other, and tell each other in random order, twice, and with parts missing.
#[test]
fn all_come_to_the_same() {
    let mut removed = 0;
    for seed in 0..10 {
        let mut dice = Dice::new(seed);
        let (one, log) = start();
        let mut all = vec![(one, log)];
        for step in 0..45 {
            let at = dice.below(all.len());
            let (keys, mut log) = all[at].clone();
            match dice.below(10) {
                0 | 1 if all.len() < 6 && log.is_member(&keys) => {
                    let new = join(&mut log, &keys, &format!("Device {step}"));
                    all.push((new, log.clone()));
                }
                2 => {
                    let whom =
                        *dice.pick(&all.iter().map(|(keys, _)| keys.id()).collect::<Vec<_>>());
                    let _ = log.remove(&keys, &whom);
                }
                3 => {
                    let hashes: Vec<OpHash> =
                        log.history().iter().map(|entry| entry.hash).collect();
                    let whom = all[dice.below(all.len())].0.id();
                    let _ = log.remove_since(&keys, &whom, Some(*dice.pick(&hashes)));
                }
                4 => drop(log.rename(&keys, &format!("Name {step}"))),
                5 => {
                    let whom = all[dice.below(all.len())].0.id();
                    let _ = log.update(
                        &keys,
                        &whom,
                        &Change {
                            name: Some(format!("Called {step}")),
                            ..Change::default()
                        },
                    );
                }
                6 => {
                    let new = keys.renewed();
                    if log.new_keys(&keys, &new).is_ok() {
                        all[at].0 = new;
                    }
                }
                _ => {
                    let from = all[dice.below(all.len())].1.clone();
                    let mut operations = from.since(&log.heads());
                    dice.mix(&mut operations);
                    let lost = dice.below(3);
                    let count = operations.len().saturating_sub(lost);
                    log.insert_all(operations[..count].iter().map(|one| &one[..]));
                }
            }
            all[at].1 = log;
        }
        // In the end, each hears from all, in an order of its own.
        let everything: Vec<Vec<u8>> = all.iter().flat_map(|(_, log)| log.since(&[])).collect();
        let mut expected: Option<Log> = None;
        for (_, log) in &mut all {
            let mut order: Vec<&[u8]> = everything.iter().map(|one| &one[..]).collect();
            dice.mix(&mut order);
            for part in order.chunks(100).chain([&order[..]]) {
                assert_eq!(log.insert_all(part.iter().copied()).refused, 0);
            }
            assert!(log.missing().is_empty());
            let expected = expected.get_or_insert_with(|| log.clone());
            assert_eq!(log.heads(), expected.heads(), "seed {seed}");
            assert_eq!(log.state(), expected.state(), "seed {seed}");
        }
        let mut log = expected.unwrap();
        removed += log.state().removed.len();
        // Those that are left can get a key that nobody else has.
        let left: Vec<DeviceKeys> = all
            .iter()
            .map(|(keys, _)| keys.clone())
            .filter(|keys| log.is_member(keys))
            .collect();
        for _ in 0..3 {
            for keys in &left {
                log.tidy(keys).unwrap();
            }
        }
        for (keys, _) in &all {
            assert_eq!(
                log.key(keys).is_ok(),
                left.iter().any(|one| one.id() == keys.id()) && log.is_member(keys),
                "seed {seed}"
            );
        }
        assert!(left.is_empty() || log.state().key.as_ref().unwrap().clean);
    }
    assert!(removed > 5, "something has happened");
}

/// Also in devices that come later, and after somebody got back in.
#[test]
fn the_account_of_a_child() {
    let (one, mut log) = start();
    let group = crate::GroupId([5; 32]);
    log.set_managed(&one, &group).unwrap();
    let length = log.len();
    log.set_managed(&one, &group).unwrap();
    assert_eq!(log.len(), length);
    let new = DeviceKeys::generate();
    log.recover(recovery(0), recovery(1), &new, &info("New"), 5)
        .unwrap();
    assert!(log.state().managed.contains(&group));
    assert_eq!(
        Log::from_bytes(&log.to_bytes()).unwrap().state(),
        log.state()
    );
}

/// A device that was lost hears that it was removed, and nothing more.
#[test]
fn what_a_removed_device_learns() {
    let (one, mut log) = start();
    let two = join(&mut log, &one, "Two");
    let lost = join(&mut log, &one, "Lost");
    let mut old = log.clone();
    assert!(log.until_removal(&lost.id()).is_empty());
    // Both remove it, and one of them has added another device before that.
    let mut other = log.clone();
    let before = join(&mut other, &two, "Before");
    other.remove(&two, &lost.id()).unwrap();
    log.remove(&one, &lost.id()).unwrap();
    both(&mut log, &mut other);
    let later = join(&mut log, &one, "Later");
    log.rename(&one, "Later").unwrap();

    let parts = log.until_removal(&lost.id());
    for part in &parts {
        part.take(&mut old).unwrap();
    }
    assert!(old.missing().is_empty());
    assert!(!old.is_member(&lost) && old.state().removed.contains(&lost.id()));
    assert_eq!(devices(&old), sorted(&[&one, &two]));
    assert_eq!(old.state().name, "Ana");
    for known in [&one, &two, &before, &later, &DeviceKeys::generate()] {
        assert!(log.until_removal(&known.id()).is_empty());
    }
    // Someone else who says that they are this device gets nothing.
    let eve = DeviceKeys::generate();
    assert!(log.was_removed(&peer_of(&lost)));
    assert!(!log.was_removed(&crate::channel::Peer {
        device: lost.id(),
        ..peer_of(&eve)
    }));
    assert!(!log.was_removed(&peer_of(&one)) && !log.was_removed(&peer_of(&eve)));
    // Still so after someone got back in.
    log.recover(
        recovery(0),
        recovery(1),
        &DeviceKeys::generate(),
        &info("New"),
        5,
    )
    .unwrap();
    assert_eq!(log.until_removal(&lost.id()), parts);
    assert!(log.was_removed(&peer_of(&lost)));
}
