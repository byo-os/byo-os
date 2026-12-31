//! What the two sides say to each other: one byte for what it is, four for how long the rest is, and that.

use std::io::{self, Read, Write};

use crate::bytes::{Broken, Put, Reader};

/// What the other computer writes first. Shells may have written something before that, which isn't for us.
///
/// This has to stay as it is, and so do all messages that there are: the two sides can have different versions of BYO/OS. A new kind
/// may only be sent to whoever has said a version that knows it, and new things in one that there is belong at its end.
pub const GREETING: &[u8] = b"\nBYO-REMOTE-DESKTOP 2\n";

/// So much may come before it.
const MOST_BEFORE: usize = 256 * 1024;

/// Frames are the largest. This is more than any needs.
const MOST_BYTES: usize = 128 * 1024 * 1024;

const MOST_TEXT: usize = 64 * 1024;
const MOST_NAME: usize = 256;
const MOST_TYPES: u32 = 32;

/// How large the parts of what was copied are, so that pictures of the screen get in between
pub const PART: usize = 32 * 1024;

/// How large the screen should be, in logical pixels, and how many pixels there are for each of them
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

impl Size {
    /// Something that a screen can have
    pub fn sensible(self) -> Self {
        let scale = if self.scale.is_finite() {
            self.scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        let most = (8192.0 / scale) as u32;
        // What has too many pixels gets lower.
        let width = self.width.clamp(320, most);
        let pixels = crate::MOST_PIXELS as f32 * 0.9 / scale / scale;
        let lowest = (pixels / width as f32) as u32;
        Self {
            width,
            height: self.height.clamp(200, most).min(lowest.max(200)),
            scale,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A session of its own, which goes on without anyone
    Session,
    /// What is on the screen there
    Share,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Clip {
    /// Something was copied. Without types, there isn't anything any more.
    Offer { id: u32, types: Vec<String> },
    /// Someone wants to paste that.
    Ask { id: u32, ask: u32, kind: String },
    /// A part of the answer. If `is_right` is off, it doesn't work.
    Data {
        ask: u32,
        is_last: bool,
        is_right: bool,
        data: Vec<u8>,
    },
}

/// Modifier keys, for [`ToHost::Key`]
pub mod held {
    pub const SHIFT: u8 = 1;
    pub const CTRL: u8 = 2;
    pub const ALT: u8 = 4;
    pub const META: u8 = 8;

    /// As they are called in events
    pub const NAMES: [(u8, &str); 4] = [
        (SHIFT, "mod-shift"),
        (CTRL, "mod-ctrl"),
        (ALT, "mod-alt"),
        (META, "mod-meta"),
    ];
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToHost {
    /// The first one
    Start {
        kind: Kind,
        /// Who is there, for the question whether they may
        name: String,
        size: Size,
        /// Whether a session can be started, or only one that is there can be used
        may_start: bool,
        /// The highest version of the objects of a session that it can show itself, instead of pictures, see `REMOTE-OBJECTS.md`.
        /// 0 is for none, and what those say that don't know about this.
        version: u32,
    },
    Resize(Size),
    /// This frame is shown.
    Shown(u32),
    Key {
        is_down: bool,
        is_repeat: bool,
        held: u8,
        key: String,
        code: String,
        text: String,
    },
    /// Text that no key stands for, such as from an input method
    Text(String),
    /// Where the pointer is, in logical pixels
    Point {
        x: f32,
        y: f32,
    },
    Button {
        button: u8,
        is_down: bool,
        held: u8,
    },
    Scroll {
        x: f32,
        y: f32,
        held: u8,
    },
    /// Nobody holds a key or button any more, as they do something else.
    Release,
    Clip(Clip),
    /// The number comes back.
    Ping(u64),
    /// End the session, with all apps in it.
    End,
    /// From the compositor that shows the objects of a session
    Objects(Vec<u8>),
}

/// Why nothing is shown, or not any more
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The session is being started.
    Starting,
    /// Someone at the other computer is asked.
    Asking,
    Ready,
    /// The same, but one can only look
    ReadyToLook,
    Denied,
    /// Nobody has a desktop open there that could be shared.
    NoDesktop,
    /// Someone else is looking.
    Busy,
    /// The same session was opened from elsewhere.
    Taken,
    /// Someone there has stopped it, or the session has ended.
    Ended,
    /// It can't be started there. The log says why.
    Broken,
    /// It is turned off there.
    Off,
}

const STATES: [State; 11] = [
    State::Starting,
    State::Asking,
    State::Ready,
    State::ReadyToLook,
    State::Denied,
    State::NoDesktop,
    State::Busy,
    State::Taken,
    State::Ended,
    State::Broken,
    State::Off,
];

/// What the pointer looks like there
#[derive(Debug, Clone, PartialEq)]
pub enum Pointer {
    /// As in CSS, such as `text` or `none`
    Name(String),
    Picture {
        width: u16,
        height: u16,
        /// The pixel that points at something
        at: (u16, u16),
        /// Blue, green, red and alpha, by which the others are multiplied
        pixels: Vec<u8>,
    },
}

/// Larger ones aren't pointers.
pub const LARGEST_POINTER: u16 = 256;

#[derive(Debug, Clone, PartialEq)]
pub enum ToViewer {
    State(State),
    /// The screen has this size from now on, in pixels, and all of it comes anew.
    Screen {
        width: u32,
        height: u32,
        scale: f32,
    },
    Frame(Vec<u8>),
    Pointer(Pointer),
    Clip(Clip),
    Pong(u64),
    /// Only for those who have said a version: which one this side has, and whether objects come instead of pictures
    Host {
        version: u32,
        has_objects: bool,
    },
    /// For the compositor that shows the objects of a session
    Objects(Vec<u8>),
}

/// Both directions work the same.
pub trait Message: Sized {
    fn write(&self, out: &mut Vec<u8>) -> u8;
    fn read(kind: u8, reader: Reader) -> Result<Self, Broken>;

    /// All of it, as it is sent
    fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![0; 5];
        let kind = self.write(&mut out);
        let length = (out.len() - 5) as u32;
        out[0] = kind;
        out[1..5].copy_from_slice(&length.to_le_bytes());
        out
    }

    /// Wait for the next one. `None` if there are no more.
    fn receive(input: &mut impl Read) -> io::Result<Option<Self>> {
        let mut kind = [0];
        loop {
            match input.read(&mut kind) {
                Ok(0) => return Ok(None),
                Ok(_) => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let mut length = [0; 4];
        input.read_exact(&mut length)?;
        let length = u32::from_le_bytes(length) as usize;
        if length > MOST_BYTES {
            return Err(Broken("the message is too long").into());
        }
        // Memory only for what really comes
        let mut data = Vec::with_capacity(length.min(1 << 20));
        input.take(length as u64).read_to_end(&mut data)?;
        if data.len() != length {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(Some(Self::read(kind[0], Reader::new(&data))?))
    }
}

fn put_size(size: Size, out: &mut Vec<u8>) {
    out.put_u32(size.width);
    out.put_u32(size.height);
    out.put_f32(size.scale);
}

fn size(reader: &mut Reader) -> Result<Size, Broken> {
    let size = Size {
        width: reader.u32()?,
        height: reader.u32()?,
        scale: reader.f32()?,
    };
    Ok(size.sensible())
}

/// Text of any length that someone may have typed, without what is too much
fn put_most(text: &str, most: usize, out: &mut Vec<u8>) {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    out.put_text(&text[..end]);
}

impl Clip {
    /// The first byte says which it is.
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Self::Offer { id, types } => {
                out.put_u8(0);
                out.put_u32(*id);
                let types = &types[..types.len().min(MOST_TYPES as usize)];
                out.put_small(types.len() as u32);
                types.iter().for_each(|t| put_most(t, MOST_NAME, out));
            }
            Self::Ask { id, ask, kind } => {
                out.put_u8(1);
                out.put_u32(*id);
                out.put_u32(*ask);
                put_most(kind, MOST_NAME, out);
            }
            Self::Data {
                ask,
                is_last,
                is_right,
                data,
            } => {
                out.put_u8(2);
                out.put_u32(*ask);
                out.put_u8((*is_last).into());
                out.put_u8((*is_right).into());
                out.put(data);
            }
        }
    }

    fn get(reader: &mut Reader) -> Result<Self, Broken> {
        Ok(match reader.u8()? {
            0 => {
                let id = reader.u32()?;
                let count = reader.small()?;
                if count > MOST_TYPES {
                    return Err(Broken("too many types"));
                }
                let types: Result<_, _> = (0..count).map(|_| reader.text(MOST_NAME)).collect();
                Self::Offer { id, types: types? }
            }
            1 => Self::Ask {
                id: reader.u32()?,
                ask: reader.u32()?,
                kind: reader.text(MOST_NAME)?,
            },
            2 => Self::Data {
                ask: reader.u32()?,
                is_last: reader.bool()?,
                is_right: reader.bool()?,
                data: reader.rest().to_vec(),
            },
            _ => return Err(Broken("there is no such message about the clipboard")),
        })
    }
}

impl Message for ToHost {
    fn write(&self, out: &mut Vec<u8>) -> u8 {
        match self {
            Self::Start {
                kind,
                name,
                size,
                may_start,
                version,
            } => {
                out.put_u8((*kind == Kind::Share).into());
                put_most(name, MOST_NAME, out);
                put_size(*size, out);
                out.put_u8((*may_start).into());
                out.put_u32(*version);
                0
            }
            Self::Resize(size) => {
                put_size(*size, out);
                1
            }
            Self::Shown(frame) => {
                out.put_u32(*frame);
                2
            }
            Self::Key {
                is_down,
                is_repeat,
                held,
                key,
                code,
                text,
            } => {
                out.put(&[(*is_down).into(), (*is_repeat).into(), *held]);
                put_most(key, MOST_NAME, out);
                put_most(code, MOST_NAME, out);
                put_most(text, MOST_NAME, out);
                3
            }
            Self::Text(text) => {
                put_most(text, MOST_TEXT, out);
                4
            }
            Self::Point { x, y } => {
                out.put_f32(*x);
                out.put_f32(*y);
                5
            }
            Self::Button {
                button,
                is_down,
                held,
            } => {
                out.put(&[*button, (*is_down).into(), *held]);
                6
            }
            Self::Scroll { x, y, held } => {
                out.put_f32(*x);
                out.put_f32(*y);
                out.put_u8(*held);
                7
            }
            Self::Release => 8,
            Self::Clip(clip) => {
                clip.put(out);
                9
            }
            Self::Ping(number) => {
                out.put_u64(*number);
                10
            }
            Self::End => 11,
            Self::Objects(data) => {
                out.put(data);
                12
            }
        }
    }

    fn read(kind: u8, mut reader: Reader) -> Result<Self, Broken> {
        Ok(match kind {
            0 => Self::Start {
                kind: match reader.bool()? {
                    true => Kind::Share,
                    false => Kind::Session,
                },
                name: reader.text(MOST_NAME)?,
                size: size(&mut reader)?,
                may_start: reader.bool()?,
                version: match reader.rest() {
                    [] => 0,
                    rest => Reader::new(rest).u32()?,
                },
            },
            1 => Self::Resize(size(&mut reader)?),
            2 => Self::Shown(reader.u32()?),
            3 => Self::Key {
                is_down: reader.bool()?,
                is_repeat: reader.bool()?,
                held: reader.u8()?,
                key: reader.text(MOST_NAME)?,
                code: reader.text(MOST_NAME)?,
                text: reader.text(MOST_NAME)?,
            },
            4 => Self::Text(reader.text(MOST_TEXT)?),
            5 => Self::Point {
                x: reader.f32()?,
                y: reader.f32()?,
            },
            6 => Self::Button {
                button: reader.u8()?,
                is_down: reader.bool()?,
                held: reader.u8()?,
            },
            7 => Self::Scroll {
                x: reader.f32()?,
                y: reader.f32()?,
                held: reader.u8()?,
            },
            8 => Self::Release,
            9 => Self::Clip(Clip::get(&mut reader)?),
            10 => Self::Ping(reader.u64()?),
            11 => Self::End,
            12 => Self::Objects(reader.rest().to_vec()),
            _ => return Err(Broken("there is no such message")),
        })
    }
}

impl Message for ToViewer {
    fn write(&self, out: &mut Vec<u8>) -> u8 {
        match self {
            Self::State(state) => {
                let at = STATES.iter().position(|s| s == state);
                out.put_u8(at.unwrap_or(0) as u8);
                0
            }
            Self::Screen {
                width,
                height,
                scale,
            } => {
                out.put_u32(*width);
                out.put_u32(*height);
                out.put_f32(*scale);
                1
            }
            Self::Frame(frame) => {
                out.put(frame);
                2
            }
            Self::Pointer(Pointer::Name(name)) => {
                put_most(name, MOST_NAME, out);
                3
            }
            Self::Pointer(Pointer::Picture {
                width,
                height,
                at,
                pixels,
            }) => {
                for number in [*width, *height, at.0, at.1] {
                    out.put_u16(number);
                }
                out.put(pixels);
                4
            }
            Self::Clip(clip) => {
                clip.put(out);
                5
            }
            Self::Pong(number) => {
                out.put_u64(*number);
                6
            }
            Self::Host {
                version,
                has_objects,
            } => {
                out.put_u32(*version);
                out.put_u8((*has_objects).into());
                7
            }
            Self::Objects(data) => {
                out.put(data);
                8
            }
        }
    }

    fn read(kind: u8, mut reader: Reader) -> Result<Self, Broken> {
        Ok(match kind {
            0 => {
                let state = STATES.get(usize::from(reader.u8()?));
                Self::State(*state.ok_or(Broken("there is no such state"))?)
            }
            1 => {
                let (width, height) = (reader.u32()?, reader.u32()?);
                if !crate::is_possible(width as usize, height as usize) {
                    return Err(Broken("the screen is too large"));
                }
                let scale = reader.f32()?.clamp(0.25, 8.0);
                Self::Screen {
                    width,
                    height,
                    scale,
                }
            }
            2 => Self::Frame(reader.rest().to_vec()),
            3 => Self::Pointer(Pointer::Name(reader.text(MOST_NAME)?)),
            4 => {
                let (width, height) = (reader.u16()?, reader.u16()?);
                let at = (reader.u16()?, reader.u16()?);
                let pixels = reader.rest().to_vec();
                let is_side = |side| (1..=LARGEST_POINTER).contains(&side);
                let count = usize::from(width) * usize::from(height) * 4;
                let is_right = is_side(width) && is_side(height) && pixels.len() == count;
                if !is_right || at.0 >= width || at.1 >= height {
                    return Err(Broken("the pointer"));
                }
                Self::Pointer(Pointer::Picture {
                    width,
                    height,
                    at,
                    pixels,
                })
            }
            5 => Self::Clip(Clip::get(&mut reader)?),
            6 => Self::Pong(reader.u64()?),
            7 => Self::Host {
                version: reader.u32()?,
                has_objects: reader.bool()?,
            },
            8 => Self::Objects(reader.rest().to_vec()),
            _ => return Err(Broken("there is no such message")),
        })
    }
}

pub fn greet(out: &mut impl Write) -> io::Result<()> {
    out.write_all(GREETING)?;
    out.flush()
}

/// Wait until the other side has said that it is one of ours. Returns what else it has said instead if it isn't.
pub fn wait_for_greeting(input: &mut impl Read) -> Result<(), String> {
    wait_for(input, GREETING)
}

/// The same for something else that begins with a line of its own
pub fn wait_for(input: &mut impl Read, greeting: &[u8]) -> Result<(), String> {
    let mut before = Vec::new();
    let mut byte = [0];
    while before.len() < MOST_BEFORE {
        match input.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => before.push(byte[0]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
        if before.ends_with(greeting) {
            return Ok(());
        }
    }
    let start = before.len().saturating_sub(2000);
    Err(String::from_utf8_lossy(&before[start..]).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back<M: Message + PartialEq + std::fmt::Debug>(all: &[M]) {
        let data: Vec<u8> = all.iter().flat_map(M::to_bytes).collect();
        let mut input = &data[..];
        for one in all {
            assert_eq!(M::receive(&mut input).unwrap().as_ref(), Some(one));
        }
        assert!(M::receive(&mut input).unwrap().is_none());
        // Any part of it is an error or complete, but no crash.
        for end in 0..data.len() {
            let mut input = &data[..end];
            while let Ok(Some(_)) = M::receive(&mut input) {}
        }
        for at in 0..data.len() {
            let mut data = data.clone();
            data[at] ^= 0x55;
            let mut input = &data[..];
            while let Ok(Some(_)) = M::receive(&mut input) {}
        }
    }

    fn clips() -> [Clip; 3] {
        [
            Clip::Offer {
                id: 3,
                types: vec!["text/plain".into(), "image/png".into()],
            },
            Clip::Ask {
                id: 3,
                ask: 9,
                kind: "image/png".into(),
            },
            Clip::Data {
                ask: 9,
                is_last: true,
                is_right: true,
                data: vec![1, 2, 3],
            },
        ]
    }

    #[test]
    fn to_the_host() {
        let size = Size {
            width: 1280,
            height: 800,
            scale: 2.0,
        };
        let mut all = vec![
            ToHost::Start {
                kind: Kind::Share,
                name: "Ana’s Laptop".into(),
                size,
                may_start: true,
                version: 3,
            },
            ToHost::Objects(vec![1, 2]),
            ToHost::Resize(size),
            ToHost::Shown(7),
            ToHost::Key {
                is_down: true,
                is_repeat: false,
                held: held::META,
                key: "é".into(),
                code: "Digit2".into(),
                text: String::new(),
            },
            ToHost::Text("日本".into()),
            ToHost::Point { x: 1.5, y: -2.0 },
            ToHost::Button {
                button: 2,
                is_down: true,
                held: 0,
            },
            ToHost::Scroll {
                x: 0.0,
                y: -20.0,
                held: held::CTRL,
            },
            ToHost::Release,
            ToHost::Ping(5),
            ToHost::End,
        ];
        all.extend(clips().map(ToHost::Clip));
        there_and_back(&all);
    }

    #[test]
    fn to_the_viewer() {
        let mut all: Vec<_> = STATES.map(ToViewer::State).into();
        all.extend([
            ToViewer::Screen {
                width: 2560,
                height: 1600,
                scale: 2.0,
            },
            ToViewer::Frame(vec![1; 9]),
            ToViewer::Pointer(Pointer::Name("text".into())),
            ToViewer::Pointer(Pointer::Picture {
                width: 2,
                height: 1,
                at: (1, 0),
                pixels: vec![9; 8],
            }),
            ToViewer::Pong(5),
            ToViewer::Host {
                version: 7,
                has_objects: true,
            },
            ToViewer::Objects(vec![1, 2]),
        ]);
        all.extend(clips().map(ToViewer::Clip));
        there_and_back(&all);
    }

    #[test]
    fn those_from_before_versions() {
        let mut data = Vec::new();
        data.put_u8(0);
        data.put_text("Ana");
        put_size(
            Size {
                width: 1280,
                height: 800,
                scale: 1.0,
            },
            &mut data,
        );
        data.put_u8(1);
        let start = ToHost::read(0, Reader::new(&data)).unwrap();
        assert!(matches!(
            start,
            ToHost::Start {
                version: 0,
                may_start: true,
                ..
            }
        ));
        // And the other way around, whatever one doesn't know at the end doesn't matter.
        data.extend([1, 0, 0, 0, 9, 9]);
        let start = ToHost::read(0, Reader::new(&data)).unwrap();
        assert!(matches!(start, ToHost::Start { version: 1, .. }));
    }

    #[test]
    fn what_shells_write_first() {
        let mut input = [b"Welcome!\n".as_slice(), GREETING, b"x"].concat();
        let mut data = &input[..];
        assert_eq!(wait_for_greeting(&mut data), Ok(()));
        assert_eq!(data, b"x");
        input.truncate(12);
        let said = wait_for_greeting(&mut &input[..]).unwrap_err();
        assert!(said.starts_with("Welcome!"));
    }

    #[test]
    fn sizes_that_make_sense() {
        let sensible = |width, height, scale| {
            let size = Size {
                width,
                height,
                scale,
            };
            let size = size.sensible();
            let pixels = |side: u32| (side as f32 * size.scale) as usize;
            assert!(crate::is_possible(pixels(size.width), pixels(size.height)));
            size
        };
        assert_eq!(sensible(1280, 800, 2.0).width, 1280);
        assert_eq!(sensible(0, 0, 0.0).height, 200);
        sensible(u32::MAX, u32::MAX, 99.0);
        sensible(u32::MAX, u32::MAX, 0.5);
        sensible(1, u32::MAX, f32::NAN);
    }
}
