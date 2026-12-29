//! Who from elsewhere may do what is `only-people` here for a while, and what they have done with it.
//!
//! An elevation belongs to one session of one device, and always has an end. Nothing here is kept in a file: after a restart, nobody has one.
//! All times are in seconds, of a clock that never goes back and also goes on during sleep.

mod journal;

pub use journal::{Did, Journal, Line};

use std::collections::BTreeMap;

use crate::grants::{Answer, Feature, Grants, Now, Who};
use crate::{AccountId, DeviceId, Error, Result};

/// With help, however long the session is.
pub const LONGEST: u64 = 3600;
/// Management ends without use.
pub const IDLE: u64 = 15 * 60;
/// So long, someone can answer a request.
pub const PATIENCE: u64 = 2 * 60;
/// How long somebody can come back after a restart.
pub const RETURN: u64 = 30 * 60;
/// After so many, a session can't ask any more.
const MOST_REFUSED: u32 = 2;
const MOST_SESSIONS: usize = 16;

/// The number of a connection in which someone sees or controls this device, from the daemon. Never used twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Session(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// One question or task.
    Once,
    Session,
    /// Without anyone here.
    Management,
}

/// Who has agreed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// Someone in front of this device, who has entered its password as an administrator of it.
    Here,
    /// Someone who may manage this device, on their own one, with the passphrase or a security key.
    Manager { device: DeviceId, person: AccountId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Elevation {
    pub session: Session,
    pub device: DeviceId,
    pub person: AccountId,
    pub what: For,
    /// None: they manage this device.
    pub by: Option<By>,
    /// When it ends, if nothing happens until then.
    pub until: u64,
    since: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The one thing was done.
    Done,
    Time,
    Locked,
    /// The connection is gone.
    Session,
    /// Someone has pressed Stop.
    Stopped,
    /// They may not manage this device any more.
    Forbidden,
}

/// What the daemon has to take away, and to write into the journal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub elevation: Elevation,
    pub why: Why,
}

#[derive(Clone, Debug)]
struct Asked {
    device: DeviceId,
    person: AccountId,
    since: Option<u64>,
    refused: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Elevations {
    active: BTreeMap<Session, Elevation>,
    asked: BTreeMap<Session, Asked>,
}

impl Elevations {
    /// Someone who helps needs more. True if a question has to be shown now, false if there is one.
    pub fn ask(&mut self, session: Session, who: &Who, now: u64) -> Result<bool> {
        if who.doubted || who.shared || (who.own && !who.confirmed) {
            return Err(Error::NotAllowed("it isn’t certain who this is"));
        }
        if self.active.contains_key(&session) {
            return Err(Error::NotAllowed("this is possible already"));
        }
        if !self.asked.contains_key(&session) && self.asked.len() >= MOST_SESSIONS {
            return Err(Error::Full);
        }
        let new = Asked {
            device: who.device,
            person: who.person,
            since: None,
            refused: 0,
        };
        let asked = self.asked.entry(session).or_insert(new);
        if (asked.device, asked.person) != (who.device, who.person) {
            return Err(Error::WrongPeer);
        }
        if asked.refused >= MOST_REFUSED {
            return Err(Error::NotAllowed("it was refused"));
        }
        if asked
            .since
            .is_some_and(|since| is_within(since, PATIENCE, now))
        {
            return Ok(false);
        }
        asked.since = Some(now);
        Ok(true)
    }

    /// What someone is asked about now: who, and until when.
    pub fn question(&self, session: Session, now: u64) -> Option<(DeviceId, AccountId, u64)> {
        let asked = self.asked.get(&session)?;
        let since = asked
            .since
            .filter(|since| is_within(*since, PATIENCE, now))?;
        Some((asked.device, asked.person, since.saturating_add(PATIENCE)))
    }

