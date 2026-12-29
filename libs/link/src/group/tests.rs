use std::collections::BTreeSet;

use super::operation::{Action, Signed};
use super::*;
use crate::account::{Certificate, Info, Inserted, Log};
use crate::channel::peer_of;
use crate::grants::{Answer, Feature, Kind, Role, Who};
use crate::keys::DeviceKeys;
use crate::people::{Notes, People};
use crate::testing::{Dice, recovery};
use crate::{AccountId, DeviceId, Error, GroupId, OpHash};

/// Someone with one device. The group doesn't need the log of their account.
struct Someone {
    account: AccountId,
    keys: DeviceKeys,
}

impl Someone {
    fn new(number: u8) -> Someone {
        Someone {
            account: AccountId([number; 32]),
            keys: DeviceKeys::generate(),
        }
    }

    fn me(&self) -> Me<'_> {
        Me {
            keys: &self.keys,
            account: self.account,
        }
    }

    fn devices(&self) -> Vec<(DeviceId, DeviceId)> {
        vec![(self.keys.id(), self.keys.sign.public().id())]
    }
}

fn family(by: &Someone) -> Group {
    Group::create(by.me(), Kind::Family, "Home", "Ana", 0, 1000).unwrap()
}

fn join(group: &mut Group, by: &Someone, who: &Someone, role: Role) {
    let invite = group
        .invite(by.me(), &who.account, role, "Someone", &who.devices())
        .unwrap();
    group
        .accept(who.me(), &invite, role, "Someone", &[], 0)
        .unwrap();
    group.tidy(by.me()).unwrap();
}

/// Ana and Ben are organizers, Cleo is an adult, and Dan a child.
fn four() -> ([Someone; 4], Group) {
    let all = [
        Someone::new(1),
        Someone::new(2),
        Someone::new(3),
        Someone::new(4),
    ];
    let mut group = family(&all[0]);
    for (who, role) in all[1..]
        .iter()
        .zip([Role::Organizer, Role::Adult, Role::Child])
    {
        join(&mut group, &all[0], who, role);
    }
    (all, group)
}

fn both(one: &mut Group, two: &mut Group) {
    for operation in two.since(&one.heads()) {
        let _ = one.insert(&operation);
    }
    for operation in one.since(&two.heads()) {
        let _ = two.insert(&operation);
    }
    assert_eq!(one.heads(), two.heads());
    assert_eq!(one.state(), two.state());
}

fn forge(by: &Someone, parents: Vec<OpHash>, action: Action) -> Vec<u8> {
    Signed::new(&by.keys, &by.account, parents, action)
        .unwrap()
        .bytes
}

fn not_allowed<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(matches!(result, Err(Error::NotAllowed(_))), "{result:?}");
}

#[test]
fn joining() {
    let (ana, ben) = (Someone::new(1), Someone::new(2));
    let mut group = family(&ana);
    assert_eq!(group.state().role(&ana.account), Some(Role::Organizer));
    let invite = group
        .invite(ana.me(), &ben.account, Role::Adult, "Ben", &ben.devices())
        .unwrap();
    assert_eq!(group.state().role(&ben.account), None);
    assert!(group.state().is_invited(&peer_of(&ben.keys)));
    assert_eq!(group.invitation(ben.me()).unwrap().role, Role::Adult);
    // Nobody can accept for him, and only what was offered.
    let eve = Someone {
        account: ben.account,
        keys: DeviceKeys::generate(),
    };
    assert!(group.invitation(eve.me()).is_none());
    not_allowed(group.accept(eve.me(), &invite, Role::Adult, "Ben", &[], 0));
    not_allowed(group.accept(ben.me(), &invite, Role::Organizer, "Ben", &[], 0));
    not_allowed(group.accept(ben.me(), &OpHash([1; 32]), Role::Adult, "Ben", &[], 0));
    group
        .accept(ben.me(), &invite, Role::Adult, "Ben Lima", &[], 2)
        .unwrap();
    let member = &group.state().members[&ben.account];
    assert_eq!(
        (&member.name[..], member.role, member.by, member.others),
        ("Ben Lima", Role::Adult, Some(ana.account), 2)
    );
    assert!(group.state().invited.is_empty());
    assert_eq!(
        group.state().by_peer(&peer_of(&ben.keys)).unwrap().0,
        &ben.account
    );
    // It counts once.
    not_allowed(group.accept(ben.me(), &invite, Role::Adult, "Ben", &[], 0));

    assert_eq!(group.key(ben.me()).err(), Some(Error::NoKey));
    assert_eq!(group.tidy(ben.me()), Ok(false));
    assert_eq!(group.tidy(ana.me()), Ok(true));
    assert_eq!(group.tidy(ana.me()), Ok(false));
    assert!(group.key(ben.me()).unwrap() == group.key(ana.me()).unwrap());
    let read = Group::from_bytes(&group.id(), &group.to_bytes()).unwrap();
    assert_eq!(read.state(), group.state());
    assert_eq!(
        Group::from_bytes(&GroupId([1; 32]), &group.to_bytes()).err(),
        Some(Error::WrongAccount)
    );
}

