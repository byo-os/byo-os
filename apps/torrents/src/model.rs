//! What Transmission says about torrents, as the window shows it.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::Value;

/// What is asked for all of them, again and again
pub const FIELDS: [&str; 21] = [
    "hashString",
    "name",
    "status",
    "error",
    "errorString",
    "metadataPercentComplete",
    "recheckProgress",
    "rateDownload",
    "rateUpload",
    "eta",
    "sizeWhenDone",
    "leftUntilDone",
    "totalSize",
    "uploadRatio",
    "uploadedEver",
    "downloadedEver",
    "peersConnected",
    "peersSendingToUs",
    "peersGettingFromUs",
    "downloadDir",
    "queuePosition",
];

/// And for the one that someone looks at
pub const DETAILS: [&str; 11] = [
    "hashString",
    "files",
    "fileStats",
    "peers",
    "trackerStats",
    "pieces",
    "pieceCount",
    "pieceSize",
    "comment",
    "isPrivate",
    "magnetLink",
];

/// Parts of the bar with the pieces
pub const PARTS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Paused,
    /// Others come first.
    Waiting,
    Checking,
    Downloading,
    Seeding,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Torrent {
    pub hash: String,
    pub name: String,
    pub state: State,
    pub error: String,
    /// How much of the list of files is there, from 0 to 1. It is 1 except for new links.
    pub metadata: f64,
    /// How much was checked, while it is
    pub checked: f64,
    pub down: u64,
    pub up: u64,
    /// In seconds, if it is known
    pub eta: Option<u64>,
    pub size: u64,
    pub left: u64,
    pub total: u64,
    pub ratio: f64,
    pub uploaded: u64,
    pub downloaded: u64,
    pub peers: u64,
    pub sending: u64,
    pub getting: u64,
    pub folder: String,
    pub queue: u64,
}

