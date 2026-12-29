//! Answers the requests of one connection.

use std::io::{self, BufRead as _, BufReader, Read, Write};

use super::http::{Method, Range, Request, Trouble, head, read_request};
use super::names::{Kind, Place};
use super::shelf::{Begun, No, Shelf, Who};

const PART: usize = 64 * 1024;

/// How much of something that isn't wanted is still read, so that the client gets to see why
const PATIENCE: u64 = 64 << 20;

const LIST: &str = "application/vnd.x.restic.rest.v2";
const OLD_LIST: &str = "application/vnd.x.restic.rest.v1";
const BINARY: &str = "binary/octet-stream";

/// What is left to do with a connection
#[derive(PartialEq)]
enum Next {
    Request,
    Close,
}

/// Serve a device until it has gone.
pub fn serve(shelf: &Shelf, who: &Who, stream: impl Read + Write) -> io::Result<()> {
    let mut stream = BufReader::with_capacity(PART, stream);
    if let Err(no) = shelf.greet(who) {
        // It has to send something first, or it wouldn't expect an answer.
        let _ = read_request(&mut stream);
        return refuse(&mut stream, no.status(), 0);
    }
    loop {
        let request = match read_request(&mut stream) {
            Ok(Some(request)) => request,
            Ok(None) => return Ok(()),
            Err(Trouble::Bad(status)) => return refuse(&mut stream, status, PATIENCE),
            Err(Trouble::Lost(e)) => return Err(e),
        };
        let is_last = request.is_last;
        if answer(shelf, who, &request, &mut stream)? == Next::Close || is_last {
            return Ok(());
        }
    }
}

/// Say no, and listen for a while, as the answer would be lost if the connection ended at once.
fn refuse<S: Read + Write>(stream: &mut BufReader<S>, status: u16, more: u64) -> io::Result<()> {
    let head = head(status, 0, &[("Connection", "close")]);
    stream.get_mut().write_all(head.as_bytes())?;
    stream.get_mut().flush()?;
    io::copy(&mut stream.take(more), &mut io::sink())?;
    Ok(())
}

fn say<S: Read + Write>(stream: &mut BufReader<S>, status: u16) -> io::Result<Next> {
    stream
        .get_mut()
        .write_all(head(status, 0, &[]).as_bytes())?;
    stream.get_mut().flush()?;
    Ok(Next::Request)
}

fn answer<S: Read + Write>(
    shelf: &Shelf,
    who: &Who,
    request: &Request,
    stream: &mut BufReader<S>,
) -> io::Result<Next> {
    let body = request.length.unwrap_or(0);
    let place = Place::read(&request.path);
    if request.method == Method::Post {
        let Some(place) = place else {
            refuse(stream, 404, body.min(PATIENCE))?;
            return Ok(Next::Close);
        };
        // The folders are made when they are needed.
        if place == Place::Root && request.query == "create=true" && body == 0 {
            return say(stream, if who.write { 200 } else { 403 });
        }
        let Some(length) = request.length else {
            refuse(stream, 411, 0)?;
            return Ok(Next::Close);
        };
        return match store(shelf, who, &place, length, request.waits, stream)? {
            Ok(()) => say(stream, 200),
            Err((no, left)) => {
                if let No::Failed(e) = &no {
                    tracing::error!("can't store something: {e}");
                }
                refuse(stream, no.status(), left.min(PATIENCE))?;
                Ok(Next::Close)
            }
        };
    }
    if body > 0 {
        refuse(stream, 400, body.min(PATIENCE))?;
        return Ok(Next::Close);
    }
    let Some(place) = place else {
        return say(stream, 404);
    };
    if request.method == Method::Delete {
        return match shelf.delete(who, &place) {
            Ok(()) => say(stream, 200),
            Err(no) => say(stream, no.status()),
        };
    }
    if let Place::List(kind) = place {
        return list(shelf, who, kind, request, stream);
    }
    let (mut file, length) = match shelf.read(who, &place) {
        Ok(file) => file,
        Err(no) => return say(stream, no.status()),
    };
    let part = match request.range.map(|r: Range| r.within(length)) {
        None => (0, length),
        Some(Some(part)) => part,
        Some(None) => return say(stream, 416),
    };
    let last = part.0 + part.1.saturating_sub(1);
    let range = format!("bytes {}-{last}/{length}", part.0);
    let mut more = vec![("Content-Type", BINARY)];
    let status = match request.range {
        Some(_) => {
            more.push(("Content-Range", &*range));
            206
        }
        None => 200,
    };
    let to = stream.get_mut();
    to.write_all(head(status, part.1, &more).as_bytes())?;
    if request.method == Method::Get {
        io::Seek::seek(&mut file, io::SeekFrom::Start(part.0))?;
        let sent = io::copy(&mut file.take(part.1), to)?;
        if sent < part.1 {
            // The client has to notice that something is missing.
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    to.flush()?;
    Ok(Next::Request)
}

fn list<S: Read + Write>(
    shelf: &Shelf,
    who: &Who,
    kind: Kind,
    request: &Request,
    stream: &mut BufReader<S>,
) -> io::Result<Next> {
    // The names only have digits, so nothing has to be escaped.
    let lines = shelf.list(who, kind).into_iter();
    let lines = lines.map(|(name, size)| match request.has_sizes {
        true => format!("{{\"name\":\"{}\",\"size\":{size}}}", name.as_str()),
        false => format!("\"{}\"", name.as_str()),
    });
    let text = format!("[{}]", lines.collect::<Vec<_>>().join(","));
    let what = if request.has_sizes { LIST } else { OLD_LIST };
    let head = head(200, text.len() as u64, &[("Content-Type", what)]);
    let to = stream.get_mut();
    to.write_all(head.as_bytes())?;
    if request.method == Method::Get {
        to.write_all(text.as_bytes())?;
    }
    to.flush()?;
    Ok(Next::Request)
}

/// Take what is in the body. If it isn't stored, the answer has how much of it is still to come.
fn store<S: Read + Write>(
    shelf: &Shelf,
    who: &Who,
    place: &Place,
    length: u64,
    waits: bool,
    stream: &mut BufReader<S>,
) -> io::Result<Result<(), (No, u64)>> {
    let mut left = length;
    let mut upload = match shelf.begin(who, place, length) {
        Ok(Begun::Upload(upload)) => Some(upload),
        Ok(Begun::There) => None,
        // It hasn't sent anything yet if it waits.
        Err(no) => return Ok(Err((no, if waits { 0 } else { left }))),
    };
    if waits {
        stream
            .get_mut()
            .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        stream.get_mut().flush()?;
    }
    while left > 0 {
        let data = stream.fill_buf()?;
        if data.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let count = data.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let result = match &mut upload {
            Some(upload) => upload.write(&data[..count]),
            None => Ok(()),
        };
        stream.consume(count);
        left -= count as u64;
        if let Err(no) = result {
            return Ok(Err((no, left)));
        }
    }
    Ok(match upload {
        Some(upload) => upload.finish().map_err(|no| (no, 0)),
        None => Ok(()),
    })
}