#[test]
fn an_invitation_is_not_enough() {
    let (ana, ben) = (Someone::new(1), Someone::new(2));
    let mut group = family(&ana);
    let invite = group
        .invite(ana.me(), &ben.account, Role::Adult, "Ben", &ben.devices())
        .unwrap();
    // Taken back.
    group.remove(ana.me(), &ben.account).unwrap();
    assert!(group.state().invited.is_empty());
    not_allowed(group.accept(ben.me(), &invite, Role::Adult, "Ben", &[], 0));
    // At the same time.
    let invite = group
        .invite(ana.me(), &ben.account, Role::Adult, "Ben", &ben.devices())
        .unwrap();
    let mut far = group.clone();
    far.accept(ben.me(), &invite, Role::Adult, "Ben", &[], 0)
        .unwrap();
    group.remove(ana.me(), &ben.account).unwrap();
    both(&mut group, &mut far);
    assert_eq!(group.state().members.len(), 1);
}

#[test]
fn who_may_do_what() {
    let ([ana, ben, cleo, dan], mut group) = four();
    let eve = Someone::new(9);
    for one in [&cleo, &dan] {
        not_allowed(group.rename(one.me(), "Mine"));
        not_allowed(group.remove(one.me(), &ana.account));
        not_allowed(group.set_role(one.me(), &one.account, Role::Organizer));
        not_allowed(group.invite(one.me(), &eve.account, Role::Adult, "Eve", &eve.devices()));
        not_allowed(group.set_open(one.me(), true));
    }
    assert_eq!(group.rename(eve.me(), "Mine"), Err(Error::NotMember));
    group.set_open(ben.me(), true).unwrap();
    not_allowed(group.invite(dan.me(), &eve.account, Role::Adult, "Eve", &eve.devices()));
    not_allowed(group.invite(
        cleo.me(),
        &eve.account,
        Role::Organizer,
        "Eve",
        &eve.devices(),
    ));
    // Nobody but an organizer says which devices a member has.
    not_allowed(group.invite(cleo.me(), &ana.account, Role::Adult, "Ana", &eve.devices()));
    group
        .invite(cleo.me(), &eve.account, Role::Adult, "Eve", &eve.devices())
        .unwrap();
    group.remove(cleo.me(), &eve.account).unwrap();
    // There is no such thing in a family, and nobody is made a child.
    not_allowed(group.set_role(ana.me(), &cleo.account, Role::Administrator));
    not_allowed(group.set_role(ana.me(), &cleo.account, Role::Child));
    assert_eq!(group.state().members.len(), 4);
}

#[test]
fn becoming_a_child_and_growing_up() {
    let ([ana, _, cleo, dan], mut group) = four();
    let invite = group
        .invite(
            ana.me(),
            &cleo.account,
            Role::Child,
            "Cleo",
            &cleo.devices(),
        )
        .unwrap();
    assert_eq!(group.state().role(&cleo.account), Some(Role::Adult));
    group
        .accept(cleo.me(), &invite, Role::Child, "Cleo", &[], 0)
        .unwrap();
    assert_eq!(group.state().role(&cleo.account), Some(Role::Child));
    assert_eq!(group.state().members[&cleo.account].devices.len(), 1);
    group
        .set_limit(ana.me(), &dan.account, Rule::Screen, Answer::Always)
        .unwrap();
    group.set_role(ana.me(), &dan.account, Role::Adult).unwrap();
    assert_eq!(group.state().role(&dan.account), Some(Role::Adult));
    assert!(group.state().limits.is_empty());
    group.leave(dan.me()).unwrap();
}

