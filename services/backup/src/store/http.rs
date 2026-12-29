//! As much of HTTP/1.1 as restic uses. Everything has a limit, and what isn't known is an error.

use std::io::{self, BufRead, Read as _};

/// The longest line, and all lines of a request together
const LINE: u64 = 8 * 1024;
const LINES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
    Post,
    Delete,
}

/// Which part of a file is wanted
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    From(u64),
    /// Both are part of it.
    Between(u64, u64),
    Last(u64),
}

impl Range {
    fn read(text: &str) -> Option<Self> {
        let (first, last) = text.trim().strip_prefix("bytes=")?.split_once('-')?;
        Some(match (first.trim(), last.trim()) {
            ("", last) => Self::Last(last.parse().ok()?),
            (first, "") => Self::From(first.parse().ok()?),
            (first, last) => Self::Between(first.parse().ok()?, last.parse().ok()?),
        })
    }

    /// Where it begins in a file of this length, and how long it is. `None` if nothing of it is there
    pub fn within(self, length: u64) -> Option<(u64, u64)> {
        let (first, end) = match self {
            Self::From(first) => (first, length),
            Self::Between(first, last) => (first, last.saturating_add(1).min(length)),
            Self::Last(count) => (length.saturating_sub(count), length),
        };
        (first < end).then(|| (first, end - first))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub path: String,
    pub query: String,
    pub length: Option<u64>,
    pub range: Option<Range>,
    /// Lists with sizes
    pub has_sizes: bool,
    /// This is the last one.
    pub is_last: bool,
    /// Nothing is sent before we say that it is fine.
    pub waits: bool,
}

#[derive(Debug)]
pub enum Trouble {
    /// With this status
    Bad(u16),
    Lost(io::Error),
}

impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Self {
        Self::Lost(e)
    }
}

/// The next line, without its end. `None` if there is nothing more
fn line(from: &mut impl BufRead) -> Result<Option<String>, Trouble> {
    let mut line = Vec::new();
    from.by_ref().take(LINE).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.pop() != Some(b'\n') {
        return Err(Trouble::Bad(431));
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    String::from_utf8(line)
        .map(Some)
        .map_err(|_| Trouble::Bad(400))
}

/// The next request, without what is in its body. `None` if the client has gone
pub fn read_request(from: &mut impl BufRead) -> Result<Option<Request>, Trouble> {
    let Some(first) = line(from)? else {
        return Ok(None);
    };
    let words: Vec<&str> = first.split(' ').collect();
    let [method, target, version] = words[..] else {
        return Err(Trouble::Bad(400));
    };
    let method = match method {
        "GET" => Method::Get,
        "HEAD" => Method::Head,
        "POST" => Method::Post,
        "DELETE" => Method::Delete,
        _ => return Err(Trouble::Bad(405)),
    };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut request = Request {
        method,
        path: path.to_owned(),
        query: query.to_owned(),
        length: None,
        range: None,
        has_sizes: false,
        is_last: version != "HTTP/1.1",
        waits: false,
    };
    for _ in 0..LINES {
        let text = line(from)?.ok_or(Trouble::Bad(400))?;
        if text.is_empty() {
            return Ok(Some(request));
        }
        let (name, value) = text.split_once(':').ok_or(Trouble::Bad(400))?;
        let value = value.trim();
        match &*name.to_ascii_lowercase() {
            "content-length" => {
                let length = value.parse().map_err(|_| Trouble::Bad(400))?;
                // Two different ones are a trick.
                if request.length.is_some_and(|l| l != length) {
                    return Err(Trouble::Bad(400));
                }
                request.length = Some(length);
            }
            // How long it is has to be known, so that there is space for it.
            "transfer-encoding" => return Err(Trouble::Bad(411)),
            "range" => {
                request.range = Some(Range::read(value).ok_or(Trouble::Bad(416))?);
            }
            "accept" => request.has_sizes |= value.contains("restic.rest.v2"),
            "connection" => request.is_last |= value.eq_ignore_ascii_case("close"),
            "expect" => request.waits = value.eq_ignore_ascii_case("100-continue"),
            _ => {}
        }
    }
    Err(Trouble::Bad(431))
}

/// The start of an answer
pub fn head(status: u16, length: u64, more: &[(&str, &str)]) -> String {
    let word = match status {
        100 => "Continue",
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        416 => "Range Not Satisfiable",
        431 => "Request Header Fields Too Large",
        507 => "Insufficient Storage",
        _ => "Internal Server Error",
    };
    let mut head = format!("HTTP/1.1 {status} {word}\r\nContent-Length: {length}\r\n");
    for (name, value) in more {
        head += &format!("{name}: {value}\r\n");
    }
    head + "\r\n"
}

/// Send one small file to a store, and get the status of the answer. This is all that we need as a client.
pub fn post(stream: impl io::Read + io::Write, path: &str, data: &[u8]) -> io::Result<u16> {
    let mut stream = io::BufReader::new(stream);
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        data.len()
    );
    stream.get_mut().write_all(head.as_bytes())?;
    stream.get_mut().write_all(data)?;
    stream.get_mut().flush()?;
    let wrong = || io::Error::from(io::ErrorKind::InvalidData);
    let first = line(&mut stream).map_err(|_| wrong())?.ok_or_else(wrong)?;
    let status = first.split(' ').nth(1).and_then(|s| s.parse().ok());
    status.ok_or_else(wrong)
}
