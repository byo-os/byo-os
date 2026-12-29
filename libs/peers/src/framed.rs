//! Streams that can also have datagrams, for sound, video and pointers: a kind (`u8`), a length (`u32`, big endian), and the
//! data.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

use crate::stream::Stream;

/// Longer ones are an error.
pub const LARGEST_FRAME: usize = 1 << 20;

pub const DATA: u8 = 0;
pub const DATAGRAM: u8 = 1;
pub const INFO: u8 = 2;

const HEAD: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// These all arrive, in order, and each as it was sent.
    Data(Vec<u8>),
    /// These may be lost or arrive in another order. If something else has to wait, they are left out.
    Datagram(Vec<u8>),
    /// How the way there is. The first one comes at once, and then another one whenever it changes.
    Info(Info),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    /// There and back, in milliseconds
    pub rtt: f64,
    /// Which part of all is lost, from 0 to 1
    pub loss: f64,
    /// About how many bits there is room for in a second, or 0 if that isn't known yet
    pub rate: f64,
    /// How large a datagram can be. Larger ones are left out.
    pub largest: usize,
    /// Over a server
    pub relayed: bool,
}

impl Default for Info {
    fn default() -> Self {
        Self {
            rtt: 0.0,
            loss: 0.0,
            rate: 0.0,
            largest: 1100,
            relayed: false,
        }
    }
}

/// Takes frames apart as they come. It is also what `byo-devices` uses.
#[derive(Debug, Default)]
pub struct Splitter {
    buffer: Vec<u8>,
    start: usize,
}

impl Splitter {
    pub fn feed(&mut self, data: &[u8]) {
        if self.start > 0 {
            self.buffer.drain(..self.start);
            self.start = 0;
        }
        self.buffer.extend_from_slice(data);
    }

    /// The next frame, if all of it is there, whatever kind it is
    pub fn take(&mut self) -> io::Result<Option<(u8, Vec<u8>)>> {
        let rest = &self.buffer[self.start..];
        let Some((head, rest)) = rest.split_first_chunk::<HEAD>() else {
            return Ok(None);
        };
        let [kind, length @ ..] = *head;
        let length = u32::from_be_bytes(length) as usize;
        if length > LARGEST_FRAME {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the frame is too large",
            ));
        }
        let Some(data) = rest.get(..length) else {
            return Ok(None);
        };
        let data = data.to_vec();
        self.start += HEAD + length;
        Ok(Some((kind, data)))
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.buffer.len()
    }
}

/// A frame as it is sent
pub fn encode(kind: u8, data: &[u8]) -> io::Result<Vec<u8>> {
    if data.len() > LARGEST_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the frame is too large",
        ));
    }
    let mut all = Vec::with_capacity(HEAD + data.len());
    all.push(kind);
    all.extend((data.len() as u32).to_be_bytes());
    all.extend(data);
    Ok(all)
}

#[derive(Debug)]
pub struct FrameReader {
    stream: Stream,
    splitter: Splitter,
}

impl FrameReader {
    pub(crate) fn new(stream: Stream) -> Self {
        Self {
            stream,
            splitter: Splitter::default(),
        }
    }

    pub fn stream(&self) -> &Stream {
        &self.stream
    }

    /// The next frame, or `None` at the end. With a timeout for reading, `WouldBlock` means that none has come yet, and one
    /// can just call it again.
    pub fn next_frame(&mut self) -> io::Result<Option<Frame>> {
        loop {
            while let Some((kind, data)) = self.splitter.take()? {
                match kind {
                    DATA => return Ok(Some(Frame::Data(data))),
                    DATAGRAM => return Ok(Some(Frame::Datagram(data))),
                    INFO => return Ok(Some(Frame::Info(serde_json::from_slice(&data)?))),
                    // Newer versions may have others.
                    _ => {}
                }
            }
            let mut part = [0; 16 * 1024];
            match self.stream.read(&mut part) {
                Ok(0) if self.splitter.is_empty() => return Ok(None),
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(count) => self.splitter.feed(&part[..count]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// If writing fails, also because of a timeout, half of a frame may have been sent, so the stream can't be used any more.
#[derive(Debug)]
pub struct FrameWriter {
    stream: Stream,
}

impl FrameWriter {
    pub(crate) fn new(stream: Stream) -> Self {
        Self { stream }
    }

    pub fn stream(&self) -> &Stream {
        &self.stream
    }

    /// Waits while the other side is slower.
    pub fn send(&mut self, data: &[u8]) -> io::Result<()> {
        self.stream.write_all(&encode(DATA, data)?)
    }

    /// This isn't held up by a slow connection, unless there is something from `send` before it that still waits.
    pub fn send_datagram(&mut self, data: &[u8]) -> io::Result<()> {
        self.stream.write_all(&encode(DATAGRAM, data)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_come_in_any_parts() {
        let all = [
            encode(DATA, b"").unwrap(),
            encode(DATAGRAM, b"abc").unwrap(),
            encode(9, b"new").unwrap(),
            encode(DATA, &[7; 3000]).unwrap(),
        ];
        let data = all.concat();
        for size in [1, 2, 5, 7, 1000, data.len()] {
            let mut splitter = Splitter::default();
            let mut found = Vec::new();
            for part in data.chunks(size) {
                splitter.feed(part);
                while let Some((kind, data)) = splitter.take().unwrap() {
                    found.push(encode(kind, &data).unwrap());
                }
            }
            assert_eq!(found, all);
            assert!(splitter.is_empty());
        }
    }

    #[test]
    fn frames_have_a_limit() {
        let mut splitter = Splitter::default();
        splitter.feed(&[0, 0xff, 0, 0, 0]);
        assert!(splitter.take().is_err());
        assert!(encode(DATA, &vec![0; LARGEST_FRAME + 1]).is_err());
    }
}