#[test]
fn the_last_organizer() {
    let ([ana, ben, cleo, _], mut group) = four();
    group.set_role(ana.me(), &ana.account, Role::Adult).unwrap();
    not_allowed(group.leave(ben.me()));
    not_allowed(group.set_role(ben.me(), &ben.account, Role::Adult));
    group
        .set_role(ben.me(), &cleo.account, Role::Organizer)
        .unwrap();
    group.leave(ben.me()).unwrap();
    assert_eq!(group.state().members.len(), 3);
    // Whoever is alone can go.
    let alone = Someone::new(5);
    let mut other = family(&alone);
    other.leave(alone.me()).unwrap();
    assert!(other.state().members.is_empty());
}

#[test]
fn both_stay_if_they_remove_each_other() {
    let ([ana, ben, cleo, dan], mut group) = four();
    let mut far = group.clone();
    group.remove(ana.me(), &ben.account).unwrap();
    far.remove(ben.me(), &ana.account).unwrap();
    far.rename(ben.me(), "Mine").unwrap();
    both(&mut group, &mut far);
    let roles: Vec<Role> = group
        .state()
        .members
        .values()
        .map(|member| member.role)
        .collect();
    assert_eq!(roles, [Role::Adult, Role::Adult, Role::Adult, Role::Child]);
    // Now all adults are.
    for one in [&ana, &ben, &cleo] {
        assert!(group.state().may_organize(&one.account));
    }
    assert!(!group.state().may_organize(&dan.account));
    assert_eq!(group.state().name, "Home");
    group
        .set_role(cleo.me(), &cleo.account, Role::Organizer)
        .unwrap();
    assert!(!group.state().may_organize(&ana.account));
}

#[test]
fn whoever_is_removed_has_no_say() {
    let ([ana, ben, ..], mut group) = four();
    let eve = Someone::new(9);
    let mut far = group.clone();
    let old = group.key(ben.me()).unwrap();
    group.remove(ana.me(), &ben.account).unwrap();
    // Meanwhile, somewhere else.
    far.rename(ben.me(), "Mine").unwrap();
    join(&mut far, &ben, &eve, Role::Adult);
    both(&mut group, &mut far);
    assert_eq!(group.state().name, "Home");
    assert_eq!(group.state().members.len(), 3);
    assert!(group.key(ben.me()).is_err() && group.key(eve.me()).is_err());
    group.tidy(ana.me()).unwrap();
    assert!(group.key(ana.me()).unwrap() != old);
    assert!(group.keys(ana.me()).contains(&old));
    assert!(
        group
            .state()
            .key
            .as_ref()
            .is_some_and(|key| key.clean && key.missing.is_empty())
    );
    // It hears of that, but not of what comes later.
    let end = group.since_for(&peer_of(&ben.keys), &[]).unwrap();
    group.rename(ana.me(), "Later").unwrap();
    assert_eq!(group.since_for(&peer_of(&ben.keys), &[]).unwrap(), end);
    let (first, rest) = end.split_first().unwrap();
    let mut seen = Group::from_bytes(&group.id(), &{
        let mut bytes = b"byo-group-log-v1\0".to_vec();
        bytes.extend((first.len() as u32).to_be_bytes());
        bytes.extend(first);
        bytes
    })
    .unwrap();
    assert_eq!(seen.insert_all(rest.iter().map(|one| &one[..])).refused, 0);
    assert_eq!(seen.state().role(&ben.account), None);
    assert_eq!(
        group.since_for(&peer_of(&DeviceKeys::generate()), &[]),
        None
    );
}

#[test]
fn getting_back_in() {
    let ([ana, ben, cleo, _], mut group) = four();
    let mut far = group.clone();
    // Ben has lost all, and has new keys.
    let new = Someone {
        account: ben.account,
        keys: DeviceKeys::generate(),
    };
    assert_eq!(group.rename(new.me(), "Mine"), Err(Error::NotMember));
    let invite = group
        .invite(
            ana.me(),
            &ben.account,
            Role::Organizer,
            "Ben",
            &new.devices(),
        )
        .unwrap();
    group
        .accept(new.me(), &invite, Role::Organizer, "Ben", &[], 0)
        .unwrap();
    // Whoever has found the old one.
    far.rename(ben.me(), "Mine").unwrap();
    far.remove(ben.me(), &cleo.account).unwrap();
    both(&mut group, &mut far);
    let member = &group.state().members[&ben.account];
    assert_eq!(
        (
            member.role,
            member.devices.keys().copied().collect::<Vec<_>>()
        ),
        (Role::Organizer, vec![new.keys.id()])
    );
    assert_eq!(group.state().name, "Home");
    assert_eq!(group.state().members.len(), 4);
    group.tidy(ana.me()).unwrap();
    assert!(group.key(new.me()).is_ok() && group.key(ben.me()).is_err());
    // What was sealed before can still be opened.
    assert!(group.keys(new.me()).len() > 1);
}

