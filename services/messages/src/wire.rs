//! What devices say to each other: one packet, and an answer to it. All of it is JSON, and what others send is checked
//! with [`Event::check`] before anything looks at it.

use serde::{Deserialize, Deserializer, Serialize};

use crate::id::{HIGHEST, Id, clean, is_name, is_reaction, line};

/// The service that these streams are for, and the feature that has to be allowed
pub const SERVICE: &str = "chat";
pub const FEATURE: &str = "chat";

pub const LONGEST_TEXT: usize = 64 * 1024;
pub const MOST_REFERENCES: usize = 16;
pub const MOST_FILES: usize = 20;
pub const LONGEST_NAME: usize = 200;
/// People in one group
pub const MOST_PEOPLE: usize = 500;

/// How much there is in one packet. It has to fit into a letter as well.
pub const MOST_EVENTS: usize = 200;
pub const LARGEST: usize = 256 * 1024;
/// Nothing longer is read: one message more than that, with everything around it, even if all of its characters are escaped.
pub const LONGEST: usize = 2 * 1024 * 1024;

/// Which conversation something is in, as whoever sends it sees it
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    Group(String),
    /// The other person. Only own devices look at this, as for all others it is clear who that is.
    With(String),
}

impl Place {
    /// The ID that a conversation has here
    pub fn talk(&self) -> String {
        match self {
            Self::Group(id) => format!("g-{id}"),
            Self::With(id) => format!("p-{id}"),
        }
    }

    pub fn of(talk: &str) -> Option<Self> {
        let (kind, id) = talk.split_once('-')?;
        if !is_name(id) {
            return None;
        }
        match kind {
            "g" => Some(Self::Group(id.to_owned())),
            "p" => Some(Self::With(id.to_owned())),
            _ => None,
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Group(id) | Self::With(id) => id,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    pub name: String,
    pub size: i64,
    /// Its MIME type
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum What {
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<File>,
        /// The message that this answers
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply: Option<String>,
    },
    Edit {
        of: String,
        text: String,
    },
    Delete {
        of: String,
    },
    React {
        of: String,
        with: String,
        /// It is taken back.
        #[serde(default, skip_serializing_if = "is_false")]
        gone: bool,
    },
}

fn is_false(value: &bool) -> bool {
    !value
}

impl What {
    /// The message that it is about, if it isn't one itself
    pub fn of(&self) -> Option<&str> {
        match self {
            Self::Text { .. } => None,
            Self::Edit { of, .. } | Self::Delete { of } | Self::React { of, .. } => Some(of),
        }
    }
}

/// Something that was written or done. It never changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    #[serde(rename = "in")]
    pub place: Place,
    /// What the clock of the device said, in milliseconds since 1970
    pub time: i64,
    /// The newest ones that the device knew then
    #[serde(default)]
    pub after: Vec<String>,
    /// Between own devices: the person who has written it, or nothing for oneself
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    /// Between own devices: who has got it
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<String>,
    pub what: What,
}

impl Event {
    /// Whether it is one that could be ours, cleaned from what nobody should see
    pub fn check(mut self) -> Option<(Id, Self)> {
        let id: Id = self.id.parse().ok()?;
        let is_id = |text: &String| text.parse::<Id>().is_ok();
        let is_fine = is_name(self.place.id())
            && (0..HIGHEST).contains(&self.time)
            && self.after.len() <= MOST_REFERENCES
            && self.after.iter().all(is_id)
            && (self.by.is_empty() || is_name(&self.by))
            && self.to.len() <= MOST_PEOPLE
            && self.to.iter().all(|p| is_name(p));
        if !is_fine {
            return None;
        }
        self.after.sort();
        self.after.dedup();
        self.after.retain(|a| *a != self.id);
        match &mut self.what {
            What::Text { text, files, reply } => {
                if text.len() > LONGEST_TEXT
                    || files.len() > MOST_FILES
                    || reply.as_ref().is_some_and(|r| !is_id(r))
                {
                    return None;
                }
                *text = clean(text);
                for file in files.iter_mut() {
                    file.name = file_name(&file.name);
                    file.size = file.size.clamp(0, HIGHEST);
                    file.kind = mime(&file.kind);
                }
            }
            What::Edit { of, text } => {
                if text.len() > LONGEST_TEXT || !is_id(of) {
                    return None;
                }
                *text = clean(text);
            }
            What::Delete { of } => is_id(of).then_some(())?,
            What::React { of, with, .. } => (is_id(of) && is_reaction(with)).then_some(())?,
        }
        // Nothing can be about itself.
        if self.what.of() == Some(&self.id) {
            return None;
        }
        Some((id, self))
    }

    /// The same for the same message, whoever has it and has passed it on
    pub fn print(&self) -> String {
        let all = (&self.id, self.time, &self.after, &self.what);
        let json = serde_json::to_vec(&all).unwrap_or_default();
        blake3::hash(&json).to_hex()[..32].to_owned()
    }

    /// About how long it is in a packet
    pub fn size(&self) -> usize {
        serde_json::to_vec(self).map_or(LARGEST, |j| j.len())
    }
}

/// Only what is shown for a file. Where it goes is up to `byo-transfer`.
pub fn file_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = line(name, LONGEST_NAME);
    match &*name {
        // Not translated, as others get it, too
        "" | "." | ".." => "Untitled".to_owned(),
        _ => name,
    }
}

