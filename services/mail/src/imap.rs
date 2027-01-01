//! Talks to an IMAP server. What it says is read by `parse.rs`.
//!
//! This is only about single commands. `sync.rs` knows what to do with them.

pub mod parse;

use byo_kit::tr;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};

pub use parse::{Code, Data, Fetched, Listed, Status};
use parse::{Response, literal_of};

use crate::net::{self, Security, Server, Stopper, Stream, Trouble};

/// How long a line can be. Lists of all numbers in a folder are the longest.
const LONGEST_LINE: u64 = 16 << 20;

/// How much one response can have. Larger mails aren't fetched.
pub const LARGEST: u64 = 80 << 20;

/// How many responses may come before the end of a command
const MOST_RESPONSES: usize = 2_000_000;

type Result<T> = std::result::Result<T, Trouble>;

/// Told how much of something large is there: so many bytes of so many
pub type Progress = Box<dyn FnMut(u64, u64) + Send>;

/// A part of a command
enum Part<'a> {
    Raw(&'a str),
    /// Something that can have anything in it
    Text(&'a str),
    /// The content of a mail
    Data(&'a [u8]),
}

pub struct Client<S: Read + Write> {
    stream: BufReader<S>,
    next: u32,
    can: Vec<String>,
    is_over: bool,
    pub progress: Option<Progress>,
}

/// What a folder is like when it is opened
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Selected {
    pub validity: u32,
    pub next: u32,
    pub count: u32,
    /// 0 if the server doesn't count changes
    pub modseq: u64,
}

fn broken(what: impl Into<String>) -> Trouble {
    Trouble::Broken(what.into())
}

/// Numbers as short as they can be: `1:3,5`
pub fn show_set(numbers: &[u32]) -> String {
    let mut sorted = numbers.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for number in sorted {
        match ranges.last_mut() {
            Some((_, last)) if *last + 1 == number => *last = number,
            _ => ranges.push((number, number)),
        }
    }
    let show = |(from, to): &(u32, u32)| match from == to {
        true => from.to_string(),
        false => format!("{from}:{to}"),
    };
    ranges.iter().map(show).collect::<Vec<_>>().join(",")
}

impl Client<Stream> {
    /// Connect, encrypt and log in.
    pub fn connect(server: &Server, name: &str, password: &str, stopper: &Stopper) -> Result<Self> {
        let mut client = Client::new(net::connect(server, stopper)?)?;
        if server.security == Security::StartTls {
            client = client.start_tls(server)?;
        }
        client.log_in(name, password)?;
        Ok(client)
    }

    fn start_tls(mut self, server: &Server) -> Result<Self> {
        if !self.can("STARTTLS")? {
            return Err(Trouble::Offline(tr!(
                "{server} doesn’t offer encryption on port {port}.",
                server = server.host,
                port = server.port
            )));
        }
        self.command(&[Part::Raw("STARTTLS")])?;
        // Whatever came with the answer wasn't encrypted, so anyone could have put it there.
        if !self.stream.buffer().is_empty() {
            return Err(broken("data arrived before encryption started"));
        }
        let Stream::Plain(stream) = self.stream.into_inner() else {
            return Err(broken("the connection is already encrypted"));
        };
        Ok(Self {
            stream: BufReader::new(net::encrypt(stream, server)?),
            // What it said before could have been anyone, too.
            can: Vec::new(),
            next: self.next,
            is_over: false,
            progress: None,
        })
    }

    pub fn set_wait(&self, wait: std::time::Duration) -> Result<()> {
        Ok(net::set_wait(self.stream.get_ref(), wait)?)
    }
}

impl<S: Read + Write> Client<S> {
    /// Wait until the server greets us.
    pub fn new(stream: S) -> Result<Self> {
        let mut client = Self {
            stream: BufReader::with_capacity(64 << 10, stream),
            next: 0,
            can: Vec::new(),
            is_over: false,
            progress: None,
        };
        match client.read()? {
            Response::Untagged(Data::Status(Status::Ok, code, _)) => {
                if let Some(Code::Capability(all)) = code {
                    client.can = all;
                }
                Ok(client)
            }
            // Someone who is logged in without having said who they are is someone else.
            Response::Untagged(Data::Status(_, _, text)) => Err(Trouble::Offline(text)),
            _ => Err(broken("no greeting was sent")),
        }
    }

    /// Whether nothing more can be said here
    pub fn is_over(&self) -> bool {
        self.is_over
    }

    fn line(&mut self, out: &mut Vec<u8>) -> Result<()> {
        let start = out.len();
        let mut limited = (&mut self.stream).take(LONGEST_LINE);
        let count = limited.read_until(b'\n', out)? as u64;
        if count < LONGEST_LINE && !out.ends_with(b"\n") {
            return Err(io::Error::from(ErrorKind::UnexpectedEof).into());
        }
        if !out[start..].ends_with(b"\r\n") {
            return Err(broken("a line doesn’t end"));
        }
        Ok(())
    }

    fn read_whole(&mut self) -> Result<Response> {
        let mut data = Vec::new();
        let mut is_first = true;
        loop {
            let start = data.len();
            self.line(&mut data)?;
            let end = data.len() - 2;
            let Some(length) = literal_of(&data[start..end], is_first) else {
                data.truncate(end);
                break;
            };
            is_first = false;
            if data.len() as u64 + length > LARGEST {
                return Err(broken("a response is too large"));
            }
            self.literal(&mut data, length)?;
        }
        parse::response(&data).map_err(|e| broken(e.0))
    }

    fn literal(&mut self, data: &mut Vec<u8>, length: u64) -> Result<()> {
        let mut left = length;
        while left > 0 {
            let part = left.min(64 << 10);
            let count = (&mut self.stream).take(part).read_to_end(data)? as u64;
            if count < part {
                return Err(io::Error::from(ErrorKind::UnexpectedEof).into());
            }
            left -= part;
            if let Some(progress) = &mut self.progress {
                progress(length - left, length);
            }
        }
        Ok(())
    }

    fn read(&mut self) -> Result<Response> {
        let result = self.read_whole();
        self.is_over |= result.is_err();
        result
    }

    fn write(&mut self, data: &[u8]) -> Result<()> {
        let stream = self.stream.get_mut();
        let result = stream.write_all(data).and_then(|()| stream.flush());
        self.is_over |= result.is_err();
        Ok(result?)
    }

    /// Send a command and return what it is called. `on` gets what comes in between.
    fn send(&mut self, parts: &[Part], on: &mut dyn FnMut(Data) -> Result<()>) -> Result<String> {
        self.next += 1;
        let tag = format!("b{}", self.next);
        let mut line = tag.clone().into_bytes();
        for part in parts {
            line.push(b' ');
            let literal = match part {
                Part::Raw(text) => {
                    line.extend(text.bytes());
                    continue;
                }
                Part::Text(text) => {
                    let is_plain = |b: u8| matches!(b, b' '..=b'~');
                    if text.bytes().all(is_plain) && text.len() < 1000 {
                        let text = text.replace('\\', "\\\\").replace('"', "\\\"");
                        line.extend(format!("\"{text}\"").bytes());
                        continue;
                    }
                    text.as_bytes()
                }
                Part::Data(data) => *data,
            };
            line.extend(format!("{{{}}}\r\n", literal.len()).bytes());
            self.write(&line)?;
            line.clear();
            self.wait_for_go(&tag, on)?;
            self.write(literal)?;
        }
        line.extend(b"\r\n");
        self.write(&line)?;
        Ok(tag)
    }

    fn wait_for_go(&mut self, tag: &str, on: &mut dyn FnMut(Data) -> Result<()>) -> Result<String> {
        loop {
            match self.read()? {
                Response::Continue(text) => return Ok(text),
                Response::Untagged(data) => self.take(data, on)?,
                Response::Tagged {
                    tag: found, text, ..
                } if found == tag => return Err(Trouble::Refused(text)),
                Response::Tagged { .. } => return Err(self.confused()),
            }
        }
    }

    fn confused(&mut self) -> Trouble {
        self.is_over = true;
        broken("the response doesn’t match the request")
    }

    /// Something that wasn't the answer itself
    fn take(&mut self, data: Data, on: &mut dyn FnMut(Data) -> Result<()>) -> Result<()> {
        match data {
            Data::Capability(all) => self.can = all,
            Data::Status(Status::Bye, _, text) => {
                self.is_over = true;
                return Err(Trouble::Offline(match text.is_empty() {
                    true => tr!("The server closed the connection.").into(),
                    false => text,
                }));
            }
            data => on(data)?,
        }
        Ok(())
    }

    fn finish(
        &mut self,
        tag: &str,
        on: &mut dyn FnMut(Data) -> Result<()>,
    ) -> Result<Option<Code>> {
        for _ in 0..MOST_RESPONSES {
            match self.read()? {
                Response::Untagged(data) => self.take(data, on)?,
                Response::Tagged {
                    tag: found,
                    status,
                    code,
                    text,
                } if found == tag => {
                    return match status {
                        Status::Ok => {
                            if let Some(Code::Capability(all)) = &code {
                                self.can.clone_from(all);
                            }
                            Ok(code)
                        }
                        _ => Err(Trouble::Refused(text)),
                    };
                }
                Response::Continue(_) | Response::Tagged { .. } => return Err(self.confused()),
            }
        }
        Err(self.confused())
    }

    fn run(
        &mut self,
        parts: &[Part],
        mut on: impl FnMut(Data) -> Result<()>,
    ) -> Result<Option<Code>> {
        let tag = self.send(parts, &mut on)?;
        self.finish(&tag, &mut on)
    }

    fn command(&mut self, parts: &[Part]) -> Result<Option<Code>> {
        self.run(parts, |_| Ok(()))
    }

    /// Whether the server can do something
    pub fn can(&mut self, what: &str) -> Result<bool> {
        if self.can.is_empty() {
            self.command(&[Part::Raw("CAPABILITY")])?;
        }
        Ok(self.can.iter().any(|c| c == what))
    }

    pub fn log_in(&mut self, name: &str, password: &str) -> Result<()> {
        let is_plain = self.can("AUTH=PLAIN")?;
        let result = if is_plain {
            self.log_in_plain(name, password)
        } else if self.can("LOGINDISABLED")? {
            Err(Trouble::Login(
                tr!("it doesn’t allow sign-in with a password").into(),
            ))
        } else {
            let parts = [Part::Raw("LOGIN"), Part::Text(name), Part::Text(password)];
            self.command(&parts).map(|_| ())
        };
        // It may be able to do more now, and doesn't always say so.
        let old = std::mem::take(&mut self.can);
        match result {
            Err(Trouble::Refused(why)) => Err(Trouble::Login(why)),
            Err(other) => Err(other),
            Ok(()) => {
                if self.command(&[Part::Raw("CAPABILITY")]).is_err() {
                    self.can = old;
                }
                Ok(())
            }
        }
    }

    fn log_in_plain(&mut self, name: &str, password: &str) -> Result<()> {
        use zeroize::Zeroizing;
        let both = Zeroizing::new(format!("\0{name}\0{password}"));
        let both = Zeroizing::new(byo_kit::out::base64(both.as_bytes()));
        let mut nothing = |_: Data| -> Result<()> { Ok(()) };
        let tag = self.send(&[Part::Raw("AUTHENTICATE PLAIN")], &mut nothing)?;
        self.wait_for_go(&tag, &mut nothing)?;
        self.write(Zeroizing::new(format!("{}\r\n", *both)).as_bytes())?;
        self.finish(&tag, &mut nothing).map(|_| ())
    }

    /// All folders, and what they are for if the server knows it
    pub fn folders(&mut self) -> Result<Vec<Listed>> {
        let mut all = Vec::new();
        let command = match self.can("SPECIAL-USE")? && self.can("LIST-EXTENDED")? {
            true => "LIST \"\" \"*\" RETURN (SPECIAL-USE)",
            false => "LIST \"\" \"*\"",
        };
        self.run(&[Part::Raw(command)], |data| {
            if let Data::List(folder) = data {
                all.push(folder);
            }
            Ok(())
        })?;
        Ok(all)
    }

    /// Ask it to count changes, and to say what is gone, if it can.
    pub fn enable_resync(&mut self) -> Result<bool> {
        if !self.can("QRESYNC")? {
            return Ok(false);
        }
        match self.command(&[Part::Raw("ENABLE QRESYNC")]) {
            Ok(_) => Ok(true),
            Err(Trouble::Refused(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Open a folder. Without `writes`, nothing in it can be changed.
    pub fn select(&mut self, name: &str, writes: bool) -> Result<Selected> {
        let counts = self.can("CONDSTORE")? || self.can("QRESYNC")?;
        let mut found = Selected::default();
        let mut parts = vec![
            Part::Raw(if writes { "SELECT" } else { "EXAMINE" }),
            Part::Text(name),
        ];
        parts.extend(counts.then_some(Part::Raw("(CONDSTORE)")));
        self.run(&parts, |data| {
            match data {
                Data::Exists(count) => found.count = count,
                Data::Status(_, Some(Code::UidValidity(n)), _) => found.validity = n,
                Data::Status(_, Some(Code::UidNext(n)), _) => found.next = n,
                Data::Status(_, Some(Code::HighestModSeq(n)), _) => found.modseq = n,
                _ => {}
            }
            Ok(())
        })?;
        match found.validity {
            0 => Err(broken("a folder has no UIDVALIDITY")),
            _ => Ok(found),
        }
    }

    /// The numbers of all messages in the folder that is open, or of those with a text in them
    pub fn search(&mut self, text: Option<&str>) -> Result<Vec<u32>> {
        let parts = match text {
            None => vec![Part::Raw("UID SEARCH ALL")],
            Some(text) if text.is_ascii() => vec![Part::Raw("UID SEARCH TEXT"), Part::Text(text)],
            Some(text) => vec![Part::Raw("UID SEARCH CHARSET UTF-8 TEXT"), Part::Text(text)],
        };
        let mut all = Vec::new();
        self.run(&parts, |data| {
            if let Data::Search(found) = data {
                all.extend(found);
            }
            Ok(())
        })?;
        Ok(all)
    }

    /// Get something about messages. `on` also gets what the server says by itself in between.
    pub fn fetch(
        &mut self,
        set: &str,
        what: &str,
        on: impl FnMut(Data) -> Result<()>,
    ) -> Result<()> {
        let command = format!("UID FETCH {set} {what}");
        self.run(&[Part::Raw(&command)], on).map(|_| ())
    }

    /// One whole message, or nothing if it is gone
    pub fn message(&mut self, uid: u32) -> Result<Option<Vec<u8>>> {
        let mut found = None;
        self.fetch(&uid.to_string(), "(UID BODY.PEEK[])", |data| {
            if let Data::Fetch(Fetched {
                uid: Some(number),
                body: Some(body),
                ..
            }) = data
                && number == uid
            {
                found = Some(body);
            }
            Ok(())
        })?;
        Ok(found)
    }

    pub fn store(&mut self, uids: &[u32], flag: &str, is_on: bool) -> Result<()> {
        let sign = if is_on { '+' } else { '-' };
        for some in uids.chunks(500) {
            let set = show_set(some);
            let command = format!("UID STORE {set} {sign}FLAGS.SILENT ({flag})");
            self.command(&[Part::Raw(&command)])?;
        }
        Ok(())
    }

    /// Move messages from the folder that is open. Returns the new numbers of those that the server tells.
    pub fn move_to(&mut self, uids: &[u32], folder: &str) -> Result<Vec<(u32, u32)>> {
        let mut moved = Vec::new();
        let can_move = self.can("MOVE")?;
        for some in uids.chunks(500) {
            let set = show_set(some);
            let command = match can_move {
                true => format!("UID MOVE {set}"),
                false => format!("UID COPY {set}"),
            };
            let mut code = None;
            let last = self.run(&[Part::Raw(&command), Part::Text(folder)], |data| {
                // With MOVE, it comes before the end.
                if let Data::Status(_, Some(new @ Code::CopyUid(..)), _) = data {
                    code = Some(new);
                }
                Ok(())
            })?;
            let last = last.filter(|c| matches!(c, Code::CopyUid(..)));
            if let Some(Code::CopyUid(_, from, to)) = last.or(code)
                && from.len() == to.len()
            {
                moved.extend(from.into_iter().zip(to));
            }
            if !can_move {
                self.delete(some)?;
            }
        }
        Ok(moved)
    }

    /// Delete messages for good.
    pub fn delete(&mut self, uids: &[u32]) -> Result<()> {
        self.store(uids, "\\Deleted", true)?;
        if self.can("UIDPLUS")? {
            for some in uids.chunks(500) {
                self.command(&[Part::Raw(&format!("UID EXPUNGE {}", show_set(some)))])?;
            }
            return Ok(());
        }
        // This is for all that are marked, also by other programs, but there is no other way.
        self.command(&[Part::Raw("EXPUNGE")]).map(|_| ())
    }

    /// Put a mail into a folder. Returns its number if the server tells.
    pub fn append(&mut self, folder: &str, flags: &str, data: &[u8]) -> Result<Option<u32>> {
        let flags = format!("({flags})");
        let parts = [
            Part::Raw("APPEND"),
            Part::Text(folder),
            Part::Raw(&flags),
            Part::Data(data),
        ];
        Ok(match self.command(&parts)? {
            Some(Code::AppendUid(_, uid)) => Some(uid),
            _ => None,
        })
    }

    pub fn create(&mut self, folder: &str) -> Result<()> {
        self.command(&[Part::Raw("CREATE"), Part::Text(folder)])?;
        // Others only show those.
        match self.command(&[Part::Raw("SUBSCRIBE"), Part::Text(folder)]) {
            Err(Trouble::Refused(_)) | Ok(_) => Ok(()),
            Err(e) => Err(e),
        }
    }

    pub fn noop(&mut self) -> Result<()> {
        self.command(&[Part::Raw("NOOP")]).map(|_| ())
    }

    /// Wait until something happens in the folder that is open. Returns whether something has, and
    /// otherwise nobody has said anything for as long as we wait.
    pub fn idle(&mut self) -> Result<bool> {
        let mut has_changed = false;
        let mut on = |data: Data| -> Result<()> {
            has_changed |= matches!(
                data,
                Data::Exists(_) | Data::Expunge(_) | Data::Fetch(_) | Data::Vanished(_)
            );
            Ok(())
        };
        let tag = self.send(&[Part::Raw("IDLE")], &mut on)?;
        self.wait_for_go(&tag, &mut on)?;
        // Not all of a response may be there when the time is over, so only look whether something is.
        match self.stream.fill_buf() {
            Ok([]) => return Err(io::Error::from(ErrorKind::UnexpectedEof).into()),
            Ok(_) => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.into()),
        }
        self.write(b"DONE\r\n")?;
        self.finish(&tag, &mut on)?;
        Ok(has_changed)
    }

    pub fn log_out(&mut self) {
        // Nobody cares how that goes.
        let _ = self.write(b"bye LOGOUT\r\n");
    }
}

#[cfg(test)]
#[path = "imap_tests.rs"]
mod tests;