pub fn is_hash(text: &str) -> bool {
    [40, 64].contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Versions differ in whether a number is one with a fraction.
fn number(of: &Value, key: &str) -> f64 {
    of[key].as_f64().filter(|n| n.is_finite()).unwrap_or(0.0)
}

fn count(of: &Value, key: &str) -> u64 {
    number(of, key).max(0.0) as u64
}

fn text(of: &Value, key: &str) -> String {
    of[key].as_str().unwrap_or_default().to_owned()
}

/// Booleans that some versions write as 0 or 1
fn is(value: &Value) -> bool {
    value.as_bool().unwrap_or(value.as_i64() == Some(1))
}

impl Torrent {
    pub fn read(of: &Value) -> Option<Self> {
        let hash = text(of, "hashString").to_ascii_lowercase();
        if !is_hash(&hash) {
            return None;
        }
        let left = count(of, "leftUntilDone");
        let state = match count(of, "status") {
            1 | 3 | 5 => State::Waiting,
            2 => State::Checking,
            4 => State::Downloading,
            6 => State::Seeding,
            _ => State::Paused,
        };
        let error = match count(of, "error") {
            0 => String::new(),
            _ => text(of, "errorString"),
        };
        Some(Self {
            hash,
            name: text(of, "name"),
            state,
            error,
            metadata: number(of, "metadataPercentComplete").clamp(0.0, 1.0),
            checked: number(of, "recheckProgress").clamp(0.0, 1.0),
            down: count(of, "rateDownload"),
            up: count(of, "rateUpload"),
            eta: Some(number(of, "eta"))
                .filter(|e| *e >= 0.0 && left > 0)
                .map(|e| e as u64),
            size: count(of, "sizeWhenDone"),
            left,
            total: count(of, "totalSize"),
            // It is negative if there is none.
            ratio: number(of, "uploadRatio").max(0.0),
            uploaded: count(of, "uploadedEver"),
            downloaded: count(of, "downloadedEver"),
            peers: count(of, "peersConnected"),
            sending: count(of, "peersSendingToUs"),
            getting: count(of, "peersGettingFromUs"),
            folder: text(of, "downloadDir"),
            queue: count(of, "queuePosition"),
        })
    }

    /// It is known which files there are.
    pub fn has_files(&self) -> bool {
        self.metadata >= 1.0
    }

    pub fn is_done(&self) -> bool {
        self.has_files() && self.left == 0
    }

    pub fn is_active(&self) -> bool {
        self.state != State::Paused
    }

    /// Something is still to come, and will.
    pub fn is_loading(&self) -> bool {
        self.is_active() && !self.is_done()
    }

    pub fn have(&self) -> u64 {
        self.size.saturating_sub(self.left)
    }

    /// From 0 to 1
    pub fn progress(&self) -> f64 {
        if self.state == State::Checking {
            self.checked
        } else if !self.has_files() {
            0.0
        } else if self.size == 0 {
            1.0
        } else {
            self.have() as f64 / self.size as f64
        }
    }

    /// What it does now, in one line
    pub fn status(&self) -> String {
        if !self.error.is_empty() {
            return self.error.clone();
        }
        match (self.state, self.is_done()) {
            (State::Checking, _) => format!("Checking, {}", percent(self.checked)),
            (State::Paused, true) => format!("Done, {}", size(self.size)),
            (State::Paused, false) if !self.has_files() => "Paused".to_owned(),
            (State::Paused, false) => {
                format!("Paused, {} of {}", size(self.have()), size(self.size))
            }
            (State::Waiting, true) => "Waiting to seed".to_owned(),
            (State::Waiting, false) => "Waiting for others to finish".to_owned(),
            (_, true) => match self.up {
                0 => format!("Seeding, ratio {:.2}", self.ratio),
                up => format!("Seeding, {} to {}", speed(up), people(self.getting)),
            },
            (_, false) if !self.has_files() => {
                format!("Asking {} which files there are", people(self.peers))
            }
            (_, false) => {
                let mut all = format!("{} of {}", size(self.have()), size(self.size));
                if self.down > 0 {
                    all += &format!(" · {}", speed(self.down));
                } else if self.peers == 0 {
                    all += " · Nobody has it now";
                }
                if let Some(eta) = self.eta {
                    all += &format!(" · {} left", time(eta));
                }
                all
            }
        }
    }
}

/// Which ones are shown
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Loading,
    Seeding,
    Paused,
    Done,
    Failed,
}

impl Filter {
    pub const ALL: [(Self, &'static str, &'static str); 6] = [
        (Self::All, "all", "All"),
        (Self::Loading, "loading", "Downloading"),
        (Self::Seeding, "seeding", "Seeding"),
        (Self::Paused, "paused", "Paused"),
        (Self::Done, "done", "Done"),
        (Self::Failed, "failed", "With errors"),
    ];

    pub fn from_name(name: &str) -> Self {
        let found = Self::ALL.iter().find(|(_, n, _)| *n == name);
        found.map_or(Self::All, |(filter, ..)| *filter)
    }

