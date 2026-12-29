//! Getting the streams that other devices open.

use std::io;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use byo::Prop;
use serde_json::Value;

use crate::error::Error;
use crate::pass::door;
use crate::stream::Stream;
use crate::wire::{
    Answer, Class, Hello, LONGEST, Offer, Peer, Refusal, read_message, write_message,
};

const PATIENCE: Duration = Duration::from_secs(20);

/// Gets all streams of a service, until it is dropped. `byo-devices` has already checked that they are allowed.
#[derive(Debug)]
pub struct Server {
    path: PathBuf,
    control: Arc<UnixStream>,
    writer: Arc<Mutex<UnixStream>>,
}

/// Ends [`Server::next_stream`] from another thread.
#[derive(Debug, Clone)]
pub struct Closer(Arc<UnixStream>);

impl Closer {
    pub fn close(&self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

impl Server {
    /// From the props of the answer to `?serve`. If another program serves the same, this one takes over.
    pub fn parse(props: &[Prop]) -> Result<Self, Error> {
        let (path, token) = door(props)?;
        let mut socket = UnixStream::connect(&path)?;
        socket.set_write_timeout(Some(PATIENCE))?;
        socket.set_read_timeout(Some(PATIENCE))?;
        let hello = Hello {
            token,
            ..Hello::default()
        };
        write_message(&mut socket, &hello)?;
        let answer: Answer = read_message(&mut socket, LONGEST)?.ok_or(Error::Lost)?;
        if let Some(error) = answer.error {
            return Err(Error::of(&error));
        }
        socket.set_read_timeout(None)?;
        let writer = socket.try_clone()?;
        Ok(Self {
            path,
            control: Arc::new(socket),
            writer: Arc::new(Mutex::new(writer)),
        })
    }

    /// Wait for the next one. `None` if `byo-devices` has ended or another program serves this now. Ask with `?serve` again
    /// then, a bit later: the orchestrator starts it again.
    pub fn next_stream(&mut self) -> Option<Incoming> {
        let offer: Offer = read_message(&mut &*self.control, LONGEST).ok()??;
        Some(Incoming {
            path: self.path.clone(),
            writer: self.writer.clone(),
            offer,
            is_done: false,
        })
    }

    pub fn closer(&self) -> Closer {
        Closer(self.control.clone())
    }
}

/// A stream that waits for an answer. Dropping it refuses it with [`Error::Busy`].
#[derive(Debug)]
#[must_use]
pub struct Incoming {
    path: PathBuf,
    writer: Arc<Mutex<UnixStream>>,
    offer: Offer,
    is_done: bool,
}

impl Incoming {
    pub fn peer(&self) -> &Peer {
        &self.offer.peer
    }

    /// What the other device has said about it. Anything can be in there.
    pub fn args(&self) -> &Value {
        &self.offer.args
    }

    pub fn class(&self) -> Class {
        self.offer.class
    }

    /// Whether the stream is made of frames, see [`Stream::framed`]. Refuse it if it is the wrong kind.
    pub fn has_datagrams(&self) -> bool {
        self.offer.datagrams
    }

    /// Say yes, and get the stream. This has to be within 30 seconds.
    pub fn accept(mut self) -> io::Result<Stream> {
        let mut socket = UnixStream::connect(&self.path)?;
        socket.set_read_timeout(Some(PATIENCE))?;
        socket.set_write_timeout(Some(PATIENCE))?;
        let hello = Hello {
            token: self.offer.stream.clone(),
            ..Hello::default()
        };
        write_message(&mut socket, &hello)?;
        let answer: Option<Answer> = read_message(&mut socket, LONGEST)?;
        // The other side may have given up meanwhile.
        if !answer.is_some_and(|a| a.ok) {
            return Err(Error::Lost.into());
        }
        self.is_done = true;
        Stream::new(socket, self.offer.peer.clone())
    }

    pub fn refuse(mut self, error: Error) {
        self.send_refusal(&error);
    }

    fn send_refusal(&mut self, error: &Error) {
        self.is_done = true;
        let refusal = Refusal {
            refuse: self.offer.stream.clone(),
            error: error.word().into(),
        };
        if let Ok(mut writer) = self.writer.lock() {
            let _ = write_message(&mut *writer, &refusal);
        }
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        if !self.is_done {
            self.send_refusal(&Error::Busy);
        }
    }
}
