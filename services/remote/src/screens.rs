//! What `byo-remote-host` and `byo-remote-desktop` have to say to each other besides [`byo_remote_frames::messages`], and how
//! linked devices do that. Over SSH and between linked devices, it is the same.

use byo_remote_frames::bytes::{Broken, Put, Reader};
use byo_remote_frames::messages::{Message, ToHost, ToViewer};

pub use byo_remote_helper::{is_token, new_token};

/// The service of whoever has a screen. With the feature `screen`, the stream has the pictures. With `control`, it only has keys
/// and pointers, for the stream with the same `token`.
pub const SCREEN: &str = "screen";
pub const CONTROL: &str = "control";

/// The service of whoever shows the screen of another device because that wants it, and its feature
pub const DISPLAY: &str = "display";
pub const PLAY: &str = "play";

/// While something is pressed, [`ToHost::Ping`] says that often that it still is.
pub const HOLDING: u64 = 150;

/// Without that for so long, in milliseconds, everything is let go.
pub const LETTING_GO: u64 = 500;

const MOST_SCREENS: usize = 32;
const MOST_NAME: usize = 256;

/// These are after all that `messages` could have one day.
const SCREENS: u8 = 200;
const CHOOSE: u8 = 200;

/// A screen that there is
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// Only for [`FromViewer::Choose`]
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FromHost {
    Usual(ToViewer),
    /// All that can be shown, and the ID of the one that is
    Screens {
        all: Vec<Choice>,
        shown: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum FromViewer {
    Usual(ToHost),
    /// Show another screen.
    Choose(String),
}

impl Message for FromHost {
    fn write(&self, out: &mut Vec<u8>) -> u8 {
        match self {
            Self::Usual(message) => message.write(out),
            Self::Screens { all, shown } => {
                put_name(shown, out);
                let all = &all[..all.len().min(MOST_SCREENS)];
                out.put_u8(all.len() as u8);
                for one in all {
                    put_name(&one.id, out);
                    put_name(&one.name, out);
                }
                SCREENS
            }
        }
    }

    fn read(kind: u8, mut reader: Reader) -> Result<Self, Broken> {
        if kind != SCREENS {
            return ToViewer::read(kind, reader).map(Self::Usual);
        }
        let shown = reader.text(MOST_NAME)?;
        let count = usize::from(reader.u8()?);
        if count > MOST_SCREENS {
            return Err(Broken("too many screens"));
        }
        let mut all = Vec::with_capacity(count);
        for _ in 0..count {
            all.push(Choice {
                id: reader.text(MOST_NAME)?,
                name: reader.text(MOST_NAME)?,
            });
        }
        Ok(Self::Screens { all, shown })
    }
}

impl Message for FromViewer {
    fn write(&self, out: &mut Vec<u8>) -> u8 {
        match self {
            Self::Usual(message) => message.write(out),
            Self::Choose(id) => {
                put_name(id, out);
                CHOOSE
            }
        }
    }

    fn read(kind: u8, mut reader: Reader) -> Result<Self, Broken> {
        match kind {
            CHOOSE => reader.text(MOST_NAME).map(Self::Choose),
            _ => ToHost::read(kind, reader).map(Self::Usual),
        }
    }
}

fn put_name(name: &str, out: &mut Vec<u8>) {
    let mut end = name.len().min(MOST_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    out.put_text(&name[..end]);
}

/// Whether it is something that people do, which goes over the stream with [`CONTROL`]
pub fn is_input(message: &ToHost) -> bool {
    matches!(
        message,
        ToHost::Key { .. }
            | ToHost::Text(_)
            | ToHost::Point { .. }
            | ToHost::Button { .. }
            | ToHost::Scroll { .. }
            | ToHost::Release
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let screens = FromHost::Screens {
            all: vec![Choice {
                id: "gpu:dp-1".into(),
                name: "Left".into(),
            }],
            shown: "gpu:dp-1".into(),
        };
        for message in [screens, FromHost::Usual(ToViewer::Pong(3))] {
            let data = message.to_bytes();
            assert_eq!(FromHost::receive(&mut &data[..]).unwrap().unwrap(), message);
            // Whatever is missing is only an error.
            for end in 1..data.len() {
                assert!(FromHost::receive(&mut &data[..end]).is_err());
            }
        }
        for message in [
            FromViewer::Choose("gpu:dp-1".into()),
            FromViewer::Usual(ToHost::Release),
        ] {
            let data = message.to_bytes();
            let again = FromViewer::receive(&mut &data[..]).unwrap();
            assert_eq!(again, Some(message));
        }
    }

    #[test]
    fn names_have_an_end() {
        let data = FromViewer::Choose("ü".repeat(200)).to_bytes();
        let again = FromViewer::receive(&mut &data[..]).unwrap();
        assert_eq!(again, Some(FromViewer::Choose("ü".repeat(128))));
        // A list that says it is longer than any can be
        let mut data = vec![SCREENS, 2, 0, 0, 0, 0, 255];
        assert!(FromHost::receive(&mut &data[..]).is_err());
        data[0] = 199;
        assert!(FromHost::receive(&mut &data[..]).is_err());
    }
}
