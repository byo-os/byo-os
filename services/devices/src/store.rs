//! What is kept on this computer. All of it is only readable for this person, as whoever has the keys is this device.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Write};
use std::net::SocketAddr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use byo_kit::{files, folders};
use byo_link::account::Log;
use byo_link::confirm::Confirmed;
use byo_link::elevation::Journal;
use byo_link::grants::{Feature, Grants, Memory};
use byo_link::group::Group;
use byo_link::keys::{DeviceKeys, RecoveryKey};
use byo_link::pairing::Asked;
use byo_link::passphrase::{Keeper, Tries};
use byo_link::people::{Notes, People};
use byo_link::recover::{Asking, Helping};
use byo_link::visit::enroll::Codes;
use byo_link::{AccountId, DeviceId, GroupId, OpHash, TransportId, prekeys};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::net::Places;
use crate::net::api::{Patience, text};
use crate::reading::Reading;
use crate::wake::Mac;

const MOST_ADDRESSES: usize = 16;

/// Where a device was last
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    pub relay: Option<String>,
    pub addresses: Vec<SocketAddr>,
    /// Where it has its mailbox, for those that don't have the log of its account
    pub server: Option<Place>,
}

impl Found {
    /// Another device has said this.
    pub fn checked(mut self) -> Self {
        let is_fine = |relay: &String| relay.len() <= 300 && relay.starts_with("https://");
        self.relay = self.relay.filter(is_fine);
        self.server = self
            .server
            .filter(|s| s.relay.as_ref().is_some_and(is_fine));
        self.addresses.truncate(MOST_ADDRESSES);
        self
    }
}

impl From<&Found> for Places {
    fn from(found: &Found) -> Self {
        Self {
            relay: found.relay.clone(),
            addresses: found.addresses.clone(),
        }
    }
}

/// What another device says about itself
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    /// These three are only for members of a group who don't have the log of its account.
    pub name: String,
    pub kind: String,
    pub system: String,
    pub services: Vec<String>,
    /// The features that we may use there
    pub may: Vec<String>,
    /// Those of them that nobody there would be asked about now
    pub granted: Vec<String>,
    /// Nobody there has agreed yet that we belong to the same person.
    pub is_unconfirmed: bool,
    /// After how many days a recovered account can read the backups there, or `never`. Empty for others, and for older versions
    pub backup_recovery: String,
    /// What its network cards are called, so that another one of ours can wake it. Only our own devices tell each other.
    pub cards: Vec<Mac>,
    /// Such as `ana@example.org`. Those who help each other to get back in tell each other, as a new device needs both.
    pub address: String,
}

/// What someone has said about a device of theirs that is lost, or was found. All their other devices have the same, and the
/// newest counts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lost {
    /// Milliseconds since 1970
    pub time: u64,
    pub is_locked: bool,
    /// It has done that.
    pub is_heard: bool,
    /// The same for the device itself, from the one where someone has said it
    #[serde(with = "text")]
    pub sealed: Vec<u8>,
}

/// This device is lost, or was
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LostHere {
    pub time: u64,
    pub is_locked: bool,
    /// The screen was locked.
    pub is_done: bool,
    pub message: String,
}

/// When the passphrase is asked for
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    /// Once for each device
    #[default]
    Once,
    Month,
    Always,
    /// Never: only someone at the device can allow it.
    Here,
}

impl When {
    pub fn word(self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Month => "month",
            Self::Always => "always",
            Self::Here => "here",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        let all = [Self::Once, Self::Month, Self::Always, Self::Here];
        all.into_iter().find(|w| w.word() == word)
    }
}

/// The passphrase, without the passphrase. All devices of an account that have confirmed each other have the same.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Remote {
    /// Milliseconds since 1970. The later one counts.
    pub time: u64,
    /// One for each device, as each has a salt of its own
    pub keepers: BTreeMap<DeviceId, Keeper>,
    pub when: When,
}