    pub fn name(self) -> &'static str {
        let found = Self::ALL.iter().find(|(filter, ..)| *filter == self);
        found.map_or("all", |(_, name, _)| name)
    }

    pub fn fits(self, torrent: &Torrent) -> bool {
        match self {
            Self::All => true,
            Self::Loading => torrent.is_loading(),
            Self::Seeding => torrent.is_active() && torrent.is_done(),
            Self::Paused => !torrent.is_active() && !torrent.is_done(),
            Self::Done => torrent.is_done(),
            Self::Failed => !torrent.error.is_empty(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub name: String,
    pub size: u64,
    pub have: u64,
    pub is_wanted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    pub address: String,
    pub program: String,
    /// How much of it they have
    pub progress: f64,
    pub down: u64,
    pub up: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tracker {
    pub address: String,
    pub result: String,
    pub is_right: bool,
    pub seeds: Option<u64>,
    pub others: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Details {
    pub hash: String,
    pub files: Vec<File>,
    pub peers: Vec<Peer>,
    pub trackers: Vec<Tracker>,
    /// How much of each part of it is there, from 0 to 1
    pub pieces: Vec<f64>,
    pub piece_count: u64,
    pub piece_size: u64,
    pub comment: String,
    pub is_private: bool,
    pub link: String,
}

fn all<'a>(of: &'a Value, key: &str) -> &'a [Value] {
    of[key].as_array().map_or(&[], Vec::as_slice)
}

impl Details {
    pub fn read(of: &Value) -> Option<Self> {
        let hash = text(of, "hashString").to_ascii_lowercase();
        if !is_hash(&hash) {
            return None;
        }
        let stats = all(of, "fileStats");
        let files = all(of, "files").iter().enumerate().map(|(i, file)| File {
            name: text(file, "name"),
            size: count(file, "length"),
            have: count(file, "bytesCompleted"),
            is_wanted: stats.get(i).is_none_or(|s| is(&s["wanted"])),
        });
        let peers = all(of, "peers").iter().map(|peer| Peer {
            address: text(peer, "address"),
            program: text(peer, "clientName"),
            progress: number(peer, "progress").clamp(0.0, 1.0),
            down: count(peer, "rateToClient"),
            up: count(peer, "rateToPeer"),
        });
        // Nobody has asked yet if it is -1.
        let known = |of: &Value, key| Some(number(of, key)).filter(|n| *n >= 0.0);
        let trackers = all(of, "trackerStats").iter().map(|tracker| Tracker {
            address: text(tracker, "announce"),
            result: match is(&tracker["hasAnnounced"]) {
                true => text(tracker, "lastAnnounceResult"),
                false => String::new(),
            },
            is_right: is(&tracker["lastAnnounceSucceeded"]) || !is(&tracker["hasAnnounced"]),
            seeds: known(tracker, "seederCount").map(|n| n as u64),
            others: known(tracker, "leecherCount").map(|n| n as u64),
        });
        let piece_count = count(of, "pieceCount");
        let bits = BASE64.decode(text(of, "pieces")).unwrap_or_default();
        Some(Self {
            hash,
            files: files.collect(),
            peers: peers.collect(),
            trackers: trackers.collect(),
            pieces: shares(&bits, piece_count as usize),
            piece_count,
            piece_size: count(of, "pieceSize"),
            comment: text(of, "comment"),
            is_private: is(&of["isPrivate"]),
            link: text(of, "magnetLink"),
        })
    }
}

/// How many of the bits are set in each of at most `PARTS` parts, from 0 to 1. The first bit is the highest of the
/// first byte.
fn shares(bits: &[u8], count: usize) -> Vec<f64> {
    let count = count.min(bits.len() * 8);
    let parts = count.min(PARTS);
    let is_set = |i: &usize| bits[i / 8] & (0x80 >> (i % 8)) != 0;
    let share = |part: usize| {
        let range = part * count / parts..(part + 1) * count / parts;
        let length = range.len();
        range.filter(is_set).count() as f64 / length as f64
    };
    (0..parts).map(share).collect()
}

pub fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    if value < 1000.0 {
        return format!("{bytes} B");
    }
    let mut unit = "";
    for next in ["kB", "MB", "GB", "TB", "PB"] {
        // Otherwise, it would be “1000 kB”.
        if value < 999.5 {
            break;
        }
        value /= 1000.0;
        unit = next;
    }
    match value {
        v if v < 9.95 => format!("{v:.1} {unit}"),
        v => format!("{v:.0} {unit}"),
    }
}

pub fn speed(bytes: u64) -> String {
    format!("{}/s", size(bytes))
}

pub fn percent(share: f64) -> String {
    // Only what is complete is 100 %.
    let value = (share * 100.0).floor() as u32;
    format!("{value} %")
}

pub fn time(seconds: u64) -> String {
    match seconds {
        ..60 => format!("{seconds} s"),
        ..3600 => format!("{} min", seconds.div_ceil(60)),
        ..172_800 => format!("{} h {} min", seconds / 3600, seconds / 60 % 60),
        _ => format!("{} days", seconds / 86400),
    }
}

fn people(count: u64) -> String {
    match count {
        1 => "1 other".to_owned(),
        count => format!("{count} others"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn torrent(more: Value) -> Torrent {
        let mut value = json!({
            "hashString": HASH, "name": "a", "status": 4, "error": 0, "metadataPercentComplete": 1,
            "sizeWhenDone": 4_000_000_000_u64, "leftUntilDone": 1_000_000_000, "rateDownload": 2_500_000,
            "eta": 400, "peersConnected": 3, "uploadRatio": -1,
        });
        let more = more.as_object().unwrap().clone();
        value.as_object_mut().unwrap().extend(more);
        Torrent::read(&value).unwrap()
    }

    #[test]
    fn what_it_does() {
        let t = torrent(json!({}));
        assert_eq!(t.status(), "3.0 GB of 4.0 GB · 2.5 MB/s · 7 min left");
        assert_eq!((t.progress(), t.ratio), (0.75, 0.0));
        assert!(t.is_loading() && Filter::Loading.fits(&t) && !Filter::Done.fits(&t));
        let t = torrent(
            json!({ "status": 6, "leftUntilDone": 0, "rateUpload": 1000, "peersGettingFromUs": 1 }),
        );
        assert_eq!(t.status(), "Seeding, 1.0 kB/s to 1 other");
        assert!(Filter::Seeding.fits(&t) && Filter::Done.fits(&t));
        let t = torrent(json!({ "status": 0 }));
        assert_eq!(t.status(), "Paused, 3.0 GB of 4.0 GB");
        let t =
            torrent(json!({ "metadataPercentComplete": 0, "leftUntilDone": 0, "sizeWhenDone": 0 }));
        assert_eq!(t.status(), "Asking 3 others which files there are");
        assert!(!t.is_done());
        let t = torrent(json!({ "error": 3, "errorString": "No space" }));
        assert_eq!(t.status(), "No space");
        assert!(Filter::Failed.fits(&t));
        assert_eq!(Torrent::read(&json!({ "hashString": "../x" })), None);
    }

    #[test]
    fn details() {
        let value = json!({
            "hashString": HASH, "pieceCount": 12, "pieces": "8PA=",
            "files": [{ "name": "a", "length": 5, "bytesCompleted": 5 }, { "name": "b", "length": 6 }],
            "fileStats": [{ "wanted": true }, { "wanted": 0 }],
            "trackerStats": [{ "announce": "udp://x", "hasAnnounced": true, "lastAnnounceSucceeded": false,
                "lastAnnounceResult": "Timed out", "seederCount": -1, "leecherCount": 2 }],
        });
        let details = Details::read(&value).unwrap();
        assert!(details.files[0].is_wanted && !details.files[1].is_wanted);
        assert_eq!(details.trackers[0].result, "Timed out");
        assert_eq!(
            (details.trackers[0].seeds, details.trackers[0].others),
            (None, Some(2))
        );
        // 0xf0 0xf0
        assert_eq!(
            details.pieces,
            [1., 1., 1., 1., 0., 0., 0., 0., 1., 1., 1., 1.]
        );
    }

    #[test]
    fn many_pieces() {
        let bits = [vec![0xff; 500], vec![0; 500]].concat();
        let parts = shares(&bits, 8000);
        assert_eq!(parts.len(), PARTS);
        assert_eq!(
            (parts[0], parts[49], parts[50], parts[99]),
            (1.0, 1.0, 0.0, 0.0)
        );
        assert_eq!(shares(&[], 8000), [] as [f64; 0]);
        assert_eq!(shares(&[0x80], 3), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn words() {
        assert_eq!(
            (size(999), size(1000), size(999_999)),
            ("999 B".into(), "1.0 kB".into(), "1.0 MB".into())
        );
        assert_eq!(size(15_300_000), "15 MB");
        assert_eq!(percent(0.9999), "99 %");
        assert_eq!(
            (time(5), time(61), time(3700)),
            ("5 s".into(), "2 min".into(), "1 h 1 min".into())
        );
        for (filter, name, _) in Filter::ALL {
            assert_eq!((Filter::from_name(name), filter.name()), (filter, name));
        }
    }
}
