//! `byo-devices-pipe <device> <service>` connects stdin and stdout with a service of another device, for programs that only
//! know pipes, such as `ssh` with `ProxyCommand`. This only leads to what `shell` allows there.
//!
//! `byo-devices` starts it as `byo-devices-pipe --objects <number>` for each device that may ask our daemons something. The
//! orchestrator then talks to it as to any program, with the profile `peer-<feature>`. See `CONNECTED.md`.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use byo_devices::filter::{Inward, Outward, Reader, TooMuch, write};
use byo_devices::folder;
use byo_peers::Error;
use byo_peers::wire::{Answer, Hello, LONGEST, read_message, write_message};

/// How long to wait for the other device, and for someone there who is asked
const REACH: u32 = 20;
const PATIENCE: Duration = Duration::from_secs(150);

/// The other device has to read what we say within that time, or it has to begin anew.
const SLOW: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let result = match words[..] {
        ["--objects", number] => objects(number),
        [device, service] if !device.starts_with('-') => plain(device, service),
        _ => {
            eprintln!("Usage: byo-devices-pipe <device> <service>");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("byo-devices-pipe: {e}");
            ExitCode::FAILURE
        }
    }
}

fn connect(hello: &Hello) -> Result<UnixStream, Error> {
    let mut socket = UnixStream::connect(folder::private()?.join("door"))?;
    socket.set_read_timeout(Some(PATIENCE))?;
    write_message(&mut socket, hello)?;
    loop {
        let answer: Answer = read_message(&mut socket, LONGEST)?.ok_or(Error::Lost)?;
        if let Some(error) = answer.error {
            return Err(Error::of(&error));
        }
        if answer.ok {
            socket.set_read_timeout(None)?;
            return Ok(socket);
        }
        if answer.asking {
            eprintln!("Waiting for someone to allow it there…");
        }
    }
}

fn plain(device: &str, service: &str) -> Result<(), String> {
    let hello = Hello {
        device: device.into(),
        service: service.into(),
        wait: REACH,
        ..Hello::default()
    };
    let socket = connect(&hello).map_err(|e| e.text(device))?;
    let from = socket.try_clone().map_err(|e| e.to_string())?;
    thread::spawn(move || {
        let mut to = &socket;
        let _ = io::copy(&mut io::stdin().lock(), &mut to);
        let _ = socket.shutdown(Shutdown::Write);
    });
    let mut out = io::stdout().lock();
    copy_at_once(from, &mut out).map_err(|e| e.to_string())
}

/// Stdout waits for whole lines otherwise.
fn copy_at_once(mut from: impl Read, to: &mut impl Write) -> io::Result<()> {
    let mut buffer = vec![0; 64 * 1024];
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

/// The token is in a file, as everyone can see the arguments of a program. It is only good for one time.
fn token(folder: &Path, number: &str) -> io::Result<String> {
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(io::Error::other("this isn't a number"));
    }
    let path = folder.join(format!("pipe-{number}"));
    let token = std::fs::read_to_string(&path)?;
    std::fs::remove_file(&path)?;
    Ok(token)
}

fn objects(number: &str) -> Result<(), String> {
    let folder = folder::private().map_err(|e| e.to_string())?;
    let hello = Hello {
        token: token(&folder, number).map_err(|e| e.to_string())?,
        ..Hello::default()
    };
    let socket = connect(&hello).map_err(|e| e.to_string())?;
    let _ = socket.set_write_timeout(Some(SLOW));
    let from = socket.try_clone().map_err(|e| e.to_string())?;
    let out = Arc::new(Mutex::new(io::stdout()));
    {
        let out = out.clone();
        thread::spawn(move || {
            if let Err(e) = outward(io::stdin().lock(), &socket, &out) {
                tracing::info!("the other device doesn't hear us any more: {e}");
            }
            // Whichever side ends first, the other one ends with it.
            let _ = socket.shutdown(Shutdown::Both);
        });
    }
    inward(from, &out).map_err(|e| e.to_string())
}

fn say(out: &Mutex<impl Write>, data: &[u8]) -> io::Result<()> {
    if data.is_empty() {
        return Ok(());
    }
    let mut out = out
        .lock()
        .map_err(|_| io::Error::other("a thread failed"))?;
    out.write_all(data)?;
    out.flush()
}

fn too_much(_: TooMuch) -> io::Error {
    io::Error::other("the other device sends too much")
}

fn inward(mut from: impl Read, out: &Mutex<impl Write>) -> io::Result<()> {
    let (mut reader, mut filter) = (Reader::default(), Inward::default());
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        for batch in reader.feed(&buffer[..count]).map_err(too_much)? {
            let batch = filter.take(batch).map_err(too_much)?;
            say(out, &write(&batch))?;
        }
    }
}

fn outward(
    mut from: impl Read,
    mut socket: &UnixStream,
    out: &Mutex<impl Write>,
) -> io::Result<()> {
    let (mut reader, mut filter) = (Reader::default(), Outward::default());
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let batches = reader.feed(&buffer[..count]);
        for batch in batches.map_err(|_| io::Error::other("a batch is too large"))? {
            let said = filter.take(batch);
            say(out, &write(&said.back))?;
            socket.write_all(&write(&said.on))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_used_once() {
        let folder = std::env::temp_dir().join(format!("byo-devices-pipe-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("pipe-3"), "abc").unwrap();
        assert!(token(&folder, "../pipe-3").is_err());
        assert_eq!(token(&folder, "3").unwrap(), "abc");
        assert!(token(&folder, "3").is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn both_directions() {
        let out = Mutex::new(Vec::new());
        inward(&b"\x1b_B#observe clipboard #claim view\x1b\\junk"[..], &out).unwrap();
        let said = String::from_utf8(out.into_inner().unwrap()).unwrap();
        assert!(said.contains("#observe clipboard") && !said.contains("claim"));
        assert!(!said.contains("junk"));

        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let out = Mutex::new(Vec::new());
        let batch = &b"\x1b_B!ping 1 _ +clipboard a:b secret +clipboard a:c\x1b\\"[..];
        outward(batch, &ours, &out).unwrap();
        drop(ours);
        let mut said = String::new();
        theirs.read_to_string(&mut said).unwrap();
        assert!(said.contains("+clipboard a:c") && !said.contains("secret"));
        let back = String::from_utf8(out.into_inner().unwrap()).unwrap();
        assert!(back.contains("!ack ping 1"));
    }
}
