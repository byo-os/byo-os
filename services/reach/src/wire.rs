//! What the two sides of an input session send each other as datagrams, which may be lost, late, twice or in another order.
//!
//! So they don't say what has changed, but how it is: the sum of all movement so far, all keys and buttons that are held, and
//! each event that the other side hasn't confirmed yet. Any one that arrives makes up for all that didn't.
//!
//! Everything here comes from another device, so nothing in it is taken for granted.

use crate::codes;

const VERSION: u8 = 1;
const HANDS: u8 = 1;
const ECHO: u8 = 2;
const PAD: u8 = 3;
const PAD_ECHO: u8 = 4;

/// All are one of these sizes, so that their length doesn't say what is typed.
const SMALL: usize = 256;
pub const LARGE: usize = 1100;
const ECHO_SIZE: usize = 64;

/// How much of a pixel one step of a sum is
pub const UNIT: f64 = 1.0 / 64.0;

pub const MOST_KEYS: usize = 16;
pub const BUTTONS: u8 = 5;

/// The bit of a button among those that are held
pub fn bit(button: u8) -> u8 {
    1u8.checked_shl(button.into()).unwrap_or(0)
}

/// Longer text goes over the stream.
pub const LONGEST_TEXT: usize = 64;
const LONGEST_KEY: usize = 32;

const FINGERS: u8 = 1;

pub mod mods {
    pub const SHIFT: u8 = 1;
    pub const CTRL: u8 = 2;
    pub const ALT: u8 = 4;
    pub const META: u8 = 8;
    pub const ALL: u8 = 15;
    pub const NAMES: [(u8, &str); 4] = [
        (SHIFT, "mod-shift"),
        (CTRL, "mod-ctrl"),
        (ALT, "mod-alt"),
        (META, "mod-meta"),
    ];
}

/// Something that people do with all windows, see “All windows at once” in `WINDOWS.md`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desk {
    NextSpace,
    PreviousSpace,
    Windows,
    Desktop,
}

impl Desk {
    pub const ALL: [(Self, &str); 4] = [
        (Self::NextSpace, "next-space"),
        (Self::PreviousSpace, "previous-space"),
        (Self::Windows, "show-windows"),
        (Self::Desktop, "show-desktop"),
    ];

    pub fn of(name: &str) -> Option<Self> {
        let found = Self::ALL.iter().find(|(_, n)| *n == name);
        found.map(|(desk, _)| *desk)
    }

    /// The message to the window manager
    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// The number of a button, as in events of pointers
    Press(u8),
    Release(u8),
    KeyDown {
        code: u8,
        mods: u8,
        key: String,
        text: String,
    },
    KeyUp(u8),
    Text(String),
    /// Text that was sent over the stream, by its number
    Long(u32),
    Desk(Desk),
}

impl What {
    /// Whether it lets go of something, which has to happen however late it is
    pub fn is_release(&self) -> bool {
        matches!(self, Self::Release(_) | Self::KeyUp(_))
    }
}

/// Sums of all movement since the start. They may wrap around.
pub type Sum = (i32, i32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// In milliseconds since the start
    pub time: u32,
    /// Where the pointer was then
    pub at: Sum,
    pub what: What,
}

/// How it is with the hands of whoever controls the other device
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hands {
    pub session: u32,
    /// Of this datagram, from 1
    pub seq: u32,
    pub time: u32,
    pub moved: Sum,
    pub scrolled: Sum,
    /// There are fingers that scroll.
    pub has_fingers: bool,
    /// A bit for each button that is held
    pub buttons: u8,
    pub keys: Vec<u8>,
    /// The number of the last event that there was
    pub last: u32,
    /// The number of the first of these
    pub first: u32,
    /// Those that aren't confirmed yet, or as many of them as fit
    pub events: Vec<Event>,
}

/// What comes back
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Echo {
    pub session: u32,
    /// The newest datagram that has arrived
    pub seq: u32,
    /// The `time` of that one
    pub time: u32,
    /// For how many milliseconds that has waited
    pub held: u16,
    /// The number of the last event that was done
    pub done: u32,
}

/// How the controller of a game is held, as `State::text` of `byo-pads` says it
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadState {
    pub session: u32,
    /// Of this datagram, from 1
    pub seq: u32,
    pub state: String,
}

/// The answer to some of those
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadEcho {
    pub session: u32,
    pub seq: u32,
}

/// The length of what a controller says
const LONGEST_STATE: usize = 240;

impl PadState {
    pub fn encode(&self) -> Vec<u8> {
        let mut all = vec![VERSION, PAD];
        all.extend(self.session.to_be_bytes());
        all.extend(self.seq.to_be_bytes());
        // A part of it would say something else.
        let is_short = self.state.len() <= LONGEST_STATE;
        put_text(
            &mut all,
            if is_short { &self.state } else { "" },
            LONGEST_STATE,
        );
        all
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        let mut from = Reader(data);
        if (from.u8()?, from.u8()?) != (VERSION, PAD) {
            return None;
        }
        let (session, seq) = (from.u32()?, from.u32()?);
        let state = from.text(LONGEST_STATE)?;
        let is_known = |c: char| c.is_ascii_alphanumeric() || " =,.-".contains(c);
        let is_sane = seq != 0 && state.chars().all(is_known);
        is_sane.then_some(Self {
            session,
            seq,
            state,
        })
    }
}

