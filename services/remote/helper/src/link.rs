//! Bytes in both directions that survive a lost connection.
//!
//! Each end counts what it has sent and got, and keeps what the other one hasn't confirmed. When there is a new
//! connection, both say how much they have got, and the rest is sent again. So the app and the desktop never
//! notice that anything was lost, only that nothing came for a while.

use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::sync::{Condvar, Mutex, MutexGuard};

/// How much goes into one frame, and what is the most that the other end may put into one
const PART: usize = 64 * 1024;
const LONGEST: usize = 1024 * 1024;

/// How much is confirmed at once
const CONFIRM: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// The first one of each connection: how many bytes this end has got
    Hello(u64),
    Data(Vec<u8>),
    /// So many bytes don't have to be kept any more.
    Confirm(u64),
    /// What the app writes for people. It can get lost.
    Note(Vec<u8>),
    /// The app has ended with this status, or should end.
    End(i32),
    /// There is no such app, or its bytes can't be found any more.
    Unknown,
}

impl Frame {
    pub fn write(&self) -> Vec<u8> {
        let (kind, data) = match self {
            Self::Hello(count) => (b'H', count.to_be_bytes().to_vec()),
            Self::Data(data) => (b'D', data.clone()),
            Self::Confirm(count) => (b'C', count.to_be_bytes().to_vec()),
            Self::Note(data) => (b'N', data.clone()),
            Self::End(status) => (b'E', status.to_be_bytes().to_vec()),
            Self::Unknown => (b'U', Vec::new()),
        };
        let mut out = vec![kind];
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(data);
        out
    }

    fn read(kind: u8, data: &[u8]) -> Option<Self> {
        let count = || Some(u64::from_be_bytes(data.try_into().ok()?));
        Some(match kind {
            b'H' => Self::Hello(count()?),
            b'D' => Self::Data(data.to_vec()),
            b'C' => Self::Confirm(count()?),
            b'N' => Self::Note(data.to_vec()),
            b'E' => Self::End(i32::from_be_bytes(data.try_into().ok()?)),
            b'U' => Self::Unknown,
            _ => return None,
        })
    }
}

/// The other end has sent something that makes no sense.
#[derive(Debug, PartialEq)]
pub struct Broken;

/// Finds the frames in what comes in.
#[derive(Default)]
pub struct Frames {
    buffer: Vec<u8>,
    /// What has to come before the first one. Everything until then is ignored.
    before: Vec<u8>,
}

impl Frames {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn after(before: &[u8]) -> Self {
        Self {
            buffer: Vec::new(),
            before: before.to_vec(),
        }
    }

    /// Whether the other end has said anything that was meant for us
    pub fn has_begun(&self) -> bool {
        self.before.is_empty()
    }

    pub fn feed(&mut self, data: &[u8]) -> Result<Vec<Frame>, Broken> {
        self.buffer.extend_from_slice(data);
        if !self.before.is_empty() {
            let length = self.before.len();
            let mut windows = self.buffer.windows(length);
            match windows.position(|w| w == self.before) {
                Some(at) => {
                    self.buffer.drain(..at + length);
                    self.before.clear();
                }
                None => {
                    let rest = self.buffer.len().saturating_sub(length);
                    self.buffer.drain(..rest);
                    return Ok(Vec::new());
                }
            }
        }
        let mut frames = Vec::new();
        let mut at = 0;
        while let Some(head) = self.buffer.get(at..at + 5) {
            let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
            if length > LONGEST {
                return Err(Broken);
            }
            let Some(data) = self.buffer.get(at + 5..at + 5 + length) else {
                break;
            };
            frames.push(Frame::read(head[0], data).ok_or(Broken)?);
            at += 5 + length;
        }
        self.buffer.drain(..at);
        Ok(frames)
    }
}

/// Who writes to the current connection. It has a number, as what an older one still says doesn't count.
struct Connection {
    number: u64,
    out: Sender<Vec<u8>>,
    /// They have said how much they have got.
    is_known: bool,
}

#[derive(Default)]
struct State {
    /// How many bytes the other end has confirmed, and those after that
    confirmed: u64,
    kept: VecDeque<u8>,
    received: u64,
    /// How much of it was used, and how much of that the other end knows about
    used: u64,
    told: u64,
    connection: Option<Connection>,
    next: u64,
    is_over: bool,
}

pub struct Link {
    state: Mutex<State>,
    changed: Condvar,
    /// How many bytes are kept at most
    most: usize,
}

