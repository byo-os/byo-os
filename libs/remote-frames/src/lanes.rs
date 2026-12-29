//! Brings what a [`Far`](crate::feed::Far) says to the other side: with one stream for everything, as over SSH, or one for each
//! [`Lane`], if the connection can have several that don't wait for each other.

use std::collections::HashMap;
use std::io::{self, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::feed::Out;
use crate::link::Link;
use crate::wire::Lane;

/// Opens a stream for a lane. It may take a while. This is for `byo_peers::Stream::into_socket`.
pub type Open = Arc<dyn Fn(Lane) -> io::Result<UnixStream> + Send + Sync>;

pub enum Lanes {
    One(Link),
    Many(Many),
}

impl Lanes {
    /// Never waits.
    pub fn send(&mut self, all: Vec<Out>) {
        for out in all {
            match (&mut *self, out) {
                (Self::One(link), Out::Send(message)) => link.send(&message),
                // What is on its way there can't be called back.
                (Self::One(_), Out::Reset(_)) => {}
                (Self::Many(many), Out::Send(message)) => many.link(message.lane()).send(&message),
                (Self::Many(many), Out::Reset(lane)) => many.reset(lane),
            }
        }
    }

    pub fn close(&mut self) {
        match self {
            Self::One(link) => link.close(),
            Self::Many(many) => many.streams.clear(),
        }
    }
}

/// A stream for each lane, that is only opened once there is something for it
pub struct Many {
    open: Open,
    /// One of them doesn't work any more.
    failed: Arc<dyn Fn() + Send + Sync>,
    streams: HashMap<Lane, Stream>,
}

impl Many {
    pub fn new(open: Open, failed: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            open,
            failed: Arc::new(failed),
            streams: HashMap::new(),
        }
    }

    fn link(&mut self, lane: Lane) -> &Link {
        let stream = || {
            let state = Arc::new(Mutex::new(State::Waiting));
            let out = Lazy {
                lane,
                open: self.open.clone(),
                state: state.clone(),
                socket: None,
            };
            let (failed, ended) = (self.failed.clone(), state.clone());
            let gone = move || {
                if !matches!(*lock(&ended), State::Ended) {
                    failed();
                }
            };
            Stream {
                link: Link::new(out, gone),
                state,
            }
        };
        &self.streams.entry(lane).or_insert_with(stream).link
    }

    fn reset(&mut self, lane: Lane) {
        self.streams.remove(&lane);
    }
}

enum State {
    Waiting,
    Open(UnixStream),
    /// We don't want it any more.
    Ended,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().expect("nobody panics with it")
}

struct Stream {
    link: Link,
    state: Arc<Mutex<State>>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        let old = std::mem::replace(&mut *lock(&self.state), State::Ended);
        if let State::Open(socket) = old {
            // Also what is being written right now
            let _ = socket.shutdown(Shutdown::Both);
        }
        self.link.close();
    }
}

/// Is opened by the thread that writes, so that nobody else has to wait.
struct Lazy {
    lane: Lane,
    open: Open,
    state: Arc<Mutex<State>>,
    socket: Option<UnixStream>,
}

impl Write for Lazy {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if matches!(*lock(&self.state), State::Ended) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if self.socket.is_none() {
            let socket = (self.open)(self.lane)?;
            let mut state = lock(&self.state);
            if matches!(*state, State::Ended) {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            *state = State::Open(socket.try_clone()?);
            drop(state);
            self.socket = Some(socket);
        }
        match &mut self.socket {
            Some(socket) => socket.write(data),
            None => Err(io::ErrorKind::NotConnected.into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::Message as _;
    use crate::wire::ToNear;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn one_for_each_lane() {
        let (give, take) = mpsc::channel();
        let give = Mutex::new(give);
        let open = move |lane: Lane| -> io::Result<UnixStream> {
            let (ours, theirs) = UnixStream::pair()?;
            give.lock().unwrap().send((lane, theirs)).unwrap();
            Ok(ours)
        };
        let (fail, failed) = mpsc::channel();
        let fail = Mutex::new(fail);
        let many = Many::new(Arc::new(open), move || {
            let _ = fail.lock().unwrap().send(());
        });
        let mut lanes = Lanes::Many(many);
        let picture = |packet: u32| {
            Out::Send(ToNear::Picture {
                packet,
                run: 1,
                number: 0,
                after: 0,
                mask: Vec::new(),
                data: vec![7; 100_000],
            })
        };
        // Nobody reads the video, and the rest doesn't wait for it.
        lanes.send((0..50).map(picture).collect());
        let (lane, mut video) = take.recv().unwrap();
        assert_eq!(lane, Lane::Run(1));
        let gone = ToNear::Gone { packet: 4, feed: 5 };
        lanes.send(vec![Out::Send(gone.clone()), Out::Send(ToNear::Pong(6))]);
        let (lane, mut control) = take.recv().unwrap();
        assert_eq!(lane, Lane::Control);
        for expected in [gone, ToNear::Pong(6)] {
            assert_eq!(ToNear::receive(&mut control).unwrap(), Some(expected));
        }
        // Most of it never comes.
        lanes.send(vec![Out::Reset(Lane::Run(1))]);
        let mut count = 0;
        while let Ok(Some(_)) = ToNear::receive(&mut video) {
            count += 1;
        }
        assert!(count < 50, "{count}");
        assert!(failed.recv_timeout(Duration::from_millis(50)).is_err());
        // The other side ends one.
        drop(control);
        for number in 0..100 {
            lanes.send(vec![Out::Send(ToNear::Pong(number))]);
            if failed.recv_timeout(Duration::from_millis(50)).is_ok() {
                return;
            }
        }
        panic!("nobody has heard of it");
    }
}