impl PadEcho {
    pub fn encode(&self) -> Vec<u8> {
        let mut all = vec![VERSION, PAD_ECHO];
        all.extend(self.session.to_be_bytes());
        all.extend(self.seq.to_be_bytes());
        all
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        let mut from = Reader(data);
        if (from.u8()?, from.u8()?) != (VERSION, PAD_ECHO) {
            return None;
        }
        let (session, seq) = (from.u32()?, from.u32()?);
        Some(Self { session, seq })
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (part, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(part)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2)?.try_into().ok().map(u16::from_be_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)?.try_into().ok().map(u32::from_be_bytes)
    }

    fn sum(&mut self) -> Option<Sum> {
        Some((self.u32()?.cast_signed(), self.u32()?.cast_signed()))
    }

    fn text(&mut self, longest: usize) -> Option<String> {
        let length = usize::from(self.u8()?);
        if length > longest {
            return None;
        }
        let text = std::str::from_utf8(self.take(length)?).ok()?;
        Some(text.to_owned())
    }

    fn code(&mut self) -> Option<u8> {
        self.u8().filter(|c| codes::name(*c).is_some())
    }

    fn button(&mut self) -> Option<u8> {
        self.u8().filter(|b| *b < BUTTONS)
    }

    fn event(&mut self) -> Option<Event> {
        let (time, at) = (self.u32()?, self.sum()?);
        let what = match self.u8()? {
            0 => What::Press(self.button()?),
            1 => What::Release(self.button()?),
            2 => What::KeyDown {
                code: self.code()?,
                mods: self.u8()? & mods::ALL,
                key: self.text(LONGEST_KEY).filter(|k| codes::is_key(k))?,
                text: self.text(LONGEST_KEY)?,
            },
            3 => What::KeyUp(self.code()?),
            4 => What::Text(self.text(LONGEST_TEXT)?),
            5 => What::Long(self.u32()?),
            6 => What::Desk(Desk::ALL.get(usize::from(self.u8()?))?.0),
            _ => return None,
        };
        Some(Event { time, at, what })
    }
}

fn put_sum(to: &mut Vec<u8>, (x, y): Sum) {
    to.extend(x.to_be_bytes());
    to.extend(y.to_be_bytes());
}

fn put_text(to: &mut Vec<u8>, text: &str, longest: usize) {
    let end = text.floor_char_boundary(longest);
    to.push(end as u8);
    to.extend(&text.as_bytes()[..end]);
}

fn put_event(to: &mut Vec<u8>, event: &Event) {
    to.extend(event.time.to_be_bytes());
    put_sum(to, event.at);
    match &event.what {
        What::Press(button) => to.extend([0, *button]),
        What::Release(button) => to.extend([1, *button]),
        What::KeyDown {
            code,
            mods,
            key,
            text,
        } => {
            to.extend([2, *code, *mods]);
            put_text(to, key, LONGEST_KEY);
            put_text(to, text, LONGEST_KEY);
        }
        What::KeyUp(code) => to.extend([3, *code]),
        What::Text(text) => {
            to.push(4);
            put_text(to, text, LONGEST_TEXT);
        }
        What::Long(number) => {
            to.push(5);
            to.extend(number.to_be_bytes());
        }
        What::Desk(desk) => to.extend([6, *desk as u8]),
    }
}

impl Hands {
    /// `events` are all that aren't confirmed yet. Those that don't fit into `most` bytes have to wait.
    pub fn encode<'a>(&self, events: impl Iterator<Item = &'a Event>, most: usize) -> Vec<u8> {
        let most = most.clamp(SMALL, LARGE);
        let mut all = Vec::with_capacity(most);
        all.extend([VERSION, HANDS]);
        for number in [self.session, self.seq, self.time] {
            all.extend(number.to_be_bytes());
        }
        put_sum(&mut all, self.moved);
        put_sum(&mut all, self.scrolled);
        all.push(if self.has_fingers { FINGERS } else { 0 });
        all.push(self.buttons);
        let keys = &self.keys[..self.keys.len().min(MOST_KEYS)];
        all.push(keys.len() as u8);
        all.extend(keys);
        all.extend(self.last.to_be_bytes());
        all.extend(self.first.to_be_bytes());
        let count_at = all.len();
        all.push(0);
        for event in events.take(usize::from(u8::MAX)) {
            let end = all.len();
            put_event(&mut all, event);
            if all.len() > most {
                all.truncate(end);
                break;
            }
            all[count_at] += 1;
        }
        let size = if all.len() <= SMALL { SMALL } else { most };
        all.resize(size, 0);
        all
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() > LARGE {
            return None;
        }
        let mut from = Reader(data);
        if (from.u8()?, from.u8()?) != (VERSION, HANDS) {
            return None;
        }
        let (session, seq, time) = (from.u32()?, from.u32()?, from.u32()?);
        let (moved, scrolled) = (from.sum()?, from.sum()?);
        let (flags, buttons) = (from.u8()?, from.u8()?);
        let count = usize::from(from.u8()?);
        if count > MOST_KEYS || buttons >> BUTTONS != 0 || seq == 0 {
            return None;
        }
        let keys: Vec<u8> = (0..count).map(|_| from.code()).collect::<Option<_>>()?;
        let (last, first) = (from.u32()?, from.u32()?);
        let count = from.u8()?;
        let events: Vec<Event> = (0..count).map(|_| from.event()).collect::<Option<_>>()?;
        if !events.is_empty() {
            let end = first.checked_add(u32::from(count) - 1)?;
            if first == 0 || end > last {
                return None;
            }
        }
        Some(Self {
            session,
            seq,
            time,
            moved,
            scrolled,
            has_fingers: flags & FINGERS != 0,
            buttons,
            keys,
            last,
            first,
            events,
        })
    }
}