    /// Someone has agreed to the question of this session. Whether they could is up to the daemon: the password of this device for `By::Here`, and
    /// `may_manage` and the passphrase for `By::Manager`.
    pub fn agree(&mut self, session: Session, what: For, by: By, now: u64) -> Result<Elevation> {
        let (device, person, _) = self.question(session, now).ok_or(Error::Expired)?;
        if what == For::Management {
            return Err(Error::NotAllowed("this isn’t for help"));
        }
        // Whoever may manage this device can do that, but not say yes to themselves.
        if matches!(by, By::Manager { device: other, .. } if other == device) {
            return Err(Error::NotAllowed("someone else has to agree"));
        }
        if let Some(asked) = self.asked.get_mut(&session) {
            asked.since = None;
        }
        let elevation = Elevation {
            session,
            device,
            person,
            what,
            by: Some(by),
            since: now,
            until: now.saturating_add(LONGEST),
        };
        self.active.insert(session, elevation);
        Ok(elevation)
    }

    /// The same if nobody has answered.
    pub fn refuse(&mut self, session: Session) {
        if let Some(asked) = self.asked.get_mut(&session)
            && asked.since.take().is_some()
        {
            asked.refused += 1;
        }
    }

    /// A session of someone who manages this device. `is_proven`: they have shown just now, for this session, that they know the passphrase or
    /// have a security key.
    pub fn manage(
        &mut self,
        session: Session,
        who: &Who,
        grants: &Grants,
        date: Now,
        is_proven: bool,
        now: u64,
    ) -> Result<Elevation> {
        if !may_manage(grants, who, date) {
            return Err(Error::NotAllowed("this device can’t be managed by them"));
        }
        if !is_proven {
            return Err(Error::WrongPassword);
        }
        if !self.active.contains_key(&session) && self.active.len() >= MOST_SESSIONS {
            return Err(Error::Full);
        }
        let (device, person) = (who.device, who.person);
        let elevation = Elevation {
            session,
            device,
            person,
            what: For::Management,
            by: None,
            since: now,
            until: now.saturating_add(IDLE),
        };
        self.active.insert(session, elevation);
        Ok(elevation)
    }

    /// Whether something that is `only-people` can be pressed, or a task done. `is_here`: it has `only-people=here`, so nobody from elsewhere can.
    pub fn may(&self, session: Session, is_here: bool, now: u64) -> bool {
        !is_here
            && self
                .active
                .get(&session)
                .is_some_and(|elevation| is_valid(elevation, now))
    }