fn mime(kind: &str) -> String {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "/+-.".contains(c);
    match kind.len() <= 100 && kind.contains('/') && kind.chars().all(is_fine) {
        true => kind.to_ascii_lowercase(),
        false => String::new(),
    }
}

/// Someone has read a conversation up to a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    #[serde(rename = "in")]
    pub place: Place,
    pub to: String,
    /// Between own devices: who it is that has read it, or nothing for oneself
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
}

/// An own device wants what the other has got since then.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Since {
    /// The number of the data on the other device. If that begins anew, it gets another one.
    pub epoch: String,
    pub after: i64,
}

/// Newer versions can have kinds of events that this one doesn't know. All others still count.
fn known<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Event>, D::Error> {
    let all = Vec::<serde_json::Value>::deserialize(from)?;
    let all = all
        .into_iter()
        .filter_map(|e| serde_json::from_value(e).ok());
    Ok(all.collect())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Packet {
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "known")]
    pub events: Vec<Event>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub read: Vec<Read>,
    /// These have come out of the mailbox.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub got: Vec<String>,
    /// Someone is writing there right now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub writing: Option<Place>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<Since>,
}

impl Packet {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether it is no longer than ours are
    pub fn is_possible(&self) -> bool {
        self.events.len() <= MOST_EVENTS
            && self.read.len() <= MOST_EVENTS
            && self.got.len() <= MOST_EVENTS
    }
}

/// Why something isn't taken
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// Nobody there knows the group yet, or that this person is in it. It is worth trying again.
    Later,
    /// It will never be.
    #[serde(other)]
    Never,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub taken: Vec<String>,
    pub refused: Vec<(String, Why)>,
    /// The highest number of a message of the one who asks that is known here. So they never use one again.
    pub highest: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<Page>,
}

/// A part of what an own device has
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub epoch: String,
    #[serde(deserialize_with = "known")]
    pub events: Vec<Event>,
    pub read: Vec<Read>,
    /// Where the next one begins
    pub next: i64,
    pub more: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(id: &str, text: &str) -> Event {
        Event {
            id: id.into(),
            place: Place::With("aana".into()),
            time: 5,
            after: Vec::new(),
            by: String::new(),
            to: Vec::new(),
            what: What::Text {
                text: text.into(),
                files: Vec::new(),
                reply: None,
            },
        }
    }

    #[test]
    fn as_json() {
        let json = serde_json::to_string(&text("d1-7", "Hi")).unwrap();
        let expected = r#"{"id":"d1-7","in":{"with":"aana"},"time":5,"after":[],"what":{"text":{"text":"Hi"}}}"#;
        assert_eq!(json, expected);
        assert_eq!(
            serde_json::from_str::<Event>(&json).unwrap(),
            text("d1-7", "Hi")
        );
        // Newer ones can have other reasons.
        let answer: Answer = serde_json::from_str(r#"{"refused":[["a-1","full-moon"]]}"#).unwrap();
        assert_eq!(answer.refused, [("a-1".to_owned(), Why::Never)]);
        let new = r#"{"id":"d1-8","in":{"with":"aana"},"time":5,"what":{"poll":{"text":"?"}}}"#;
        let packet: Packet =
            serde_json::from_str(&format!(r#"{{"events":[{new},{json}]}}"#)).unwrap();
        assert_eq!(packet.events, [text("d1-7", "Hi")]);
    }

    #[test]
    fn limits() {
        assert!(text("d1-7", &"x".repeat(LONGEST_TEXT)).check().is_some());
        assert!(
            text("d1-7", &"x".repeat(LONGEST_TEXT + 1))
                .check()
                .is_none()
        );
        assert!(text("nothing", "x").check().is_none());
        let mut many = text("d1-7", "x");
        many.after = (1..=17).map(|n| format!("d2-{n}")).collect();
        assert!(many.check().is_none());
        for time in [-1, HIGHEST, i64::MAX] {
            assert!(
                Event {
                    time,
                    ..text("d1-7", "x")
                }
                .check()
                .is_none()
            );
        }
        let mut long = Packet::default();
        long.got = vec!["d1-7".into(); MOST_EVENTS + 1];
        assert!(!long.is_possible());
        let own = Event {
            what: What::Delete { of: "d1-7".into() },
            ..text("d1-7", "")
        };
        assert!(own.check().is_none());
    }

    #[test]
    fn cleaned() {
        let mut event = text("d1-7", "a\u{202e}b\u{7}");
        event.after = vec!["d1-7".into(), "d1-6".into(), "d1-6".into()];
        if let What::Text { files, .. } = &mut event.what {
            files.push(File {
                name: "../../.ssh/\u{202e}gpj.exe".into(),
                size: -4,
                kind: "image/png\nx".into(),
            });
            files.push(File {
                name: "..".into(),
                ..File::default()
            });
        }
        let (_, event) = event.check().unwrap();
        assert_eq!(event.after, ["d1-6"]);
        let What::Text { text, files, .. } = event.what else {
            panic!("a text");
        };
        assert_eq!(text, "ab");
        let file = File {
            name: "gpj.exe".into(),
            ..File::default()
        };
        assert_eq!(
            files,
            [
                file,
                File {
                    name: "Untitled".into(),
                    ..File::default()
                }
            ]
        );
    }

    #[test]
    fn places() {
        for place in [Place::Group("gteam".into()), Place::With("aana".into())] {
            assert_eq!(Place::of(&place.talk()), Some(place));
        }
        assert_eq!(Place::of("x-aana"), None);
        assert_eq!(Place::of("p-a b"), None);
    }
}
