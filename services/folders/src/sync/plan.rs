//! What our Syncthings should do, from what people have chosen and what the other devices say. This is worked out as a whole
//! each time, and only what is different is told to them.

use std::collections::BTreeMap;
use std::path::PathBuf;

use byo_transfer::door::Peer;
use serde_json::{Value, json};

use super::{About, Hello, Which};
use crate::config::{All, Folder, Kept, May, With};

/// Another device that is connected or was before
#[derive(Debug, Clone, Default)]
pub struct Other {
    pub peer: Peer,
    /// What it has said last
    pub hello: Hello,
    /// The folders that it lets us open: their IDs, and what we may do
    pub shares: BTreeMap<String, May>,
    /// It has said that. Otherwise, what we know from before counts.
    pub has_said: bool,
}

/// A copy of one of our folders that someone else can't read
#[derive(Debug, Clone)]
pub struct Stored {
    /// The ID of its Syncthing for such copies
    pub syncthing: String,
    pub password: String,
}

/// Everything that decides
pub struct Facts<'a> {
    pub all: &'a All,
    /// By their IDs
    pub others: &'a BTreeMap<String, Other>,
    /// What a peer may do with a folder, now
    pub may: &'a dyn Fn(&Folder, &Peer) -> May,
    /// By folder and device
    pub stored: &'a BTreeMap<(String, String), Stored>,
    /// Nothing at all is synchronized now, such as on a metered network.
    pub is_paused: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Both,
    /// What others change is ignored.
    Send,
    /// What is changed here stays here.
    Receive,
    Encrypted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub path: PathBuf,
    pub kind: Kind,
    /// The Syncthings that have it, with a password for those that can't read it
    pub with: BTreeMap<String, Option<String>>,
    pub is_paused: bool,
    pub repositories: bool,
}

/// What one Syncthing should have
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// By their IDs of Syncthing: which device that is, and whether it must not be able to read anything
    pub devices: BTreeMap<String, (String, bool)>,
    pub folders: BTreeMap<String, Want>,
}

/// Which Syncthing has a folder of ours
pub fn which_of(folder: &Folder) -> Which {
    let is_own = folder.with.iter().all(|w| w.to == "own") && folder.stored.is_empty();
    if is_own { Which::Own } else { Which::Others }
}

/// The most that anyone may do. Syncthing doesn't know rights for each member: either all may change something, or nobody
/// does. So only those who may do the most can keep a folder, and others open it from afar.
fn most(with: &[With]) -> May {
    with.iter().map(|w| w.may).max().unwrap_or_default()
}

/// Whether someone with this right can keep a folder on their device
pub fn can_keep(folder: &Folder, may: May) -> bool {
    matches!(may, May::View | May::Change) && may == most(&folder.with)
}

/// What we synchronize that `peer` has to do with. This is what it hears from us.
pub fn about(all: &All, peer: &Peer, may: &dyn Fn(&Folder, &Peer) -> May) -> Vec<About> {
    let ours = all.folders.iter().filter(|f| can_keep(f, may(f, peer)));
    let ours = ours.map(|f| About {
        id: f.id.clone(),
        which: which_of(f),
    });
    let theirs = all.kept.iter().filter_map(|k| {
        let is_theirs = k.from == peer.device || (k.own && peer.own);
        let which = k.which.filter(|_| is_theirs)?;
        Some(About {
            id: k.id.clone(),
            which,
        })
    });
    ours.chain(theirs).collect()
}

pub fn plan(facts: &Facts, which: Which) -> Plan {
    let mut plan = Plan::default();
    match which {
        Which::Store => hosted(facts, &mut plan),
        _ => {
            for folder in facts.all.folders.iter().filter(|f| which_of(f) == which) {
                ours(facts, which, folder, &mut plan);
            }
            for kept in facts.all.kept.iter().filter(|k| k.which == Some(which)) {
                copies(facts, which, kept, &mut plan);
            }
        }
    }
    plan
}