#[test]
fn devices_of_a_member() {
    let ([ana, ben, ..], mut group) = four();
    let phone = Someone {
        account: ben.account,
        keys: DeviceKeys::generate(),
    };
    let card = Card::new(&phone.keys, &ben.account, &group.id(), false);
    assert_eq!(Card::from_bytes(&card.to_bytes()).unwrap(), card);
    // Only for oneself, and only what the device has signed.
    assert_eq!(
        group.set_devices(ana.me(), std::slice::from_ref(&card), &[], 0),
        Err(Error::WrongAccount)
    );
    let mut false_card = card.clone();
    false_card.shared = true;
    assert_eq!(
        group.set_devices(ben.me(), &[false_card], &[], 0),
        Err(Error::Signature)
    );
    group.set_devices(ben.me(), &[card], &[], 3).unwrap();
    assert!(group.key(phone.me()).unwrap() == group.key(ana.me()).unwrap());
    assert_eq!(group.state().members[&ben.account].others, 3);
    // A lost one.
    let mut far = group.clone();
    group
        .set_devices(phone.me(), &[], &[ben.keys.id()], 0)
        .unwrap();
    far.rename(ben.me(), "Mine").unwrap();
    both(&mut group, &mut far);
    assert_eq!(group.state().name, "Home");
    assert_eq!(group.rename(ben.me(), "Mine"), Err(Error::NotMember));
    group.rename(phone.me(), "Ours").unwrap();
    // New keys.
    let renewed = Someone {
        account: ben.account,
        keys: phone.keys.renewed(),
    };
    let card = Card::new(&renewed.keys, &ben.account, &group.id(), false);
    assert!(card.device() == &phone.keys.id() && card.proven() != phone.keys.id());
    group.set_devices(phone.me(), &[card], &[], 0).unwrap();
    assert!(!group.is_member(phone.me()));
    group.rename(renewed.me(), "Home").unwrap();
    // A TV gets neither the key nor a say.
    let tv = Someone {
        account: ben.account,
        keys: DeviceKeys::generate(),
    };
    let card = Card::new(&tv.keys, &ben.account, &group.id(), true);
    group.set_devices(renewed.me(), &[card], &[], 0).unwrap();
    assert!(group.key(tv.me()).is_err());
    not_allowed(group.rename(tv.me(), "TV"));
}

#[test]
fn questions_of_children() {
    let ([ana, _, cleo, dan], mut group) = four();
    let mia = About::Person(AccountId([20; 32]));
    not_allowed(group.leave(dan.me()));
    not_allowed(group.ask(cleo.me(), Rule::Contacts, mia, "Mia"));
    assert!(group.ask(dan.me(), Rule::Leave, mia, "Mia").is_err());
    group
        .ask(dan.me(), Rule::Contacts, mia, "Mia Chen")
        .unwrap();
    let length = group.len();
    group
        .ask(dan.me(), Rule::Contacts, mia, "Mia Chen")
        .unwrap();
    assert_eq!(group.len(), length);
    let question = group.state().questions[0].clone();
    assert_eq!(
        (question.child, &question.name[..]),
        (dan.account, "Mia Chen")
    );
    not_allowed(group.answer(dan.me(), &question.id, true));
    // Two answer at once. If one is against it, it isn't allowed.
    let mut far = group.clone();
    group.answer(ana.me(), &question.id, true).unwrap();
    assert_eq!(
        group.state().decision(&dan.account, Rule::Contacts, &mia),
        Some(true)
    );
    far.answer(cleo.me(), &question.id, false).unwrap();
    both(&mut group, &mut far);
    assert!(group.state().questions.is_empty());
    assert_eq!(
        group.state().decision(&dan.account, Rule::Contacts, &mia),
        Some(false)
    );
    not_allowed(group.answer(ana.me(), &question.id, true));
    // It can be asked again, and changed.
    group
        .ask(dan.me(), Rule::Contacts, mia, "Mia Chen")
        .unwrap();
    let question = group.state().questions[0].id;
    group.answer(ana.me(), &question, true).unwrap();
    assert_eq!(
        group.state().decision(&dan.account, Rule::Contacts, &mia),
        Some(true)
    );
    not_allowed(group.set_limit(dan.me(), &dan.account, Rule::Leave, Answer::Always));
    not_allowed(group.set_limit(ana.me(), &cleo.account, Rule::Leave, Answer::Never));
    group
        .set_limit(ana.me(), &dan.account, Rule::Leave, Answer::Always)
        .unwrap();
    group.leave(dan.me()).unwrap();
}