    /// Right before something is done with it. After that, `Once` is over.
    pub fn use_it(&mut self, session: Session, is_here: bool, now: u64) -> Result<Option<Ended>> {
        if !self.may(session, is_here, now) {
            return Err(Error::NotAllowed("only someone at this device can do this"));
        }
        let elevation = self.active.get_mut(&session).ok_or(Error::Unexpected)?;
        match elevation.what {
            For::Once => return Ok(self.end(session, Why::Done)),
            For::Management => elevation.until = now.saturating_add(IDLE),
            For::Session => {}
        }
        Ok(None)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Elevation> {
        self.active.values()
    }

    fn end(&mut self, session: Session, why: Why) -> Option<Ended> {
        self.active
            .remove(&session)
            .map(|elevation| Ended { elevation, why })
    }

    fn end_all(&mut self, why: Why, is_over: impl Fn(&Elevation) -> bool) -> Vec<Ended> {
        let over: Vec<Session> = self
            .active
            .values()
            .filter(|one| is_over(one))
            .map(|one| one.session)
            .collect();
        over.into_iter()
            .filter_map(|session| self.end(session, why))
            .collect()
    }

    /// Stop was pressed.
    pub fn stop(&mut self, session: Session) -> Option<Ended> {
        // It would be strange if the next question came right after that.
        if let Some(asked) = self.asked.get_mut(&session) {
            (asked.since, asked.refused) = (None, MOST_REFUSED);
        }
        self.end(session, Why::Stopped)
    }

    /// The connection is closed. It has to be, also if it only seems to be lost.
    pub fn closed(&mut self, session: Session) -> Option<Ended> {
        self.asked.remove(&session);
        self.end(session, Why::Session)
    }

    /// The screen was locked. Whoever manages the device can go on.
    pub fn locked(&mut self) -> Vec<Ended> {
        for asked in self.asked.values_mut() {
            asked.since = None;
        }
        self.end_all(Why::Locked, |one| one.what != For::Management)
    }

    /// After grants or groups have changed. `who` says who a device is now.
    pub fn follow(
        &mut self,
        grants: &Grants,
        date: Now,
        who: impl Fn(&DeviceId) -> Option<Who>,
    ) -> Vec<Ended> {
        let may = |device: &DeviceId, person: &AccountId| {
            who(device).is_some_and(|who| who.person == *person && may_manage(grants, &who, date))
        };
        self.end_all(Why::Forbidden, |one| match one.by {
            None => !may(&one.device, &one.person),
            Some(By::Manager { device, person }) => !may(&device, &person),
            Some(By::Here) => false,
        })
    }

    /// Now and then, and when `next` says so.
    pub fn tick(&mut self, now: u64) -> Vec<Ended> {
        let late: Vec<Session> = self
            .asked
            .iter()
            .filter(|(_, asked)| {
                asked
                    .since
                    .is_some_and(|since| !is_within(since, PATIENCE, now))
            })
            .map(|(session, _)| *session)
            .collect();
        for session in late {
            self.refuse(session);
        }
        self.end_all(Why::Time, |one| !is_valid(one, now))
    }

    /// When something ends next.
    pub fn next(&self) -> Option<u64> {
        let questions = self
            .asked
            .values()
            .filter_map(|asked| Some(asked.since?.saturating_add(PATIENCE)));
        self.active
            .values()
            .map(|one| one.until)
            .chain(questions)
            .min()
    }
}

/// Also false if the clock went back, as then nobody knows how long it was.
fn is_within(since: u64, long: u64, now: u64) -> bool {
    now >= since && now - since < long
}

fn is_valid(elevation: &Elevation, now: u64) -> bool {
    now >= elevation.since && now < elevation.until
}

/// Whether someone may manage this device. Only a grant that was made here says so, and only `always` does.
pub fn may_manage(grants: &Grants, who: &Who, date: Now) -> bool {
    !who.shared && !who.doubted && grants.answer(who, Feature::Manage, date) == Answer::Always
}

/// Somebody who helps can come back once after a restart. Only to where they were: to change something, they have to ask again. It is kept in a file
/// that only its owner can read.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Return {
    device: DeviceId,
    person: AccountId,
    pub control: bool,
    /// Seconds since 1970, as other clocks begin anew.
    since: u64,
}

impl Return {
    pub fn new(who: &Who, control: bool, time: u64) -> Return {
        Return {
            device: who.device,
            person: who.person,
            control,
            since: time,
        }
    }