fn keeps(other: &Other, id: &str, which: Which) -> bool {
    let mut all = other.hello.folders.iter();
    all.any(|f| f.id == id && f.which == which)
}

fn ours(facts: &Facts, which: Which, folder: &Folder, plan: &mut Plan) {
    let mut with = BTreeMap::new();
    for (device, other) in facts.others {
        let Some(id) = other.hello.id(which) else {
            continue;
        };
        let is_member = can_keep(folder, (facts.may)(folder, &other.peer));
        if is_member && keeps(other, &folder.id, which) {
            with.insert(id.to_owned(), None);
            plan.devices.insert(id.to_owned(), (device.clone(), false));
        }
    }
    for device in &folder.stored {
        if let Some(stored) = facts.stored.get(&(folder.id.clone(), device.clone())) {
            let id = &stored.syncthing;
            with.insert(id.clone(), Some(stored.password.clone()));
            plan.devices.insert(id.clone(), (device.clone(), true));
        }
    }
    // Nothing has to be looked through as long as nobody keeps it.
    if !with.is_empty() {
        let kind = match most(&folder.with) {
            May::Change => Kind::Both,
            _ => Kind::Send,
        };
        let want = Want {
            path: folder.path.clone(),
            kind,
            with,
            is_paused: folder.paused || facts.is_paused,
            repositories: folder.repositories,
        };
        plan.folders.insert(folder.id.clone(), want);
    }
}

fn copies(facts: &Facts, which: Which, kept: &Kept, plan: &mut Plan) {
    let from = facts.others.get(&kept.from);
    let Some(may) = right(kept, from) else {
        // The files stay, but nothing comes any more.
        return;
    };
    let mut with = BTreeMap::new();
    for (device, other) in facts.others {
        // One's own devices also get it from each other. Someone else only gives and gets what is theirs.
        let is_theirs = *device == kept.from || (kept.own && other.peer.own);
        if let Some(id) = other.hello.id(which)
            && is_theirs
            && keeps(other, &kept.id, which)
        {
            with.insert(id.to_owned(), None);
            plan.devices.insert(id.to_owned(), (device.clone(), false));
        }
    }
    let want = Want {
        path: kept.path.clone(),
        kind: match may {
            May::Change => Kind::Both,
            _ => Kind::Receive,
        },
        with,
        is_paused: kept.paused || facts.is_paused,
        repositories: false,
    };
    plan.folders.insert(kept.id.clone(), want);
}

/// What we may still do with a folder that is kept here, or `None` if it isn't shared with us any more
pub fn right(kept: &Kept, from: Option<&Other>) -> Option<May> {
    match from.filter(|o| o.has_said) {
        Some(other) => other.shares.get(&kept.id).copied(),
        None => Some(kept.may),
    }
}

fn hosted(facts: &Facts, plan: &mut Plan) {
    for hosted in &facts.all.hosted {
        let mut with = BTreeMap::new();
        if !hosted.owner.is_empty() {
            with.insert(hosted.owner.clone(), None);
            let device = (hosted.from.clone(), false);
            plan.devices.insert(hosted.owner.clone(), device);
        }
        let want = Want {
            path: hosted.path.clone(),
            kind: Kind::Encrypted,
            with,
            is_paused: facts.is_paused || hosted.is_full,
            repositories: true,
        };
        plan.folders.insert(hosted.id.clone(), want);
    }
}

