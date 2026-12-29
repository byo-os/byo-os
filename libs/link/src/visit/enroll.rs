//! Codes with which a team can manage a device that is set up. An administrator makes one, and someone enters it at the device, which asks the device of
//! the administrator for the group. So a code works once, and not any more if whoever made it isn't an administrator then.

use serde::{Deserialize, Serialize};

use super::{Kind, MOST_WRONG, Proof, Secret, is_there, read, text};
use crate::channel::Peer;
use crate::grants::{Answer, Feature, Grant, Kind as GroupKind, Role, Subject};
use crate::group::{Group, Groups, Me, State};
use crate::keys::DeviceKeys;
use crate::pairing::Meeting;
use crate::{AccountId, DeviceId, Error, GroupId, Result};

/// Seconds. Long enough to set up a delivery of computers.
pub const LONGEST: u64 = 7 * 24 * 3600;
const MOST_CODES: usize = 500;

#[derive(Serialize, Deserialize)]
struct Code {
    group: GroupId,
    /// Whoever can read this can use it, so the file is only for its owner.
    secret: [u8; 16],
    since: u64,
    until: u64,
    device: Option<DeviceId>,
    wrong: u32,
}

/// Those that this device has made. They are kept in a file, as someone may use them days later.
#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Codes(Vec<Code>);

fn is_administrator(state: &State, account: &AccountId) -> bool {
    state.kind == GroupKind::Team
        && matches!(
            state.role(account),
            Some(Role::Administrator | Role::Organizer)
        )
}

impl Codes {
    /// The text of a new one. `until` and `now` are seconds since 1970.
    pub fn invite(
        &mut self,
        me: Me,
        group: &Group,
        meeting: &Meeting,
        until: u64,
        now: u64,
    ) -> Result<String> {
        if !group.is_member(me) || !is_administrator(group.state(), &me.account) {
            return Err(Error::NotAllowed(
                "only administrators of a team can do this",
            ));
        }
        if until <= now || until - now > LONGEST {
            return Err(Error::NotAllowed("a code can be used for a week at most"));
        }
        self.tidy(now);
        if self.0.len() >= MOST_CODES {
            return Err(Error::Full);
        }
        let secret = Secret::new();
        self.0.push(Code {
            group: group.id(),
            secret: *secret.0,
            since: now,
            until,
            device: None,
            wrong: 0,
        });
        Ok(text(Kind::Setup, &secret, until, meeting, &group.id().0))
    }

    pub fn tidy(&mut self, now: u64) {
        self.0
            .retain(|code| now >= code.since && now < code.until && code.wrong < MOST_WRONG);
    }

    /// For how many devices there are codes that nobody has used.
    pub fn open(&self) -> usize {
        self.0.iter().filter(|code| code.device.is_none()).count()
    }

    pub fn cancel_all(&mut self) {
        self.0.clear();
    }

    /// A device that is set up shows that it has a code, and gets the log of the group. It can ask again if the answer was lost, others can't.
    pub fn enter(
        &mut self,
        me: Me,
        groups: &Groups,
        peer: &Peer,
        proof: &Proof,
        now: u64,
    ) -> Result<Vec<u8>> {
        self.tidy(now);
        let is_that = |code: &&mut Code| {
            Secret(code.secret.into()).is_shown(Kind::Setup, me.keys, peer, proof)
        };
        let Some(code) = self.0.iter_mut().find(is_that) else {
            for code in self.0.iter_mut().filter(|code| code.device.is_none()) {
                code.wrong += 1;
            }
            return Err(Error::WrongCode);
        };
        if code.device.is_some_and(|device| device != peer.device) {
            return Err(Error::Used);
        }
        let group = groups
            .get(&code.group)
            .filter(|group| group.is_member(me) && is_administrator(group.state(), &me.account));
        let group = group.ok_or(Error::NotAllowed(
            "only administrators of a team can do this",
        ))?;
        code.device = Some(peer.device);
        Ok(group.to_bytes())
    }
}

/// A code that someone has entered at a device.
pub struct Setup {
    secret: Secret,
    group: GroupId,
    pub until: u64,
    pub meeting: Meeting,
}

/// What someone at the device is asked to agree to, with the password of the device.
#[derive(Clone, Debug)]
pub struct Offer {
    /// For `Groups::watch`.
    pub group: Group,
    /// Who has made the code.
    pub by: AccountId,
}

impl Offer {
    /// For `devices.toml`, after someone has agreed.
    pub fn grant(&self) -> Grant {
        let to = Subject::Role(self.group.id().to_string(), Role::Administrator);
        Grant::new(to, Feature::Manage, Answer::Always)
    }
}

impl Setup {
    pub fn parse(entered: &str, now: u64) -> Result<Setup> {
        let (secret, until, more, meeting) = read(Kind::Setup, entered, now)?;
        let group = <[u8; 32]>::try_from(&more[..]).map_err(|_| Error::NotAnInvitation)?;
        Ok(Setup {
            secret,
            group: GroupId(group),
            until,
            meeting,
        })
    }

    /// To be sent once the connection has shown who is there.
    pub fn proof(&self, me: &DeviceKeys, host: &Peer) -> Result<Proof> {
        is_there(&self.meeting, host)?;
        Ok(self.secret.show(Kind::Setup, me, host))
    }