#[test]
fn a_child_can_not_ask_without_end() {
    let ([_, _, _, dan], mut group) = four();
    for number in 0..MOST_QUESTIONS as u8 {
        group
            .ask(
                dan.me(),
                Rule::Contacts,
                About::Person(AccountId([number + 50; 32])),
                "Someone",
            )
            .unwrap();
    }
    assert_eq!(
        group.ask(
            dan.me(),
            Rule::Contacts,
            About::Person(AccountId([49; 32])),
            "Someone"
        ),
        Err(Error::Full)
    );
}

#[test]
fn what_follows_for_a_child() {
    let ([ana, _, cleo, dan], mut group) = four();
    let mut groups = Groups::new(dan.account);
    let managed = BTreeSet::from([group.id()]);
    let mia = AccountId([20; 32]);
    let about = About::Person(mia);
    // It is known that there is a family, but not yet what it says.
    assert_eq!(
        groups.need(&managed, Rule::Contacts, &about),
        Need::Ask(Vec::new())
    );
    assert_eq!(
        groups.need(&BTreeSet::new(), Rule::Contacts, &about),
        Need::Nothing
    );
    groups.put(group.clone()).unwrap();
    assert_eq!(
        groups.need(&managed, Rule::Contacts, &about),
        Need::Ask(vec![group.id()])
    );
    assert_eq!(
        groups.need(&managed, Rule::Contacts, &About::Person(ana.account)),
        Need::Nothing
    );
    let who = |person: AccountId, inside: bool| Who {
        device: DeviceId([7; 32]),
        person,
        own: false,
        confirmed: false,
        shared: false,
        doubted: false,
        groups: if inside {
            vec![crate::grants::Membership {
                group: group.id().to_string(),
                kind: Kind::Family,
                role: Role::Adult,
            }]
        } else {
            Vec::new()
        },
    };
    let (inside, outside) = (who(cleo.account, true), who(mia, false));
    let answer = |groups: &Groups, who: &Who, feature| groups.at_least(&managed, who, feature);
    assert_eq!(answer(&groups, &inside, Feature::Screen), Answer::Always);
    for feature in [Feature::Shell, Feature::Screen, Feature::Chat] {
        assert_eq!(answer(&groups, &outside, feature), Answer::Never);
    }
    assert_eq!(answer(&groups, &inside, Feature::Shell), Answer::Never);
    // Anyone may be a contact, but that is all.
    group
        .set_limit(ana.me(), &dan.account, Rule::Contacts, Answer::Always)
        .unwrap();
    groups.put(group.clone()).unwrap();
    assert_eq!(answer(&groups, &outside, Feature::Chat), Answer::Always);
    assert_eq!(answer(&groups, &outside, Feature::Screen), Answer::Never);
    group
        .decide(ana.me(), &dan.account, Rule::Contacts, about, true)
        .unwrap();
    group
        .decide(ana.me(), &dan.account, Rule::Control, about, false)
        .unwrap();
    groups.put(group.clone()).unwrap();
    assert_eq!(answer(&groups, &outside, Feature::Screen), Answer::Always);
    assert_eq!(answer(&groups, &outside, Feature::Control), Answer::Never);
    assert_eq!(answer(&groups, &outside, Feature::Shell), Answer::Never);

    // A second family is stricter.
    let eve = Someone::new(9);
    let mut other = family(&eve);
    join(&mut other, &eve, &dan, Role::Child);
    other
        .set_limit(eve.me(), &dan.account, Rule::Groups, Answer::Never)
        .unwrap();
    groups.put(other).unwrap();
    assert_eq!(
        groups.need(&managed, Rule::Groups, &About::Group(GroupId([1; 32]))),
        Need::Refused
    );
    // Leaving one is up to that one alone.
    assert_eq!(
        groups.need(&managed, Rule::Leave, &About::Group(group.id())),
        Need::Ask(vec![group.id()])
    );
    // An adult decides alone.
    let mut hers = Groups::new(cleo.account);
    hers.put(group).unwrap();
    assert_eq!(
        hers.need(&BTreeSet::new(), Rule::Contacts, &about),
        Need::Nothing
    );
    assert_eq!(answer(&hers, &outside, Feature::Screen), Answer::Always);
}