impl Want {
    /// As Syncthing wants it. `own` is its own ID. Whoever hosts it sees none of our names.
    pub fn to_json(&self, id: &str, own: &str, is_own: bool) -> Value {
        let kind = match self.kind {
            Kind::Both => "sendreceive",
            Kind::Send => "sendonly",
            Kind::Receive => "receiveonly",
            Kind::Encrypted => "receiveencrypted",
        };
        let mut devices = vec![json!({"deviceID": own})];
        devices.extend(self.with.iter().map(|(id, password)| match password {
            Some(password) => json!({"deviceID": id, "encryptionPassword": password}),
            None => json!({"deviceID": id}),
        }));
        // Encrypted files are only kept for others. Their old versions would only take space here.
        let versioning = match self.kind {
            Kind::Encrypted => json!({"type": ""}),
            _ => json!({"type": "staggered", "params": {"maxAge": "2592000"}}),
        };
        json!({
            "id": id,
            "label": "",
            "path": self.path,
            "type": kind,
            "devices": devices,
            "paused": self.is_paused,
            "rescanIntervalS": 3600,
            "fsWatcherEnabled": true,
            // Its own limit would delete older copies.
            "maxConflicts": -1,
            "minDiskFree": {"value": 2, "unit": "GB"},
            // Files of others don't become programs by themselves.
            "ignorePerms": !is_own,
            "versioning": versioning,
        })
    }
}

/// A device as Syncthing wants it. Only one of both dials, at a port where we wait for it.
pub fn device_json(id: &str, is_untrusted: bool, port: Option<u16>) -> Value {
    let address = match port {
        Some(port) => format!("tcp4://127.0.0.1:{port}"),
        // Nothing is announced or searched, so this means that it only waits.
        None => "dynamic".to_owned(),
    };
    json!({
        "deviceID": id,
        "name": "",
        "addresses": [address],
        "compression": "metadata",
        "introducer": false,
        "autoAcceptFolders": false,
        "untrusted": is_untrusted,
    })
}

#[cfg(test)]
mod tests {
    use byo_peers::testing::own_peer;

    use super::*;

    fn other(peer: Peer, name: &str, folders: &[(&str, Which)]) -> Other {
        let about = folders.iter().map(|(id, which)| About {
            id: (*id).to_owned(),
            which: *which,
        });
        Other {
            peer,
            hello: Hello {
                own: Some(format!("{name}-OWN")),
                others: Some(format!("{name}-OTHERS")),
                folders: about.collect(),
                asks: false,
            },
            ..Other::default()
        }
    }

    fn friend(name: &str) -> Peer {
        Peer {
            device: name.into(),
            person: name.into(),
            ..Peer::default()
        }
    }

    fn folder(id: &str, with: &[(&str, May)]) -> Folder {
        let with = with.iter().map(|(to, may)| With {
            to: (*to).to_owned(),
            may: *may,
        });
        Folder {
            id: id.into(),
            with: with.collect(),
            ..Folder::default()
        }
    }

    /// `own` is for one's own devices, and names of persons are for them.
    fn may(folder: &Folder, peer: &Peer) -> May {
        let who = if peer.own { "own" } else { &peer.person };
        let found = folder.with.iter().find(|w| w.to == who);
        found.map(|w| w.may).unwrap_or_default()
    }

    fn work(all: &All, others: &[Other], which: Which) -> Plan {
        let others = others.iter().map(|o| (o.peer.device.clone(), o.clone()));
        let others = others.collect();
        let facts = Facts {
            all,
            others: &others,
            may: &may,
            stored: &BTreeMap::new(),
            is_paused: false,
        };
        plan(&facts, which)
    }