    /// The file has to be deleted before the answer is used, whatever it is.
    pub fn is_for(self, who: &Who, time: u64) -> bool {
        (self.device, self.person) == (who.device, who.person)
            && !who.doubted
            && is_within(self.since, RETURN, time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grants::{Grant, Kind, Membership, Role, Subject};
    use crate::testing::Dice;

    const DATE: Now = Now {
        time: 1_800_000_000,
        offset: 0,
    };

    fn sam(number: u8) -> Who {
        Who {
            device: DeviceId([number; 32]),
            person: AccountId([number; 32]),
            own: false,
            confirmed: false,
            shared: false,
            doubted: false,
            groups: vec![Membership {
                group: "friends".into(),
                kind: Kind::List,
                role: Role::Member,
            }],
        }
    }

    fn managed_by(who: &Who) -> Grants {
        let mut grants = Grants::new();
        grants.set(Grant::new(
            Subject::Person(who.person),
            Feature::Manage,
            Answer::Always,
        ));
        grants
    }

    #[test]
    fn help() {
        let (mut all, session, who) = (Elevations::default(), Session(1), sam(1));
        assert!(!all.may(session, false, 0));
        assert_eq!(
            all.agree(session, For::Session, By::Here, 0).err(),
            Some(Error::Expired)
        );
        assert_eq!(all.ask(session, &who, 10), Ok(true));
        assert_eq!(all.ask(session, &who, 11), Ok(false));
        assert_eq!(all.ask(session, &sam(2), 11), Err(Error::WrongPeer));
        assert!(!all.may(session, false, 11));
        all.agree(session, For::Once, By::Here, 12).unwrap();
        assert!(
            all.may(session, false, 12)
                && !all.may(session, true, 12)
                && !all.may(Session(2), false, 12)
        );
        assert!(all.use_it(session, true, 12).is_err());
        assert_eq!(
            all.use_it(session, false, 13).unwrap().unwrap().why,
            Why::Done
        );
        assert!(all.use_it(session, false, 13).is_err());

        // For the session, but not for ever.
        all.ask(session, &who, 20).unwrap();
        all.agree(session, For::Session, By::Here, 21).unwrap();
        assert_eq!(all.use_it(session, false, 22), Ok(None));
        assert_eq!(all.next(), Some(21 + LONGEST));
        assert!(all.may(session, false, 20 + LONGEST) && !all.may(session, false, 21 + LONGEST));
        assert_eq!(all.tick(21 + LONGEST)[0].why, Why::Time);
        assert!(all.iter().next().is_none());
    }

    #[test]
    fn refusing() {
        let (mut all, session, who) = (Elevations::default(), Session(1), sam(1));
        all.ask(session, &who, 0).unwrap();
        all.refuse(session);
        assert!(all.agree(session, For::Session, By::Here, 1).is_err());
        assert_eq!(all.ask(session, &who, 2), Ok(true));
        // Nobody answers.
        assert!(all.tick(2 + PATIENCE).is_empty());
        assert!(matches!(
            all.ask(session, &who, 500),
            Err(Error::NotAllowed(_))
        ));
        // Whoever it is has to be certain.
        assert!(
            all.ask(
                Session(2),
                &Who {
                    doubted: true,
                    ..sam(1)
                },
                0
            )
            .is_err()
        );
        assert!(
            all.ask(
                Session(2),
                &Who {
                    own: true,
                    ..sam(1)
                },
                0
            )
            .is_err()
        );
    }

    #[test]
    fn someone_else_can_agree() {
        let (mut all, session, who, boss) = (Elevations::default(), Session(1), sam(1), sam(2));
        all.ask(session, &who, 0).unwrap();
        let by = |who: &Who| By::Manager {
            device: who.device,
            person: who.person,
        };
        assert!(all.agree(session, For::Session, by(&who), 1).is_err());
        all.agree(session, For::Session, by(&boss), 1).unwrap();
        let find = |device: &DeviceId| {
            [sam(1), sam(2)]
                .into_iter()
                .find(|who| who.device == *device)
        };
        assert!(all.follow(&managed_by(&boss), DATE, find).is_empty());
        assert_eq!(
            all.follow(&Grants::new(), DATE, find)[0].why,
            Why::Forbidden
        );
    }

    #[test]
    fn what_ends_it() {
        let who = sam(1);
        let start = || {
            let mut all = Elevations::default();
            all.ask(Session(1), &who, 0).unwrap();
            all.agree(Session(1), For::Session, By::Here, 0).unwrap();
            all.manage(Session(2), &sam(2), &managed_by(&sam(2)), DATE, true, 0)
                .unwrap();
            all
        };
        let mut all = start();
        let ended = all.locked();
        assert_eq!(
            (ended.len(), ended[0].elevation.session, ended[0].why),
            (1, Session(1), Why::Locked)
        );
        assert!(all.may(Session(2), false, 1));
        let mut all = start();
        assert_eq!(all.closed(Session(1)).unwrap().why, Why::Session);
        assert!(all.closed(Session(1)).is_none());
        let mut all = start();
        assert_eq!(all.stop(Session(1)).unwrap().why, Why::Stopped);
        assert!(all.ask(Session(1), &who, 5).is_err());
        // The clock went back.
        let mut all = Elevations::default();
        all.ask(Session(1), &who, 100).unwrap();
        all.agree(Session(1), For::Session, By::Here, 100).unwrap();
        assert!(!all.may(Session(1), false, 50));
    }

    #[test]
    fn management() {
        let (mut all, session, boss) = (Elevations::default(), Session(1), sam(2));
        let grants = managed_by(&boss);
        assert!(
            all.manage(session, &boss, &Grants::new(), DATE, true, 0)
                .is_err()
        );
        assert!(
            all.manage(session, &sam(1), &grants, DATE, true, 0)
                .is_err()
        );
        assert!(
            all.manage(
                session,
                &Who {
                    doubted: true,
                    ..boss.clone()
                },
                &grants,
                DATE,
                true,
                0
            )
            .is_err()
        );
        assert_eq!(
            all.manage(session, &boss, &grants, DATE, false, 0),
            Err(Error::WrongPassword)
        );
        all.manage(session, &boss, &grants, DATE, true, 0).unwrap();
        // As long as they do something, it goes on.
        for step in 1..20 {
            assert_eq!(all.use_it(session, false, step * (IDLE - 1)), Ok(None));
        }
        let last = 19 * (IDLE - 1);
        assert!(all.may(session, false, last + IDLE - 1) && !all.may(session, false, last + IDLE));
        assert_eq!(all.tick(last + IDLE).len(), 1);
    }

    #[test]
    fn coming_back() {
        let who = sam(1);
        let back = Return::new(&who, true, 1000);
        let text = serde_json::to_string(&back).unwrap();
        assert!(
            serde_json::from_str::<Return>(&text)
                .unwrap()
                .is_for(&who, 1000 + RETURN - 1)
        );
        assert!(!back.clone().is_for(&who, 1000 + RETURN));
        assert!(!back.clone().is_for(&who, 999));
        assert!(!back.is_for(&sam(2), 1001));
    }

    /// Whatever happens, nobody has more than what someone has agreed to, for that session, within its time.
    #[test]
    fn random_histories() {
        for seed in 0..200 {
            let mut dice = Dice::new(seed);
            let mut all = Elevations::default();
            let people = [sam(1), sam(2), sam(3)];
            let grants = managed_by(&people[2]);
            let mut now = 0;
            // Until when each session may do something at most.
            let mut most = [0u64; 3];
            for _ in 0..200 {
                now += dice.below(400) as u64;
                let at = dice.below(3);
                let session = Session(at as u64);
                match dice.below(9) {
                    0 | 1 => drop(all.ask(session, &people[at], now)),
                    2 => {
                        let what = *dice.pick(&[For::Once, For::Session]);
                        if all.agree(session, what, By::Here, now).is_ok() {
                            most[at] = now + LONGEST;
                        }
                    }
                    3 => all.refuse(session),
                    4 => {
                        if all
                            .manage(session, &people[at], &grants, DATE, true, now)
                            .is_ok()
                        {
                            assert_eq!(at, 2);
                            most[at] = now + IDLE;
                        }
                    }
                    5 => match all.use_it(session, false, now) {
                        Ok(Some(_)) => most[at] = 0,
                        Ok(None)
                            if all.iter().any(|one| {
                                one.session == session && one.what == For::Management
                            }) =>
                        {
                            most[at] = now + IDLE
                        }
                        _ => {}
                    },
                    6 => {
                        for ended in all.locked() {
                            most[ended.elevation.session.0 as usize] = 0;
                        }
                    }
                    7 => {
                        all.closed(session);
                        most[at] = 0;
                    }
                    _ => drop(all.tick(now)),
                }
                for (at, most) in most.iter().enumerate() {
                    assert!(
                        !all.may(Session(at as u64), false, now) || now < *most,
                        "seed {seed}"
                    );
                    assert!(!all.may(Session(at as u64), true, now));
                }
            }
        }
    }
}
