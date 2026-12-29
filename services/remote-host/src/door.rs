//! What `ssh` runs. It finds what the other computer wants to see, and passes on what the two say to each other.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;

use byo_remote_frames::messages::{Kind, Message as _, State, ToHost, ToViewer, greet};

use crate::{places, session};

pub fn run() -> io::Result<()> {
    greet(&mut io::stdout())?;
    let Some(start) = ToHost::receive(&mut io::stdin().lock())? else {
        return Ok(());
    };
    let ToHost::Start {
        kind, may_start, ..
    } = &start
    else {
        return Err(io::Error::other("it doesn't say what it wants"));
    };
    let found = places::folder().and_then(|folder| match kind {
        Kind::Share => Ok(UnixStream::connect(places::socket(&folder, Kind::Share)).ok()),
        Kind::Session => session::connect(&folder, *may_start, || {
            if let Err(e) = say(State::Starting) {
                tracing::debug!("nobody listens: {e}");
            }
        }),
    });
    match found {
        Ok(Some(stream)) => pass_on(stream, &start),
        Ok(None) => say(match kind {
            Kind::Share => State::NoDesktop,
            Kind::Session => State::Ended,
        }),
        Err(e) => {
            say(State::Broken)?;
            Err(e)
        }
    }
}

fn say(state: State) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(&ToViewer::State(state).to_bytes())?;
    out.flush()
}

fn pass_on(stream: UnixStream, start: &ToHost) -> io::Result<()> {
    let mut writer = stream.try_clone()?;
    writer.write_all(&start.to_bytes())?;
    std::thread::spawn(move || {
        // If the other computer is gone, the other end should know, which also ends the loop below.
        let result = copy(&mut io::stdin().lock(), &mut writer);
        tracing::debug!("stdin has ended: {result:?}");
        let _ = writer.shutdown(Shutdown::Both);
    });
    copy(&mut &stream, &mut io::stdout().lock())
}

/// Without waiting for more, unlike `io::copy`, which may keep something
pub fn copy(from: &mut impl Read, to: &mut impl Write) -> io::Result<()> {
    let mut buffer = vec![0; 1 << 16];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => {
                to.write_all(&buffer[..count])?;
                to.flush()?;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}
