//! What a client talks over.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::net::UnixStream;
use std::process::Child;

type End = Box<dyn FnOnce() + Send>;

/// Something to read from, something to write to, and how to end both. Ending it has to make a read that waits return.
pub struct Transport {
    pub(crate) reader: Box<dyn Read + Send>,
    pub(crate) writer: Box<dyn Write + Send>,
    pub(crate) end: End,
}

impl Transport {
    pub fn new(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        end: impl FnOnce() + Send + 'static,
    ) -> Self {
        Self {
            reader: Box::new(reader),
            writer: Box::new(writer),
            end: Box::new(end),
        }
    }

    pub fn unix(stream: UnixStream) -> io::Result<Self> {
        let (reader, writer) = (stream.try_clone()?, stream.try_clone()?);
        let end = move || drop(stream.shutdown(Shutdown::Both));
        Ok(Self::new(reader, writer, end))
    }

    pub fn tcp(stream: TcpStream) -> io::Result<Self> {
        // Keys and the pointer are small, and should arrive at once.
        stream.set_nodelay(true)?;
        let (reader, writer) = (stream.try_clone()?, stream.try_clone()?);
        let end = move || drop(stream.shutdown(Shutdown::Both));
        Ok(Self::new(reader, writer, end))
    }

    /// A program whose stdin and stdout are the connection, such as `ssh -W`. Both have to be pipes. It is ended with
    /// the connection.
    pub fn child(mut child: Child) -> io::Result<Self> {
        let missing = || io::Error::other("the program has no pipes");
        let reader = child.stdout.take().ok_or_else(missing)?;
        let writer = child.stdin.take().ok_or_else(missing)?;
        let end = move || {
            let _ = child.kill();
            // It is over soon, but nobody should have to wait for that.
            std::thread::spawn(move || drop(child.wait()));
        };
        Ok(Self::new(reader, writer, end))
    }
}