/// Who can help to get back in, the same on all devices
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ways {
    pub time: u64,
    /// Whom we trust, with the number of the piece that they have
    pub people: BTreeMap<AccountId, usize>,
    pub has_kit: bool,
    /// Where codes are sent to, if there is a password
    pub email: String,
    /// What is before the `@` in our address
    pub name: String,
    /// All pieces of the recovery key. The first one is for the server, the second one for the password.
    pub pieces: Vec<Vec<u8>>,
}

/// A piece of someone else's recovery key, from `Piece::to_bytes`
#[derive(Clone, Serialize, Deserialize)]
pub struct Holding {
    pub piece: Vec<u8>,
    /// Until when we wait for a no, once we have told their devices, in seconds since 1970
    #[serde(default)]
    pub told: Option<u64>,
}

/// The first message of someone who needs help, and what we have said to it
#[derive(Clone, Serialize, Deserialize)]
pub struct HelpAsked {
    pub message: Vec<u8>,
    pub answer: Vec<u8>,
}

/// Getting back in to an account that this device isn't in yet
#[derive(Clone, Serialize, Deserialize)]
pub struct Back {
    pub account: AccountId,
    /// Such as `ana@example.org`
    pub address: String,
    pub way: Way,
    /// Where the account is
    pub place: Place,
    /// The devices of someone who is trusted, and where they get what we send
    pub helpers: Vec<Asker>,
    pub helpers_at: Option<Place>,
    /// For the piece of the server
    pub server: Asker,
    /// From `Piece::to_bytes`
    pub pieces: Vec<Vec<u8>>,
    /// The other piece, which only the password opens
    #[serde(default)]
    pub sealed: Vec<u8>,
    /// Until when the server waits
    #[serde(default)]
    pub wait: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    People,
    Password,
}

/// A server
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub key: TransportId,
    pub relay: Option<String>,
}

/// One that was asked for a piece
#[derive(Clone, Serialize, Deserialize)]
pub struct Asker {
    /// Their device, or the server
    pub to: Option<TransportId>,
    pub asking: Asking,
    pub first: Vec<u8>,
}