impl Echo {
    pub fn encode(&self) -> Vec<u8> {
        let mut all = vec![VERSION, ECHO];
        for number in [self.session, self.seq, self.time, self.done] {
            all.extend(number.to_be_bytes());
        }
        all.extend(self.held.to_be_bytes());
        all.resize(ECHO_SIZE, 0);
        all
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        let mut from = Reader(data);
        if (from.u8()?, from.u8()?) != (VERSION, ECHO) {
            return None;
        }
        Some(Self {
            session: from.u32()?,
            seq: from.u32()?,
            time: from.u32()?,
            done: from.u32()?,
            held: from.u16()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Random;

    fn full() -> Hands {
        let events = vec![
            What::Press(0),
            What::Release(4),
            What::KeyDown {
                code: codes::number("KeyE").unwrap(),
                mods: mods::ALT,
                key: "€".into(),
                text: "€".into(),
            },
            What::KeyUp(1),
            What::Text("日本語".into()),
            What::Long(7),
            What::Desk(Desk::Desktop),
        ];
        let events = events.into_iter().enumerate().map(|(i, what)| Event {
            time: i as u32,
            at: (i as i32, -1),
            what,
        });
        Hands {
            session: 9,
            seq: 3,
            time: 1000,
            moved: (i32::MIN, 77),
            scrolled: (0, -640),
            has_fingers: true,
            buttons: 0b10001,
            keys: vec![1, 2],
            last: 11,
            first: 5,
            events: events.collect(),
        }
    }

    #[test]
    fn there_and_back() {
        let hands = full();
        let data = hands.encode(hands.events.iter(), LARGE);
        assert_eq!(data.len(), SMALL);
        assert_eq!(Hands::decode(&data), Some(hands));
        let echo = Echo {
            session: 9,
            seq: 3,
            time: 1000,
            held: 12,
            done: 11,
        };
        assert_eq!(Echo::decode(&echo.encode()), Some(echo));
        assert_eq!(Echo::decode(&data), None);
        assert_eq!(Hands::decode(&echo.encode()), None);
    }

    #[test]
    fn what_does_not_fit_waits() {
        let mut hands = full();
        hands.last = 4 + 100;
        let long = Event {
            time: 0,
            at: (0, 0),
            what: What::Text("x".repeat(LONGEST_TEXT)),
        };
        hands.events = vec![long; 100];
        for most in [0, 700, 5000] {
            let data = hands.encode(hands.events.iter(), most);
            assert!(data.len() <= most.clamp(SMALL, LARGE));
            let back = Hands::decode(&data).unwrap();
            assert!(!back.events.is_empty() && back.events.len() < 100);
            assert_eq!(back.first, 5);
        }
    }

    #[test]
    fn numbers_that_make_no_sense() {
        let mut hands = full();
        hands.first = u32::MAX;
        assert_eq!(
            Hands::decode(&hands.encode(hands.events.iter(), LARGE)),
            None
        );
        hands.first = 0;
        assert_eq!(
            Hands::decode(&hands.encode(hands.events.iter(), LARGE)),
            None
        );
        // One more than there were
        hands.first = 6;
        assert_eq!(
            Hands::decode(&hands.encode(hands.events.iter(), LARGE)),
            None
        );
    }

    /// Anything can arrive, and nothing of it may be a reason to stop.
    #[test]
    fn broken_datagrams() {
        let mut random = Random::new(1);
        let hands = full();
        let good = hands.encode(hands.events.iter(), LARGE);
        for _ in 0..50_000 {
            let mut data = good.clone();
            for _ in 0..random.below(6) + 1 {
                let at = random.below(data.len() as u64) as usize;
                data[at] = random.below(256) as u8;
            }
            data.truncate(random.below(data.len() as u64 + 1) as usize);
            if let Some(read) = Hands::decode(&data) {
                assert!(read.keys.len() <= MOST_KEYS);
                assert!(read.keys.iter().all(|k| codes::name(*k).is_some()));
            }
            let _ = Echo::decode(&data);
            let noise: Vec<u8> = (0..random.below(300))
                .map(|_| random.below(256) as u8)
                .collect();
            let _ = (Hands::decode(&noise), Echo::decode(&noise));
        }
    }
}