impl State {
    fn write(&self, frame: &Frame) {
        if let Some(connection) = &self.connection {
            // It is closed then, which whoever reads from it will notice.
            let _ = connection.out.send(frame.write());
        }
    }

    fn is_known(&self) -> bool {
        self.connection.as_ref().is_some_and(|c| c.is_known)
    }

    fn keep(&mut self, data: &[u8]) {
        for part in data.chunks(PART) {
            self.kept.extend(part);
            if self.is_known() {
                self.write(&Frame::Data(part.to_vec()));
            }
        }
    }

    /// They have so many bytes, so these don't have to be kept.
    fn confirm(&mut self, count: u64) -> Result<(), Broken> {
        let all = self.confirmed + self.kept.len() as u64;
        if count < self.confirmed || count > all {
            return Err(Broken);
        }
        self.kept.drain(..(count - self.confirmed) as usize);
        self.confirmed = count;
        Ok(())
    }
}

impl Link {
    pub fn new(most: usize) -> Self {
        Self {
            state: Mutex::default(),
            changed: Condvar::new(),
            most,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("nobody panics with it")
    }

    /// Send something, and wait while too much hasn't arrived. Returns whether there is still a use for it.
    pub fn send(&self, data: &[u8]) -> bool {
        let mut state = self.state();
        while state.kept.len() >= self.most && !state.is_over {
            state = self.changed.wait(state).expect("nobody panics with it");
        }
        if !state.is_over {
            state.keep(data);
        }
        !state.is_over
    }

    /// The same without waiting. Returns whether there was space for it.
    pub fn try_send(&self, data: &[u8]) -> bool {
        let mut state = self.state();
        if state.is_over || state.kept.len() >= self.most {
            return false;
        }
        state.keep(data);
        true
    }

    /// Something that isn't counted. It is lost without a connection.
    pub fn tell(&self, frame: &Frame) {
        let state = self.state();
        if state.is_known() {
            state.write(frame);
        }
    }

    /// There is a new connection, and what goes to `out` is sent there. Returns its number.
    pub fn connect(&self, out: Sender<Vec<u8>>) -> u64 {
        let mut state = self.state();
        state.next += 1;
        let number = state.next;
        state.connection = Some(Connection {
            number,
            out,
            is_known: false,
        });
        state.write(&Frame::Hello(state.received));
        number
    }

    /// A connection has ended. Returns whether it was the current one.
    pub fn disconnect(&self, number: u64) -> bool {
        let mut state = self.state();
        let is_it = state
            .connection
            .as_ref()
            .is_some_and(|c| c.number == number);
        if is_it {
            state.connection = None;
        }
        is_it
    }

    pub fn is_connected(&self) -> bool {
        self.state().is_known()
    }

    /// Something came over a connection. Returns it if it is for whoever uses the link.
    pub fn hear(&self, number: u64, frame: Frame) -> Result<Option<Frame>, Broken> {
        let mut state = self.state();
        if state.connection.as_ref().is_none_or(|c| c.number != number) {
            return Ok(None);
        }
        match frame {
            Frame::Hello(count) => {
                state.confirm(count)?;
                if let Some(connection) = &mut state.connection {
                    connection.is_known = true;
                }
                let kept: Vec<u8> = state.kept.iter().copied().collect();
                for part in kept.chunks(PART) {
                    state.write(&Frame::Data(part.to_vec()));
                }
                self.changed.notify_all();
                Ok(Some(Frame::Hello(count)))
            }
            // Nobody knows where it belongs before that.
            Frame::Data(_) if !state.is_known() => Err(Broken),
            Frame::Data(data) => {
                state.received += data.len() as u64;
                Ok(Some(Frame::Data(data)))
            }
            // With a new connection, more was confirmed than what they have used.
            Frame::Confirm(count) if count < state.confirmed => Ok(None),
            Frame::Confirm(count) => {
                state.confirm(count)?;
                self.changed.notify_all();
                Ok(None)
            }
            other => Ok(Some(other)),
        }
    }

    /// So many bytes that came were passed on, so there can be more.
    pub fn used(&self, count: usize) {
        let mut state = self.state();
        state.used += count as u64;
        if state.used - state.told >= CONFIRM && state.is_known() {
            state.told = state.used;
            state.write(&Frame::Confirm(state.used));
        }
    }

    /// Nobody needs it any more, so nobody has to wait for it.
    pub fn end(&self) {
        self.state().is_over = true;
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    /// All frames that were written
    fn frames(from: &Receiver<Vec<u8>>) -> Vec<Frame> {
        let all: Vec<u8> = from.try_iter().flatten().collect();
        Frames::new().feed(&all).unwrap()
    }

    /// Pass on what was written. Returns the data that has arrived.
    fn pass(from: &Receiver<Vec<u8>>, to: &Link, number: u64) -> Vec<u8> {
        let mut data = Vec::new();
        for frame in frames(from) {
            if let Some(Frame::Data(part)) = to.hear(number, frame).unwrap() {
                to.used(part.len());
                data.extend(part);
            }
        }
        data
    }

    #[test]
    fn frames_in_pieces() {
        let all = [
            Frame::Hello(7),
            Frame::Data(b"abc".to_vec()),
            Frame::Confirm(1 << 40),
            Frame::Note(Vec::new()),
            Frame::End(-1),
            Frame::Unknown,
        ];
        let mut bytes = b"Welcome to Office!\nbyo-remote-".to_vec();
        bytes.extend(crate::HELLO);
        bytes.extend(all.iter().flat_map(Frame::write));
        for size in [1, 2, 7, 1000] {
            let mut frames = Frames::after(crate::HELLO);
            let mut found = Vec::new();
            for part in bytes.chunks(size) {
                found.extend(frames.feed(part).unwrap());
            }
            assert_eq!(found, all, "{size}");
            assert!(frames.has_begun());
        }
        assert_eq!(Frames::new().feed(b"Hello, World"), Err(Broken));
        assert_eq!(Frames::new().feed(b"X\0\0\0\0"), Err(Broken));
    }

    #[test]
    fn what_was_lost_comes_again() {
        let (here, there) = (Link::new(1 << 20), Link::new(1 << 20));
        assert!(here.try_send(b"one "));
        let (to_there, from_here) = channel();
        let (to_here, from_there) = channel();
        let (a, b) = (here.connect(to_there), there.connect(to_here));
        // Nothing is sent before one knows what they have.
        assert!(!here.is_connected());
        assert_eq!(pass(&from_there, &here, a), b"");
        assert_eq!(pass(&from_here, &there, b), b"one ");
        here.try_send(b"two ");
        assert_eq!(pass(&from_here, &there, b), b"two ");
        // This one never arrives.
        here.try_send(b"three ");
        drop(from_here);
        assert!(here.disconnect(a) && there.disconnect(b));
        here.try_send(b"four");
        there.send(b"back");
        let (to_there, from_here) = channel();
        let (to_here, from_there) = channel();
        let (c, d) = (here.connect(to_there), there.connect(to_here));
        assert_eq!(pass(&from_there, &here, c), b"");
        assert_eq!(pass(&from_here, &there, d), b"three four");
        assert_eq!(pass(&from_there, &here, c), b"back");
        // The old connection has nothing to say any more.
        assert_eq!(here.hear(a, Frame::Data(b"x".to_vec())), Ok(None));
        assert!(!here.disconnect(a) && here.is_connected());
    }

    #[test]
    fn only_so_much_is_kept() {
        let link = Link::new(100_000);
        let (out, written) = channel();
        let number = link.connect(out);
        link.hear(number, Frame::Hello(0)).unwrap();
        assert!(link.try_send(&[0; 100_000]));
        assert!(!link.try_send(&[1]));
        assert_eq!(frames(&written).len(), 3);
        assert_eq!(link.hear(number, Frame::Confirm(99_999)), Ok(None));
        assert!(link.try_send(&[1]));
        assert_eq!(link.hear(number, Frame::Confirm(5)), Ok(None));
        assert_eq!(link.hear(number, Frame::Hello(5)), Err(Broken));
        assert_eq!(link.hear(number, Frame::Confirm(1 << 30)), Err(Broken));
        link.end();
        assert!(!link.send(&[1]));
    }

    #[test]
    fn what_was_used_is_confirmed() {
        let link = Link::new(100);
        let (out, written) = channel();
        let number = link.connect(out);
        assert_eq!(link.hear(number, Frame::Data(vec![0])), Err(Broken));
        link.hear(number, Frame::Hello(0)).unwrap();
        frames(&written);
        let data = vec![0; CONFIRM as usize];
        link.hear(number, Frame::Data(data.clone())).unwrap();
        link.used(1);
        assert_eq!(frames(&written), []);
        link.used(data.len() - 1);
        assert_eq!(frames(&written), [Frame::Confirm(CONFIRM)]);
    }
}