    #[test]
    fn only_members_that_want_it() {
        let all = All {
            folders: vec![
                folder("a", &[("own", May::Change)]),
                folder(
                    "b",
                    &[
                        ("own", May::Change),
                        ("ana", May::Change),
                        ("ben", May::View),
                    ],
                ),
                folder("c", &[("ben", May::View)]),
            ],
            ..All::default()
        };
        let (own, others) = (Which::Own, Which::Others);
        let ids = [("a", own), ("a", others), ("b", others), ("c", others)];
        let devices = [
            other(own_peer("Phone"), "PHONE", &ids),
            other(friend("ana"), "ANA", &ids),
            other(friend("ben"), "BEN", &ids),
            other(friend("eve"), "EVE", &ids),
        ];
        let mine = work(&all, &devices, own);
        assert_eq!(mine.devices.keys().collect::<Vec<_>>(), ["PHONE-OWN"]);
        assert_eq!(mine.folders.keys().collect::<Vec<_>>(), ["a"]);
        let theirs = work(&all, &devices, others);
        let with = |id: &str| theirs.folders[id].with.keys().cloned().collect::<Vec<_>>();
        // Ben may only look at it, but others may change it, so Ben can't keep it.
        assert_eq!(with("b"), ["ANA-OTHERS", "PHONE-OTHERS"]);
        assert_eq!(with("c"), ["BEN-OTHERS"]);
        assert_eq!(theirs.folders["b"].kind, Kind::Both);
        assert_eq!(theirs.folders["c"].kind, Kind::Send);
        assert!(!theirs.devices.contains_key("EVE-OTHERS"));
        // Nobody keeps it, so nothing happens with it.
        assert!(work(&all, &[], own).folders.is_empty());
        // Whoever has the folder hears of it, and nobody else does.
        let ids = |peer: &Peer| {
            let all = about(&all, peer, &may);
            all.into_iter().map(|a| a.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&own_peer("Phone")), ["a", "b"]);
        assert_eq!(ids(&friend("ben")), ["c"]);
        assert!(ids(&friend("eve")).is_empty());
    }

    #[test]
    fn copies_of_others() {
        let kept = |id: &str, from: &str, own, which| Kept {
            id: id.into(),
            from: from.into(),
            own,
            may: May::Change,
            which: Some(which),
            ..Kept::default()
        };
        let all = All {
            kept: vec![
                kept("a", "office", true, Which::Own),
                kept("b", "ana", false, Which::Others),
            ],
            ..All::default()
        };
        let ids = [("a", Which::Own), ("b", Which::Others)];
        let mut ana = other(friend("ana"), "ANA", &ids);
        let devices = [
            other(own_peer("Office"), "OFFICE", &ids),
            other(own_peer("Phone"), "PHONE", &ids),
            other(friend("ben"), "BEN", &ids),
            ana.clone(),
        ];
        let mine = work(&all, &devices, Which::Own);
        let with: Vec<_> = mine.folders["a"].with.keys().collect();
        assert_eq!(with, ["OFFICE-OWN", "PHONE-OWN"]);
        let theirs = work(&all, &devices, Which::Others);
        assert_eq!(
            theirs.folders["b"].with.keys().collect::<Vec<_>>(),
            ["ANA-OTHERS"]
        );
        assert_eq!(theirs.folders["b"].kind, Kind::Both);
        // Ana only lets us look at it now, and then nothing at all.
        ana.has_said = true;
        ana.shares.insert("b".into(), May::View);
        let theirs = work(&all, &[ana.clone()], Which::Others);
        assert_eq!(theirs.folders["b"].kind, Kind::Receive);
        ana.shares.clear();
        assert!(work(&all, &[ana], Which::Others).folders.is_empty());
    }

    #[test]
    fn copies_that_nobody_can_read() {
        let mut one = folder("a", &[("own", May::Change)]);
        assert_eq!(which_of(&one), Which::Own);
        one.stored = vec!["ana".into()];
        assert_eq!(which_of(&one), Which::Others);
        let all = All {
            folders: vec![one],
            ..All::default()
        };
        let stored = Stored {
            syncthing: "ANA-STORE".into(),
            password: "secret".into(),
        };
        let facts = Facts {
            all: &all,
            others: &BTreeMap::new(),
            may: &may,
            stored: &BTreeMap::from([(("a".into(), "ana".into()), stored)]),
            is_paused: false,
        };
        let plan = plan(&facts, Which::Others);
        assert!(plan.devices["ANA-STORE"].1);
        let json = plan.folders["a"].to_json("a", "ME", false);
        assert_eq!(json["devices"][1]["encryptionPassword"], "secret");
        assert_eq!(json["label"], "");
        assert_eq!(json["maxConflicts"], -1);
    }
}