#[test]
fn who_is_at_the_other_end() {
    let info = Info {
        name: "Laptop".into(),
        kind: "laptop".into(),
        system: "Linux".into(),
    };
    let keys = DeviceKeys::generate();
    let mut own = Log::create(&keys, &info, recovery(), "Ana", 1000).unwrap();
    let ana = Someone {
        account: own.account(),
        keys,
    };
    let ben = Someone::new(2);
    let mut group = family(&ana);
    join(&mut group, &ana, &ben, Role::Adult);
    let people = People::new(Notes::new(ana.keys.id()));
    let mut groups = Groups::new(ana.account);
    groups.put(group.clone()).unwrap();
    let who = groups.who(&own, &people, &peer_of(&ben.keys)).unwrap();
    assert_eq!(
        (who.person, who.own, who.doubted, who.groups[0].role),
        (ben.account, false, false, Role::Adult)
    );
    assert_eq!(who.groups[0].group, group.id().to_string());
    assert!(
        groups
            .who(&own, &people, &peer_of(&DeviceKeys::generate()))
            .is_none()
    );
    // Of our account in the group, but not in its log.
    let phone = DeviceKeys::generate();
    group
        .set_devices(
            ana.me(),
            &[Card::new(&phone, &ana.account, &group.id(), false)],
            &[],
            0,
        )
        .unwrap();
    groups.put(group).unwrap();
    assert!(groups.who(&own, &people, &peer_of(&phone)).is_none());
    let certificate = Certificate::new(&phone, &info, &own.account(), &own.state().era).unwrap();
    own.add(&ana.keys, &certificate, false).unwrap();
    assert!(groups.who(&own, &people, &peer_of(&phone)).unwrap().own);
    // Without us in it, a group says nothing.
    let eve = Someone::new(9);
    groups.put(family(&eve)).unwrap();
    assert!(groups.who(&own, &people, &peer_of(&eve.keys)).is_none());
}

#[test]
fn what_is_read_is_checked() {
    let ([ana, ben, ..], mut group) = four();
    let mut dice = Dice::new(3);
    let before = group.state().clone();
    let bytes = forge(&ana, group.heads(), Action::Rename("Ours".into()));
    for _ in 0..200 {
        let mut wrong = bytes.clone();
        let at = dice.below(wrong.len());
        wrong[at] ^= 1 << dice.below(8);
        assert_ne!(group.insert(&wrong), Ok(Inserted::New));
        let _ = group.insert(&bytes[..dice.below(bytes.len())]);
    }
    assert_eq!(group.state(), &before);
    // Signed by Ana's device, in the name of Ben.
    let pretending = Someone {
        account: ben.account,
        keys: ana.keys.clone(),
    };
    assert_eq!(
        group.insert(&forge(
            &pretending,
            group.heads(),
            Action::Rename("Ours".into())
        )),
        Err(Error::NotMember)
    );
    // Of another group.
    let other = family(&ana);
    assert!(
        other
            .since(&[])
            .iter()
            .all(|operation| group.insert(operation) != Ok(Inserted::New))
    );
    assert_eq!(group.insert(&bytes), Ok(Inserted::New));
    let unknown = forge(
        &ana,
        group.heads(),
        Action::Unknown {
            kind: 200,
            payload: vec![1, 2, 3],
        },
    );
    assert_eq!(group.insert(&unknown), Ok(Inserted::New));
}

#[test]
fn a_full_log() {
    let ([ana, ben, cleo, dan], mut group) = four();
    // Someone who isn't an organizer can't fill it.
    let mut own = 0;
    while group.set_devices(cleo.me(), &[], &[], own).is_ok() {
        own += 1;
    }
    assert!(usize::from(own) < MOST_EACH && group.len() < MOST_OPERATIONS / 2);
    group.rename(ana.me(), "Ours").unwrap();
    group.leave(cleo.me()).unwrap();
    group.remove(ben.me(), &dan.account).unwrap();
}

