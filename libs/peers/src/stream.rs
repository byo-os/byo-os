//! One stream to or from another device.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use crate::framed::{FrameReader, FrameWriter};
use crate::wire::Peer;

/// Bytes in both directions, in order. It is a socket on this computer, so all that works with one does, too.
///
/// Reading returns 0 when the other side has finished, but also if the connection was lost. So whoever has to know that
/// everything is there has to say it in what is sent.
#[derive(Debug)]
pub struct Stream {
    socket: UnixStream,
    peer: Arc<Peer>,
}

impl Stream {
    pub(crate) fn new(socket: UnixStream, peer: Peer) -> io::Result<Self> {
        socket.set_read_timeout(None)?;
        socket.set_write_timeout(None)?;
        Ok(Self {
            socket,
            peer: Arc::new(peer),
        })
    }

    /// Who is at the other end
    pub fn peer(&self) -> &Peer {
        &self.peer
    }

    /// The same stream once more, such as for another thread that writes
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            socket: self.socket.try_clone()?,
            peer: self.peer.clone(),
        })
    }

    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.socket.set_read_timeout(timeout)
    }

    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.socket.set_write_timeout(timeout)
    }

    /// `Write` says that there is no more to come, and the other side can still answer. `Both` ends it, also for clones
    /// that wait in another thread.
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.socket.shutdown(how)
    }

    /// For one that was opened with `datagrams`. The writer can be given to another thread.
    pub fn framed(self) -> io::Result<(FrameReader, FrameWriter)> {
        let writer = self.try_clone()?;
        Ok((FrameReader::new(self), FrameWriter::new(writer)))
    }

    /// The socket itself, such as for a program that gets it as its stdin and stdout
    pub fn into_socket(self) -> UnixStream {
        self.socket
    }
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (&self.socket).read(buffer)
    }
}

impl Write for Stream {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        (&self.socket).write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for &Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (&self.socket).read(buffer)
    }
}

impl Write for &Stream {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        (&self.socket).write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl AsFd for Stream {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

impl AsRawFd for Stream {
    fn as_raw_fd(&self) -> RawFd {
        self.socket.as_raw_fd()
    }
}
