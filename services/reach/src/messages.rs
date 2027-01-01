//! What the two sides tell each other over the stream, where everything arrives, in order.

use byo::screens::Place;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::receiver::LONGEST_LONG;
use crate::side::Side;

pub const VERSION: u32 = 1;
const LONGEST: usize = 64 * 1024;
const MOST_SCREENS: usize = 16;
const LONGEST_WANTS: usize = 16 * 1024;

/// A screen, in logical pixels, on the plane that has all of them
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl From<Place> for Area {
    fn from(place: Place) -> Self {
        let Place {
            x,
            y,
            width,
            height,
        } = place;
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl Area {
    fn is_sane(&self) -> bool {
        let is_near = |n: f64| n.abs() <= 1e6;
        let is_size = |n: f64| (100.0..=20_000.0).contains(&n);
        is_near(self.x) && is_near(self.y) && is_size(self.width) && is_size(self.height)
    }
}

/// How the device is that says it
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    pub v: u32,
    /// It has keys as on a Mac, so ⌘ is there what Ctrl is elsewhere.
    pub mac: bool,
    pub locked: bool,
    /// The main one first
    pub screens: Vec<Area>,
}

/// Where a pointer comes in over an edge
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub side: Side,
    /// How far from the start of the main screen, along that side
    pub along: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Why {
    /// Someone else has the pointer.
    Busy,
    Locked,
    /// Someone there has pressed Stop.
    Stopped,
    /// Another one controls it now.
    Taken,
    #[serde(other)]
    Other,
}

impl Why {
    pub fn word(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Locked => "locked",
            Self::Stopped => "stopped",
            Self::Taken => "taken",
            Self::Other => "failed",
        }
    }
}

/// Over a stream of the service `input`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "lowercase")]
pub enum Say {
    /// The first message of both, and again whenever it changes
    About(About),
    /// Someone wants to control the other device. Without `entry`, the pointer goes on from where it is.
    Start {
        session: u32,
        #[serde(default)]
        entry: Option<Entry>,
    },
    Started {
        session: u32,
    },
    /// It didn't begin, or is over.
    Ended {
        session: u32,
        why: Why,
    },
    /// Whoever has controlled it has gone.
    Leave {
        session: u32,
    },
    /// Someone has pushed the pointer out where it came in.
    Back {
        session: u32,
        along: f64,
    },
    /// Text that is too long for a datagram, see `What::Long`
    Long {
        session: u32,
        number: u32,
        text: String,
    },
    /// So many events came too late to do anything.
    Missed {
        session: u32,
        count: u32,
    },
    /// What the game wants that is played there, as `Wants::text` of `byo-pads` says it. Only for devices that are controllers.
    Game {
        wants: String,
    },
    /// What newer versions may have
    #[serde(other)]
    Unknown,
}

/// Over a stream of the service `sound`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "lowercase")]
pub enum Tune {
    /// How the sound comes, and how much of it to keep ready. The device where it is played decides about more.
    Start { codec: Codec, latency: u32 },
    /// It plays, with that much delay on its way through the device there.
    Ready { latency: u32 },
    /// It doesn't, such as as it lacks the codec.
    Failed,
    /// Someone there has stopped it, or didn't want it.
    Stopped,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    Opus,
    /// For versions of PipeWire that were built without it
    Pcm,
}

pub fn encode(message: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(message).expect("these have only names and numbers")
}

fn decode<T: DeserializeOwned>(data: &[u8]) -> Option<T> {
    if data.len() > LONGEST {
        return None;
    }
    serde_json::from_slice(data).ok()
}

impl Say {
    pub fn decode(data: &[u8]) -> Option<Self> {
        let mut said = decode(data)?;
        let is_sane = match &mut said {
            Self::About(about) => {
                about.screens.truncate(MOST_SCREENS);
                about.screens.retain(Area::is_sane);
                true
            }
            Self::Start { entry, .. } => entry.is_none_or(|e| e.along.abs() <= 1e6),
            Self::Back { along, .. } => along.abs() <= 1e6,
            Self::Long { text, .. } => text.len() <= LONGEST_LONG,
            Self::Game { wants } => wants.len() <= LONGEST_WANTS,
            _ => true,
        };
        is_sane.then_some(said)
    }
}

impl Tune {
    pub fn decode(data: &[u8]) -> Option<Self> {
        let said = decode(data)?;
        let is_sane = match said {
            Self::Start { latency, .. } | Self::Ready { latency } => latency <= 5000,
            _ => true,
        };
        is_sane.then_some(said)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let area = Area {
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 982.0,
        };
        let all = [
            Say::About(About {
                v: 1,
                mac: true,
                locked: false,
                screens: vec![area],
            }),
            Say::Start {
                session: 4,
                entry: Some(Entry {
                    side: Side::Left,
                    along: 3.5,
                }),
            },
            Say::Ended {
                session: 4,
                why: Why::Stopped,
            },
            Say::Long {
                session: 4,
                number: 1,
                text: "“\n”".into(),
            },
        ];
        for say in all {
            assert_eq!(Say::decode(&encode(&say)), Some(say));
        }
        let tune = Tune::Start {
            codec: Codec::Opus,
            latency: 60,
        };
        assert_eq!(Tune::decode(&encode(&tune)), Some(tune));
    }

    #[test]
    fn what_others_send() {
        let read = |text: &str| Say::decode(text.as_bytes());
        assert_eq!(read(r#"{"say":"dance","with":[1]}"#), Some(Say::Unknown));
        assert_eq!(
            read(r#"{"say":"ended","session":1,"why":"rain"}"#),
            Some(Say::Ended {
                session: 1,
                why: Why::Other
            })
        );
        assert_eq!(read("{}"), None);
        assert_eq!(read(r#"{"say":"back","session":1,"along":1e300}"#), None);
        let long = Say::Long {
            session: 1,
            number: 1,
            text: "x".repeat(5000),
        };
        assert_eq!(Say::decode(&encode(&long)), None);
        let odd = r#"{"say":"about","screens":[{"x":0,"y":0,"width":-5,"height":1e9}]}"#;
        assert_eq!(read(odd), Some(Say::About(About::default())));
        assert_eq!(Tune::decode(br#"{"say":"ready","latency":999999}"#), None);
    }
}