/// Someone has got back in to our account without this device.
#[derive(Clone, Serialize, Deserialize)]
pub struct Elsewhere {
    /// The era that begins with that. We see the account as it was before.
    pub era: OpHash,
    pub device: DeviceId,
    /// Someone has said that it wasn't them.
    pub is_refused: bool,
    /// What says that someone here has agreed to join again
    #[serde(default)]
    pub agreed: Option<Vec<u8>>,
    /// What it can use here without asking after that
    #[serde(default)]
    pub allows: Vec<Feature>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Former {
    pub device: DeviceId,
    /// When, in seconds since 1970
    pub time: u64,
}

/// All that isn't in a file of its own
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub memory: Memory,
    pub confirmed: Confirmed,
    pub tries: Tries,
    pub remote: Remote,
    pub ways: Ways,
    /// Until when someone has allowed something, in seconds since 1970, by `device feature`
    pub allowed: BTreeMap<String, u64>,
    pub seen: BTreeMap<TransportId, u64>,
    pub places: BTreeMap<TransportId, Found>,
    /// The UDP port of our connections, which stays the same so that others find us there again
    pub port: Option<u16>,
    pub abouts: BTreeMap<TransportId, About>,
    pub asked: Vec<Asked>,
    /// The people who have got back in since we have compared the numbers
    pub recovered: BTreeSet<AccountId>,
    /// Devices whose way in to the account of a person was looked at already
    pub looked_at: BTreeSet<DeviceId>,
    pub is_paused: bool,
    /// Another one of our devices has thrown this one out.
    pub is_signed_out: bool,
    pub ticket: String,
    pub holding: BTreeMap<AccountId, Holding>,
    pub helping: BTreeMap<AccountId, Helping>,
    pub help_asked: BTreeMap<AccountId, HelpAsked>,
    pub back: Option<Back>,
    pub elsewhere: Option<Elsewhere>,
    /// After how many days the new device of a recovered account can read the backups here. Never without it.
    pub backup_recovery: Option<u8>,
    pub reading: Option<Reading>,
    /// How long our server waits before someone gets back in, as it has said last
    pub patience: Option<Patience>,
    pub lost: BTreeMap<DeviceId, Lost>,
    pub lost_here: Option<LostHere>,
    /// Those that were removed from our account, by the key of their connections
    pub former: BTreeMap<TransportId, Former>,
    /// Files of a mailbox that a program hasn't taken yet: from whom, and for which service
    pub mail: BTreeMap<u64, Mail>,
    pub next_mail: u64,
    /// Invitations to groups that someone here didn't want
    pub declined: BTreeSet<OpHash>,
    /// When we have heard what adults have decided for a child
    pub decided: BTreeMap<OpHash, u64>,
    /// What a child has called those that it has asked about, by their IDs
    pub child_names: BTreeMap<String, String>,
    /// The account was made to become that of a child, which it isn't yet.
    pub raising: Option<Raising>,
    /// Groups that we aren't in any more, and since when
    pub left: BTreeMap<GroupId, u64>,
    /// Devices that we may manage, by the key of their connections
    pub managed: BTreeMap<TransportId, Managed>,
    /// Those who may manage this one for whom scripts can do a few tasks, as in `devices.toml`
    pub scripts: BTreeSet<String>,
    /// People whom we only know for as long as one helps the other
    pub helpers: BTreeSet<AccountId>,
    /// Children whose new device someone here wants to manage, and until when it can be asked, in seconds since 1970
    pub to_manage: BTreeMap<AccountId, u64>,
    /// The adult who has just set up this device of a child
    pub raised: Option<Raising>,
    /// The end of the file before the log of who has managed this device, if that was full
    pub journal_before: Option<(u64, OpHash)>,
}

/// A device that lets us manage it
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Managed {
    pub device: DeviceId,
    pub name: String,
    pub kind: String,
    pub system: String,
    pub tasks: Vec<String>,
    /// Those that a script can do
    pub scripts: Vec<String>,
    /// The team whose code was entered there. Nothing else says who it is. Without one, we know it anyway.
    pub team: Option<GroupId>,
    /// When it was entered, or we have heard of it, in seconds since 1970
    pub since: u64,
    /// How far its log went when we last heard of it, so that lines can't go missing
    pub end: Option<(u64, OpHash)>,
}

/// Setting up the device of a child
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Raising {
    /// The adult whom someone here has agreed to
    pub by: Option<AccountId>,
    /// How long the family can take to come, in seconds since 1970
    pub until: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mail {
    pub device: DeviceId,
    pub service: String,
}

pub struct Store {
    folder: PathBuf,
    grants: PathBuf,
    /// Held for as long as we run
    _lock: File,
}

/// What is there at the start
pub struct Loaded {
    pub keys: DeviceKeys,
    pub log: Option<Log>,
    pub people: People,
    pub grants: Grants,
    pub kept: Kept,
    pub recovery: Option<RecoveryKey>,
    pub prekeys: prekeys::Store,
    pub groups: Vec<Group>,
    /// Teams that manage this device
    pub watched: Vec<Group>,
    /// With which other devices can be set up
    pub codes: Codes,
}

fn broken(path: &Path, why: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{} can't be read: {why}", path.display()))
}

/// `None` if there is no such file. Other problems are errors, as nobody should lose an account because of them.
fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(data) => Ok(Some(data)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(broken(path, e)),
    }
}