#[test]
fn syncing() {
    let ([ana, ben, ..], mut group) = four();
    let peer = peer_of(&ben.keys);
    let answers = Sync::answers(&group, &peer, &[]).unwrap();
    let text = serde_json::to_string(&answers[0]).unwrap();
    let mut far = serde_json::from_str::<Sync>(&text)
        .unwrap()
        .start()
        .unwrap();
    for answer in &answers {
        answer.take(&mut far).unwrap();
    }
    assert_eq!(far.state(), group.state());
    group.rename(ana.me(), "Ours").unwrap();
    let Sync::Heads { heads, .. } = Sync::heads(&far) else {
        panic!()
    };
    for answer in Sync::answers(&group, &peer, &heads).unwrap() {
        assert_eq!(answer.take(&mut far).unwrap().new, 1);
    }
    assert_eq!(far.state().name, "Ours");
    let stranger = peer_of(&DeviceKeys::generate());
    assert_eq!(
        Sync::answers(&group, &stranger, &[]).err(),
        Some(Error::NotMember)
    );
    assert_eq!(
        Sync::nothing(&GroupId([1; 32])).take(&mut group),
        Err(Error::WrongAccount)
    );
}

#[test]
fn what_was_done_meanwhile_is_taken_back() {
    let ([ana, ben, cleo, dan], start) = four();
    for is_removed in [true, false] {
        let (mut near, mut far) = (start.clone(), start.clone());
        if is_removed {
            near.remove(ana.me(), &ben.account).unwrap();
        } else {
            near.set_role(ana.me(), &ben.account, Role::Adult).unwrap();
        }
        far.rename(ben.me(), "Ours").unwrap();
        far.set_role(ben.me(), &cleo.account, Role::Organizer)
            .unwrap();
        far.remove(ben.me(), &dan.account).unwrap();
        both(&mut near, &mut far);
        let state = near.state();
        assert_eq!(state.name, "Home");
        assert_eq!(
            state.role(&ben.account),
            (!is_removed).then_some(Role::Adult)
        );
        assert_eq!(
            (state.role(&cleo.account), state.role(&dan.account)),
            (Some(Role::Adult), Some(Role::Child))
        );
        assert_eq!(
            near.history()
                .iter()
                .filter(|entry| entry.account == ben.account && !entry.counts)
                .count(),
            3
        );
    }
}

/// Another role doesn't bring back someone who was removed at the same time.
#[test]
fn removed_while_taking_a_role() {
    let ([ana, ben, cleo, _], mut near) = four();
    let mut far = near.clone();
    near.remove(ana.me(), &cleo.account).unwrap();
    let invite = far
        .invite(
            ben.me(),
            &cleo.account,
            Role::Organizer,
            "Cleo",
            &cleo.devices(),
        )
        .unwrap();
    far.accept(cleo.me(), &invite, Role::Organizer, "Cleo", &[], 0)
        .unwrap();
    assert_eq!(far.state().role(&cleo.account), Some(Role::Organizer));
    both(&mut near, &mut far);
    assert_eq!(near.state().role(&cleo.account), None);
    assert!(!near.is_member(cleo.me()) && near.rename(cleo.me(), "Ours").is_err());
    // They can come back.
    join(&mut near, &ana, &cleo, Role::Adult);
    check(&near);
}

/// Something that someone does, in whatever state the group is for them. Most of it is refused, which is fine.
fn anything(dice: &mut Dice, group: &mut Group, by: &Someone, all: &[Someone]) {
    let whom = dice.pick(all);
    let role = *dice.pick(&[Role::Organizer, Role::Adult, Role::Child]);
    let about = About::Person(AccountId([dice.below(3) as u8 + 30; 32]));
    let answer = *dice.pick(&[Answer::Always, Answer::Ask, Answer::Never]);
    let _ = match dice.below(14) {
        0 | 1 => group
            .invite(by.me(), &whom.account, role, "Someone", &whom.devices())
            .map(|_| ()),
        2..=4 => match group
            .invitation(by.me())
            .map(|invited| (invited.invite, invited.role))
        {
            Some((invite, role)) => group.accept(by.me(), &invite, role, "Someone", &[], 0),
            None => Ok(()),
        },
        5 | 6 => group.set_role(by.me(), &whom.account, role),
        7 => group.leave(by.me()),
        8 | 9 => group.remove(by.me(), &whom.account),
        10 => group.rename(by.me(), dice.pick(&["One", "Two", "Three"])),
        11 => group.ask(by.me(), Rule::Contacts, about, "Mia"),
        12 => group.decide(
            by.me(),
            &whom.account,
            Rule::Contacts,
            about,
            dice.chance(50),
        ),
        _ => group.set_limit(by.me(), &whom.account, Rule::Screen, answer),
    };
}