    pub fn finish(&self, host: &Peer, answer: &[u8]) -> Result<Offer> {
        is_there(&self.meeting, host)?;
        let group = Group::from_bytes(&self.group, answer)?;
        let (by, _) = group.state().by_peer(host).ok_or(Error::NotTheirs)?;
        let by = *by;
        if !is_administrator(group.state(), &by) {
            return Err(Error::NotAllowed(
                "only administrators of a team can do this",
            ));
        }
        Ok(Offer { group, by })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::peer_of;
    use crate::elevation::may_manage;
    use crate::grants::{Grants, Now};

    const NOW: u64 = 1_800_000_000;

    struct Someone {
        keys: DeviceKeys,
        account: AccountId,
    }

    impl Someone {
        fn new(number: u8) -> Someone {
            Someone {
                keys: DeviceKeys::generate(),
                account: AccountId([number; 32]),
            }
        }

        fn me(&self) -> Me<'_> {
            Me {
                keys: &self.keys,
                account: self.account,
            }
        }

        fn meeting(&self) -> Meeting {
            Meeting {
                key: self.keys.transport.id(),
                device: self.keys.id(),
                relay: None,
                addresses: Vec::new(),
            }
        }
    }

    fn team() -> (Someone, Someone, Group) {
        let (ana, ben) = (Someone::new(1), Someone::new(2));
        let mut group = Group::create(ana.me(), GroupKind::Team, "Acme", "Ana", 0, NOW).unwrap();
        let devices = [(ben.keys.id(), ben.keys.sign.public().id())];
        let invite = group
            .invite(ana.me(), &ben.account, Role::Administrator, "Ben", &devices)
            .unwrap();
        group
            .accept(ben.me(), &invite, Role::Administrator, "Ben", &[], 0)
            .unwrap();
        (ana, ben, group)
    }

    fn all_of(who: &Someone, group: &Group) -> Groups {
        let mut groups = Groups::new(who.account);
        groups.put(group.clone()).unwrap();
        groups
    }

    #[test]
    fn setting_up_a_device() {
        let (ana, ben, mut group) = team();
        let (new, other) = (DeviceKeys::generate(), DeviceKeys::generate());
        let mut codes = Codes::default();
        let text = codes
            .invite(ben.me(), &group, &ben.meeting(), NOW + 3600, NOW)
            .unwrap();
        let mut codes: Codes =
            serde_json::from_str(&serde_json::to_string(&codes).unwrap()).unwrap();
        let groups = all_of(&ben, &group);
        let setup = Setup::parse(&text, NOW).unwrap();
        assert!(setup.proof(&new, &peer_of(&ana.keys)).is_err());
        let proof = setup.proof(&new, &peer_of(&ben.keys)).unwrap();
        assert_eq!(
            codes.enter(ben.me(), &groups, &peer_of(&other), &proof, NOW),
            Err(Error::WrongCode)
        );
        let answer = codes
            .enter(ben.me(), &groups, &peer_of(&new), &proof, NOW)
            .unwrap();
        assert_eq!(
            codes
                .enter(ben.me(), &groups, &peer_of(&new), &proof, NOW)
                .unwrap(),
            answer
        );
        let second = setup.proof(&other, &peer_of(&ben.keys)).unwrap();
        assert_eq!(
            codes.enter(ben.me(), &groups, &peer_of(&other), &second, NOW),
            Err(Error::Used)
        );
        assert_eq!(codes.open(), 0);

        let offer = setup.finish(&peer_of(&ben.keys), &answer).unwrap();
        assert_eq!(
            (offer.by, &offer.group.state().name[..]),
            (ben.account, "Acme")
        );
        assert!(setup.finish(&peer_of(&ana.keys), &answer).is_err());
        // From then on, administrators can manage it, and only that.
        let mut grants = Grants::new();
        grants.set(offer.grant());
        let mut mine = Groups::new(AccountId([9; 32]));
        mine.watch(offer.group).unwrap();
        let date = Now {
            time: NOW,
            offset: 0,
        };
        let who = mine.manager(&peer_of(&ben.keys)).unwrap();
        assert!(may_manage(&grants, &who, date));
        assert!(mine.manager(&peer_of(&new)).is_none());
        group
            .set_role(ana.me(), &ben.account, Role::Member)
            .unwrap();
        mine.watch(group).unwrap();
        assert!(
            mine.manager(&peer_of(&ben.keys))
                .is_none_or(|who| !may_manage(&grants, &who, date))
        );
    }

    #[test]
    fn who_can_make_one() {
        let (ana, ben, mut group) = team();
        let mut codes = Codes::default();
        assert!(
            codes
                .invite(ben.me(), &group, &ben.meeting(), NOW, NOW)
                .is_err()
        );
        assert!(
            codes
                .invite(ben.me(), &group, &ben.meeting(), NOW + LONGEST + 1, NOW)
                .is_err()
        );
        let text = codes
            .invite(ben.me(), &group, &ben.meeting(), NOW + LONGEST, NOW)
            .unwrap();
        // They aren't an administrator any more when it is used.
        group
            .set_role(ana.me(), &ben.account, Role::Member)
            .unwrap();
        assert!(
            codes
                .invite(ben.me(), &group, &ben.meeting(), NOW + 60, NOW)
                .is_err()
        );
        let new = DeviceKeys::generate();
        let setup = Setup::parse(&text, NOW).unwrap();
        let proof = setup.proof(&new, &peer_of(&ben.keys)).unwrap();
        assert!(matches!(
            codes.enter(ben.me(), &all_of(&ben, &group), &peer_of(&new), &proof, NOW),
            Err(Error::NotAllowed(_))
        ));
        assert!(
            setup
                .finish(&peer_of(&ben.keys), &group.to_bytes())
                .is_err()
        );
        assert_eq!(
            codes.enter(
                ben.me(),
                &all_of(&ben, &group),
                &peer_of(&new),
                &proof,
                NOW + LONGEST
            ),
            Err(Error::WrongCode)
        );
        assert!(Setup::parse(&text, NOW + LONGEST).is_err());
    }
}