impl Store {
    /// `None` if there is another `byo-devices` for this person, in another session.
    pub fn open(folder: &Path, config: &Path) -> io::Result<Option<Self>> {
        folders::keep_private(folder)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(folder.join("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
        folders::make_private(&folder.join("people"))?;
        folders::make_private(&folder.join("mail"))?;
        folders::make_private(&folder.join("groups"))?;
        folders::make_private(&folder.join("watched"))?;
        Ok(Some(Self {
            folder: folder.to_owned(),
            grants: config.join("byo-os/devices.toml"),
            _lock: lock,
        }))
    }

    fn json<T: DeserializeOwned + Default>(&self, name: &str) -> io::Result<T> {
        let path = self.folder.join(name);
        match read(&path)? {
            Some(data) => serde_json::from_slice(&data).map_err(|e| broken(&path, e)),
            None => Ok(T::default()),
        }
    }

    pub fn load(&self) -> io::Result<Loaded> {
        let path = self.folder.join("keys");
        let keys = match read(&path)? {
            Some(data) => DeviceKeys::from_bytes(&data).map_err(|e| broken(&path, e))?,
            None => {
                let keys = DeviceKeys::generate();
                self.set_keys(&keys)?;
                keys
            }
        };
        let path = self.folder.join("account");
        let log = read(&path)?.map(|data| Log::from_bytes(&data).map_err(|e| broken(&path, e)));
        let log = log.transpose()?;
        let path = self.folder.join("notes");
        let notes = match read(&path)? {
            Some(data) => Notes::from_bytes(keys.id(), &data).map_err(|e| broken(&path, e))?,
            None => Notes::new(keys.id()),
        };
        let mut people = People::new(notes);
        let now = crate::clock::wall();
        for person in people.notes.persons() {
            let path = self.person(&person.account);
            let Ok(Some(data)) = read(&path) else {
                continue;
            };
            // Without it, that person is offline until one of our devices sends it again.
            match Log::read(&person.account, &data) {
                Ok(log) => drop(people.add_log(log, now)),
                Err(e) => tracing::warn!("{}", broken(&path, e)),
            }
        }
        let path = self.folder.join("recovery");
        let recovery = read(&path)?.and_then(|data| <[u8; 32]>::try_from(data).ok());
        let path = self.folder.join("prekeys");
        let prekeys = match read(&path)? {
            Some(data) => prekeys::Store::from_bytes(&data).map_err(|e| broken(&path, e))?,
            None => prekeys::Store::new(),
        };
        Ok(Loaded {
            keys,
            log,
            people,
            grants: self.grants(),
            kept: self.json("rest.json")?,
            recovery: recovery.map(|r| RecoveryKey::from_bytes(&r)),
            prekeys,
            groups: self.groups("groups")?,
            watched: self.groups("watched")?,
            codes: self.json("codes.json")?,
        })
    }

    /// Those that can't be read are left out, as other devices will send them again.
    fn groups(&self, folder: &str) -> io::Result<Vec<Group>> {
        let mut groups = Vec::new();
        for entry in std::fs::read_dir(self.folder.join(folder))? {
            let path = entry?.path();
            let id = path
                .file_name()
                .and_then(|n| n.to_str()?.parse::<GroupId>().ok());
            let (Some(id), Ok(Some(data))) = (id, read(&path)) else {
                continue;
            };
            match Group::from_bytes(&id, &data) {
                Ok(group) => groups.push(group),
                Err(e) => tracing::warn!("{}", broken(&path, e)),
            }
        }
        Ok(groups)
    }

    pub fn set_group(&self, id: &GroupId, group: Option<&Group>) -> io::Result<()> {
        let name = format!("groups/{id}");
        match group {
            Some(group) => files::store(&self.folder.join(name), group.to_bytes()),
            None => self.remove(&name),
        }
    }

    pub fn set_watched(&self, id: &GroupId, group: Option<&Group>) -> io::Result<()> {
        let name = format!("watched/{id}");
        match group {
            Some(group) => files::store(&self.folder.join(name), group.to_bytes()),
            None => self.remove(&name),
        }
    }

    pub fn set_codes(&self, codes: &Codes) -> io::Result<()> {
        let data = zeroize::Zeroizing::new(serde_json::to_vec(codes)?);
        files::store(&self.folder.join("codes.json"), &*data)
    }

    // -- Who has managed this device --------------------------------------------------------------------------------------

    /// The log of that, and whether someone has changed it. Then it is kept as it is, and a new one begins. `before` is the end of the file before
    /// it.
    pub fn journal(&self, before: Option<(u64, OpHash)>) -> (Journal, bool) {
        let path = self.folder.join("journal");
        let result = read(&path).and_then(|data| {
            let text = String::from_utf8(data.unwrap_or_default());
            let text = text.map_err(|e| broken(&path, e))?;
            Journal::parse(&text, before).map_err(|e| broken(&path, e))
        });
        match result {
            Ok((journal, is_cut)) => {
                // The power was gone while a line was written, so what it says didn't happen.
                if is_cut && let Err(e) = files::store(&path, journal.text()) {
                    tracing::error!("{} can't be repaired: {e}", path.display());
                }
                (journal, false)
            }
            Err(e) => {
                tracing::error!("{e}");
                let name = format!("journal-changed-{}", crate::clock::wall() / 1000);
                if let Err(e) = std::fs::rename(&path, self.folder.join(name)) {
                    tracing::error!("{} can't be put aside: {e}", path.display());
                }
                (Journal::after(None), true)
            }
        }
    }

    /// It is on the disk after this.
    pub fn add_to_journal(&self, line: &str) -> io::Result<()> {
        let mut file = File::options()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(self.folder.join("journal"))?;
        file.write_all(line.as_bytes())?;
        file.sync_data()
    }

    /// The file is full.
    pub fn put_journal_aside(&self) -> io::Result<()> {
        let name = format!("journal-{}", crate::clock::wall() / 1000);
        std::fs::rename(self.folder.join("journal"), self.folder.join(name))
    }

    /// If someone has made a mistake in the file, nobody may do anything until it is right again.
    pub fn grants(&self) -> Grants {
        match read(&self.grants) {
            Ok(None) => Grants::new(),
            Ok(Some(data)) => {
                let text = String::from_utf8_lossy(&data);
                Grants::parse(&text).unwrap_or_else(|e| {
                    tracing::error!("{} has a mistake: {e}", self.grants.display());
                    Grants::locked()
                })
            }
            Err(e) => {
                tracing::error!("{e}");
                Grants::locked()
            }
        }
    }

    pub fn grants_path(&self) -> &Path {
        &self.grants
    }

    pub fn set_grants(&self, grants: &Grants) -> io::Result<()> {
        files::store(&self.grants, grants.text())
    }

    pub fn set_keys(&self, keys: &DeviceKeys) -> io::Result<()> {
        files::store(&self.folder.join("keys"), &*keys.to_bytes())
    }

    pub fn set_log(&self, log: Option<&Log>) -> io::Result<()> {
        match log {
            Some(log) => files::store(&self.folder.join("account"), log.to_bytes()),
            None => self.remove("account"),
        }
    }

    pub fn set_notes(&self, notes: &Notes) -> io::Result<()> {
        files::store(&self.folder.join("notes"), notes.to_bytes())
    }

    fn person(&self, account: &AccountId) -> PathBuf {
        self.folder.join("people").join(account.to_string())
    }

    pub fn set_person(&self, log: &Log) -> io::Result<()> {
        files::store(&self.person(&log.account()), log.to_bytes())
    }

    pub fn set_recovery(&self, key: Option<&RecoveryKey>) -> io::Result<()> {
        match key {
            Some(key) => files::store(&self.folder.join("recovery"), *key.to_bytes()),
            None => self.remove("recovery"),
        }
    }

    pub fn set_prekeys(&self, store: &prekeys::Store) -> io::Result<()> {
        files::store(&self.folder.join("prekeys"), &*store.to_bytes())
    }

    pub fn set_kept(&self, kept: &Kept) -> io::Result<()> {
        let data = zeroize::Zeroizing::new(serde_json::to_vec(kept)?);
        files::store(&self.folder.join("rest.json"), &*data)
    }

    pub fn put_mail(&self, number: u64, data: &[u8]) -> io::Result<()> {
        files::store(&self.folder.join(format!("mail/{number}")), data)
    }

    pub fn mail(&self, number: u64) -> io::Result<Vec<u8>> {
        std::fs::read(self.folder.join(format!("mail/{number}")))
    }

    pub fn drop_mail(&self, number: u64) {
        if let Err(e) = self.remove(&format!("mail/{number}")) {
            tracing::warn!("a message can't be removed: {e}");
        }
    }

    fn remove(&self, name: &str) -> io::Result<()> {
        match std::fs::remove_file(self.folder.join(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Forget the account and everyone in it. What is allowed stays, as it is a file of the person, and so does the log of who has managed this
    /// device.
    pub fn clear(&self) -> io::Result<()> {
        for name in [
            "account",
            "notes",
            "recovery",
            "prekeys",
            "rest.json",
            "codes.json",
            "keys",
        ] {
            self.remove(name)?;
        }
        for name in ["people", "mail", "groups", "watched"] {
            let folder = self.folder.join(name);
            std::fs::remove_dir_all(&folder)?;
            folders::make_private(&folder)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_that_nobody_can_change() {
        use byo_link::elevation::Did;
        let name = format!("byo-devices-journal-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let store = Store::open(&folder, &folder).unwrap().unwrap();
        let (mut journal, is_changed) = store.journal(None);
        assert!(!is_changed);
        let who = (DeviceId([1; 32]), AccountId([2; 32]));
        for task in ["status", "restart"] {
            let task = Did::Task {
                task: task.into(),
                about: String::new(),
            };
            let line = journal.add(1, 1, who, "Sam", task).unwrap();
            store.add_to_journal(&line).unwrap();
        }
        let path = folder.join("journal");
        let text = std::fs::read_to_string(&path).unwrap();
        // The power was gone while something was written.
        std::fs::write(&path, format!("{text}{{\"ti")).unwrap();
        let (again, is_changed) = store.journal(None);
        assert!(!is_changed);
        assert_eq!((again.end(), again.lines().len()), (journal.end(), 2));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        // Someone has removed the first line.
        let second = text.split_once('\n').unwrap().1;
        std::fs::write(&path, second).unwrap();
        let (new, is_changed) = store.journal(None);
        assert!(is_changed && new.lines().is_empty() && !path.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_one_at_a_time() {
        let folder = std::env::temp_dir().join(format!("byo-devices-store-{}", std::process::id()));
        let store = Store::open(&folder, &folder).unwrap().unwrap();
        assert!(Store::open(&folder, &folder).unwrap().is_none());
        let first = store.load().unwrap();
        assert!(first.log.is_none());
        let mut kept = first.kept;
        kept.is_paused = true;
        kept.remote.when = When::Month;
        store.set_kept(&kept).unwrap();
        drop(store);
        // A program that another test starts has all open files for a moment, with their locks.
        let store = (0..200).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            Store::open(&folder, &folder).unwrap()
        });
        let store = store.unwrap();
        let again = store.load().unwrap();
        assert_eq!(again.keys.id(), first.keys.id());
        assert!(again.kept.is_paused);
        assert_eq!(again.kept.remote.when, When::Month);
        // Nothing is lost silently.
        std::fs::write(folder.join("rest.json"), "{").unwrap();
        assert!(store.load().is_err());
        store.clear().unwrap();
        assert_ne!(store.load().unwrap().keys.id(), first.keys.id());
        // A mistake in the file for people gives nothing to anyone.
        std::fs::create_dir_all(folder.join("byo-os")).unwrap();
        std::fs::write(store.grants_path(), "[[grant").unwrap();
        assert!(!store.grants().problems().is_empty() || store.grants().list().is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