fn check(group: &Group) {
    let state = group.state();
    let joined: BTreeSet<AccountId> = group
        .history()
        .into_iter()
        .filter(|entry| entry.counts && matches!(entry.what, What::Created | What::Joined(_)))
        .map(|entry| entry.account)
        .collect();
    for (account, member) in &state.members {
        assert!(joined.contains(account) && !member.devices.is_empty());
        assert!(!member.role_by.is_empty());
    }
    let is_child = |account: &AccountId| state.role(account) == Some(Role::Child);
    assert!(
        state
            .questions
            .iter()
            .all(|question| is_child(&question.child))
    );
    assert!(
        state.limits.keys().all(|(child, _)| is_child(child))
            && state.decided.keys().all(|(child, ..)| is_child(child))
    );
}

/// One organizer takes the power of another one, who does something with it at the same time.
fn conflict(dice: &mut Dice, copies: &mut [Group], all: &[Someone]) {
    let organizes =
        |at: &usize| copies[*at].state().role(&all[*at].account) == Some(Role::Organizer);
    let mut organizers: Vec<usize> = (0..all.len()).filter(organizes).collect();
    dice.mix(&mut organizers);
    let [one, two, ..] = organizers[..] else {
        return;
    };
    let (by, whom, third) = (&all[one], &all[two], dice.pick(all));
    // Most of it is possible, but they may not know each other.
    let _ = if dice.chance(50) {
        copies[one].remove(by.me(), &whom.account)
    } else {
        copies[one].set_role(by.me(), &whom.account, Role::Adult)
    };
    let _ = match dice.below(4) {
        0 => copies[two].rename(whom.me(), "Taken Back"),
        1 => copies[two]
            .invite(
                whom.me(),
                &third.account,
                Role::Organizer,
                "Someone",
                &third.devices(),
            )
            .map(|_| ()),
        2 => copies[two].remove(whom.me(), &third.account),
        _ => copies[two].set_role(whom.me(), &third.account, Role::Organizer),
    };
}

/// Several people do things without knowing of each other, and exchange them now and then.
#[test]
fn all_come_to_the_same() {
    let mut taken_back = 0;
    let all: Vec<Someone> = (1..=5).map(Someone::new).collect();
    for seed in 0..25 {
        let mut dice = Dice::new(seed);
        let mut start = family(&all[0]);
        join(&mut start, &all[0], &all[1], Role::Organizer);
        join(
            &mut start,
            &all[0],
            &all[2],
            if dice.chance(50) {
                Role::Child
            } else {
                Role::Adult
            },
        );
        let mut copies: Vec<Group> = all.iter().map(|_| start.clone()).collect();
        for _ in 0..40 {
            let at = dice.below(all.len());
            anything(&mut dice, &mut copies[at], &all[at], &all);
            if dice.chance(15) {
                conflict(&mut dice, &mut copies, &all);
            }
            check(&copies[at]);
            if dice.chance(25) {
                let from = dice.below(all.len());
                let mut operations = copies[from].since(&copies[at].heads());
                dice.mix(&mut operations);
                let report = copies[at].insert_all(operations.iter().map(|one| &one[..]));
                assert_eq!((report.refused, report.waiting), (0, 0), "seed {seed}");
            }
        }
        let mut operations: Vec<Vec<u8>> = copies.iter().flat_map(|copy| copy.since(&[])).collect();
        operations.sort();
        operations.dedup();
        for copy in &mut copies {
            dice.mix(&mut operations);
            copy.insert_all(operations.iter().map(|one| &one[..]));
            assert!(copy.missing().is_empty());
        }
        check(&copies[0]);
        for copy in &copies[1..] {
            assert_eq!(copy.state(), copies[0].state(), "seed {seed}");
        }
        taken_back += usize::from(copies[0].history().iter().any(|entry| !entry.counts));
        // Someone who is still there can always go on, and gets a key.
        if let Some(one) = all.iter().find(|one| copies[0].is_member(one.me())) {
            copies[0].tidy(one.me()).unwrap();
            let state = copies[0].state();
            assert!(
                state
                    .key
                    .as_ref()
                    .is_some_and(|key| key.clean && key.missing.is_empty())
                    || copies[0].key(one.me()).is_err()
            );
        }
    }
    assert!(taken_back > 5, "there was something to take back");
}
