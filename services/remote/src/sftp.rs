//! Files of another computer, over the subsystem `sftp` that every SSH server has. This is version 3 of the protocol, which
//! OpenSSH speaks: draft-ietf-secsh-filexfer-02.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use crate::window::{PART, Window};
use byo_kit::tr;

const INIT: u8 = 1;
const VERSION: u8 = 2;
const OPEN: u8 = 3;
const CLOSE: u8 = 4;
const READ: u8 = 5;
const WRITE: u8 = 6;
const LSTAT: u8 = 7;
const OPENDIR: u8 = 11;
const READDIR: u8 = 12;
const REMOVE: u8 = 13;
const MKDIR: u8 = 14;
const RMDIR: u8 = 15;
const REALPATH: u8 = 16;
const STAT: u8 = 17;
const RENAME: u8 = 18;
const STATUS: u8 = 101;
const HANDLE: u8 = 102;
const DATA: u8 = 103;
const NAME: u8 = 104;
const ATTRS: u8 = 105;

const FOR_READING: u32 = 1;
/// Write to a new file, and not to one that is there.
const FOR_NEW: u32 = 2 | 8 | 32;

/// No answer is longer than that. If one is, something else is talking, such as a script of the shell there.
const LONGEST: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    Gone,
    Denied,
    Exists,
    Unsupported,
    /// The connection is lost.
    Offline,
    Cancelled,
    /// What the other computer says
    Failed(String),
    /// Something with a file of this one
    Local(io::ErrorKind),
}

pub type Result<T = ()> = std::result::Result<T, Trouble>;

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::Local(error.kind())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Link,
    /// Devices, pipes and so on
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Facts {
    pub kind: Kind,
    pub size: Option<u64>,
    /// When it was changed, in seconds since 1970
    pub time: Option<u64>,
}

struct Packet {
    kind: u8,
    data: Vec<u8>,
}

/// Reads the fields of an answer.
struct Fields<'a>(&'a [u8]);

fn odd() -> Trouble {
    Trouble::Failed(tr!("The other computer sent an unexpected answer").into())
}

impl<'a> Fields<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (first, rest) = self.0.split_at_checked(count).ok_or_else(odd)?;
        self.0 = rest;
        Ok(first)
    }

    fn u32(&mut self) -> Result<u32> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok((u64::from(self.u32()?) << 32) | u64::from(self.u32()?))
    }

    fn text(&mut self) -> Result<&'a [u8]> {
        let length = self.u32()?;
        self.take(length as usize)
    }

    fn facts(&mut self) -> Result<Facts> {
        let flags = self.u32()?;
        let size = (flags & 1 != 0).then(|| self.u64()).transpose()?;
        if flags & 2 != 0 {
            self.take(8)?;
        }
        let mode = (flags & 4 != 0).then(|| self.u32()).transpose()?;
        let times =
            (flags & 8 != 0).then(|| -> Result<(u32, u32)> { Ok((self.u32()?, self.u32()?)) });
        let times = times.transpose()?;
        if flags & 0x8000_0000 != 0 {
            for _ in 0..self.u32()?.saturating_mul(2) {
                self.text()?;
            }
        }
        let kind = match mode.map(|m| m & 0o170_000) {
            Some(0o040_000) => Kind::Folder,
            Some(0o120_000) => Kind::Link,
            Some(0o100_000) | None => Kind::File,
            Some(_) => Kind::Other,
        };
        Ok(Facts {
            kind,
            size: size.filter(|_| kind == Kind::File),
            time: times.map(|(_, changed)| u64::from(changed)),
        })
    }
}

fn put(body: &mut Vec<u8>, text: &[u8]) {
    body.extend((text.len() as u32).to_be_bytes());
    body.extend(text);
}

fn with_text(text: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(text.len() + 24);
    put(&mut body, text);
    body
}

#[derive(Default)]
struct Waiting {
    next: u32,
    all: HashMap<u32, Sender<Packet>>,
    is_over: bool,
}

/// One connection, which several threads can use at once
pub struct Sftp {
    out: Mutex<Box<dyn Write + Send>>,
    waiting: Arc<Mutex<Waiting>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("nobody panics with it")
}

fn read_packet(from: &mut impl Read) -> io::Result<Packet> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length) as usize;
    if length == 0 || length > LONGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; length];
    from.read_exact(&mut data)?;
    let kind = data.remove(0);
    Ok(Packet { kind, data })
}

fn write_packet(out: &mut dyn Write, kind: u8, parts: [&[u8]; 2]) -> io::Result<()> {
    let length = 1 + parts[0].len() + parts[1].len();
    let mut packet = Vec::with_capacity(length + 4);
    packet.extend((length as u32).to_be_bytes());
    packet.push(kind);
    parts.iter().for_each(|p| packet.extend(*p));
    out.write_all(&packet)?;
    out.flush()
}

impl Sftp {
    /// Agree on a version, and begin to listen in a thread.
    pub fn start(
        mut from: impl Read + Send + 'static,
        mut to: impl Write + Send + 'static,
    ) -> io::Result<Self> {
        write_packet(&mut to, INIT, [&3u32.to_be_bytes(), &[]])?;
        if read_packet(&mut from)?.kind != VERSION {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let waiting = Arc::new(Mutex::new(Waiting::default()));
        let known = waiting.clone();
        std::thread::spawn(move || {
            while let Ok(mut packet) = read_packet(&mut from) {
                let Some(id) = packet.data.first_chunk::<4>().copied() else {
                    break;
                };
                packet.data.drain(..4);
                let asked = lock(&known).all.remove(&u32::from_be_bytes(id));
                if let Some(asked) = asked {
                    let _ = asked.send(packet);
                }
            }
            // Whoever waits hears that nothing comes any more.
            let mut known = lock(&known);
            known.is_over = true;
            known.all.clear();
        });
        Ok(Self {
            out: Mutex::new(Box::new(to)),
            waiting,
        })
    }

    pub fn is_over(&self) -> bool {
        lock(&self.waiting).is_over
    }

    fn ask(&self, kind: u8, body: &[u8]) -> Result<Receiver<Packet>> {
        let (sender, answer) = channel();
        let id = {
            let mut waiting = lock(&self.waiting);
            if waiting.is_over {
                return Err(Trouble::Offline);
            }
            waiting.next = waiting.next.wrapping_add(1);
            let id = waiting.next;
            waiting.all.insert(id, sender);
            id
        };
        let sent = write_packet(&mut **lock(&self.out), kind, [&id.to_be_bytes(), body]);
        sent.map_err(|_| Trouble::Offline)?;
        Ok(answer)
    }

    fn call(&self, kind: u8, body: &[u8]) -> Result<Packet> {
        self.ask(kind, body)?.recv().map_err(|_| Trouble::Offline)
    }

    // -- Single things ----------------------------------------------------------------

    /// The full path of something, such as `.` for the home folder
    pub fn real_path(&self, path: &str) -> Result<String> {
        let names = names(&self.call(REALPATH, &with_text(path.as_bytes()))?)?;
        let (name, _) = names.unwrap_or_default().pop().ok_or_else(odd)?;
        Ok(name)
    }

    /// Of the thing itself, or with `follow` of what a link leads to
    pub fn facts(&self, path: &str, follow: bool) -> Result<Facts> {
        let kind = if follow { STAT } else { LSTAT };
        facts_of(&self.call(kind, &with_text(path.as_bytes()))?)
    }

    /// What many links lead to. They are asked for together, as each answer can take a while.
    pub fn follow_all(&self, paths: &[String]) -> Vec<Result<Facts>> {
        let asked = paths
            .iter()
            .map(|p| self.ask(STAT, &with_text(p.as_bytes())));
        let asked: Vec<_> = asked.collect();
        let answers = asked.into_iter().map(|answer| {
            let answer = answer?.recv().map_err(|_| Trouble::Offline)?;
            facts_of(&answer)
        });
        answers.collect()
    }

    pub fn make_folder(&self, path: &str) -> Result {
        let mut body = with_text(path.as_bytes());
        body.extend(0u32.to_be_bytes());
        done(&self.call(MKDIR, &body)?)
    }

    pub fn remove_file(&self, path: &str) -> Result {
        done(&self.call(REMOVE, &with_text(path.as_bytes()))?)
    }

    pub fn remove_folder(&self, path: &str) -> Result {
        done(&self.call(RMDIR, &with_text(path.as_bytes()))?)
    }

    /// It never takes the place of something else.
    pub fn rename(&self, from: &str, to: &str) -> Result {
        if self.facts(to, false).is_ok() {
            return Err(Trouble::Exists);
        }
        let mut body = with_text(from.as_bytes());
        put(&mut body, to.as_bytes());
        done(&self.call(RENAME, &body)?)
    }

    /// What is in a folder, without itself and the one that it is in. The names can be anything.
    pub fn list(&self, path: &str) -> Result<Vec<(String, Facts)>> {
        let handle = self.handle(OPENDIR, &with_text(path.as_bytes()))?;
        let mut all = Vec::new();
        let result = loop {
            let answer = self.call(READDIR, &with_text(&handle));
            match answer.and_then(|a| names(&a)) {
                Ok(Some(some)) => all.extend(some),
                Ok(None) => break Ok(()),
                Err(e) => break Err(e),
            }
        };
        self.close(&handle);
        all.retain(|(name, _)| name != "." && name != "..");
        result.map(|()| all)
    }

    // -- Whole files -------------------------------------------------------------------

    fn handle(&self, kind: u8, body: &[u8]) -> Result<Vec<u8>> {
        let answer = self.call(kind, body)?;
        match answer.kind {
            HANDLE => Ok(Fields(&answer.data).text()?.to_vec()),
            _ => Err(refused(&answer)),
        }
    }

    fn open(&self, path: &str, how: u32) -> Result<Vec<u8>> {
        let mut body = with_text(path.as_bytes());
        body.extend(how.to_be_bytes());
        body.extend(0u32.to_be_bytes());
        self.handle(OPEN, &body)
    }

    fn close(&self, handle: &[u8]) {
        // It is only about what the other side has to keep.
        let _ = self.ask(CLOSE, &with_text(handle));
    }

    /// Copy a file of the other computer to `to`. `tell` hears of each part, and says whether to go on.
    pub fn read(
        &self,
        path: &str,
        to: &mut dyn Write,
        tell: &mut dyn FnMut(u64) -> bool,
    ) -> Result {
        let handle = self.open(path, FOR_READING)?;
        let result = self.read_open(&handle, to, tell);
        self.close(&handle);
        result
    }

    fn ask_part(&self, handle: &[u8], at: u64, count: usize) -> Result<Receiver<Packet>> {
        let mut body = with_text(handle);
        body.extend(at.to_be_bytes());
        body.extend((count as u32).to_be_bytes());
        self.ask(READ, &body)
    }

    fn read_open(
        &self,
        handle: &[u8],
        to: &mut dyn Write,
        tell: &mut dyn FnMut(u64) -> bool,
    ) -> Result {
        let mut parts = std::collections::VecDeque::new();
        let (mut next, mut window, start) = (0, Window::default(), Instant::now());
        loop {
            // Asking for more before the first part is there is what makes it fast. Most files are small, though.
            while parts.len() < window.size() {
                parts.push_back((next, self.ask_part(handle, next, PART)?));
                next += PART as u64;
            }
            let Some((at, answer)) = parts.pop_front() else {
                return Ok(());
            };
            let mut answer: Receiver<Packet> = answer;
            let mut done = 0;
            // The other side can also give less than what was asked for.
            while done < PART {
                let packet = answer.recv().map_err(|_| Trouble::Offline)?;
                if is_end(&packet) {
                    return Ok(());
                }
                if packet.kind != DATA {
                    return Err(refused(&packet));
                }
                let data = Fields(&packet.data).text()?;
                if data.is_empty() || data.len() > PART - done {
                    return Err(odd());
                }
                to.write_all(data)?;
                done += data.len();
                if !tell(data.len() as u64) {
                    return Err(Trouble::Cancelled);
                }
                if done < PART {
                    answer = self.ask_part(handle, at + done as u64, PART - done)?;
                }
            }
            window.answered(start.elapsed());
        }
    }

    /// Copy `from` to a new file of the other computer. Nothing stays there if that doesn't work.
    pub fn write(
        &self,
        from: &mut dyn Read,
        path: &str,
        tell: &mut dyn FnMut(u64) -> bool,
    ) -> Result {
        if self.facts(path, false).is_ok() {
            return Err(Trouble::Exists);
        }
        let handle = self.open(path, FOR_NEW)?;
        let result = self.write_open(from, &handle, tell);
        // Some disks only say now that they are full.
        let closed = self.call(CLOSE, &with_text(&handle));
        let result = result.and(closed.and_then(|a| done(&a)));
        if result.is_err() {
            let _ = self.remove_file(path);
        }
        result
    }

    fn write_open(
        &self,
        from: &mut dyn Read,
        handle: &[u8],
        tell: &mut dyn FnMut(u64) -> bool,
    ) -> Result {
        let mut parts: std::collections::VecDeque<Receiver<Packet>> = Default::default();
        let (mut window, start) = (Window::default(), Instant::now());
        let mut at = 0u64;
        let mut buffer = vec![0; PART];
        loop {
            let count = match from.read(&mut buffer) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                result => result?,
            };
            if count > 0 {
                let mut body = with_text(handle);
                body.extend(at.to_be_bytes());
                put(&mut body, &buffer[..count]);
                parts.push_back(self.ask(WRITE, &body)?);
                at += count as u64;
                if !tell(count as u64) {
                    return Err(Trouble::Cancelled);
                }
            }
            while parts.len() >= window.size() || (count == 0 && !parts.is_empty()) {
                let answer = parts.pop_front().and_then(|p| p.recv().ok());
                done(&answer.ok_or(Trouble::Offline)?)?;
                window.answered(start.elapsed());
            }
            if count == 0 {
                return Ok(());
            }
        }
    }
}

fn is_end(packet: &Packet) -> bool {
    packet.kind == STATUS && Fields(&packet.data).u32() == Ok(1)
}

/// The names in an answer, or `None` after the last ones
fn names(packet: &Packet) -> Result<Option<Vec<(String, Facts)>>> {
    if is_end(packet) {
        return Ok(None);
    }
    if packet.kind != NAME {
        return Err(refused(packet));
    }
    let mut fields = Fields(&packet.data);
    let count = fields.u32()?;
    let mut all = Vec::new();
    for _ in 0..count {
        let name = String::from_utf8_lossy(fields.text()?).into_owned();
        // As `ls -l` would write it
        fields.text()?;
        all.push((name, fields.facts()?));
    }
    Ok(Some(all))
}

/// What an answer says that isn't what one has asked for
fn refused(packet: &Packet) -> Trouble {
    if packet.kind != STATUS {
        return odd();
    }
    let mut fields = Fields(&packet.data);
    let code = fields.u32().unwrap_or(4);
    match code {
        2 => Trouble::Gone,
        3 => Trouble::Denied,
        6 | 7 => Trouble::Offline,
        8 => Trouble::Unsupported,
        _ => {
            let text = fields.text().unwrap_or_default();
            Trouble::Failed(String::from_utf8_lossy(text).into_owned())
        }
    }
}

fn facts_of(answer: &Packet) -> Result<Facts> {
    match answer.kind {
        ATTRS => Fields(&answer.data).facts(),
        _ => Err(refused(answer)),
    }
}

fn done(packet: &Packet) -> Result {
    match packet.kind == STATUS && Fields(&packet.data).u32() == Ok(0) {
        true => Ok(()),
        false => Err(refused(packet)),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::os::unix::net::UnixStream;

    /// Files by their paths. Folders are `None`.
    pub type Files = Arc<Mutex<BTreeMap<String, Option<Vec<u8>>>>>;

    fn attrs(of: Option<&[u8]>) -> Vec<u8> {
        let mut out = 0xdu32.to_be_bytes().to_vec();
        out.extend((of.map_or(4096, <[u8]>::len) as u64).to_be_bytes());
        let mode: u32 = if of.is_some() { 0o100_644 } else { 0o040_755 };
        out.extend(mode.to_be_bytes());
        out.extend(5u32.to_be_bytes());
        out.extend(7u32.to_be_bytes());
        out
    }

    fn status(code: u32) -> (u8, Vec<u8>) {
        let mut body = code.to_be_bytes().to_vec();
        put(&mut body, b"no reason");
        put(&mut body, b"");
        (STATUS, body)
    }

    fn name(name: &str, of: Option<&[u8]>) -> Vec<u8> {
        let mut out = with_text(name.as_bytes());
        put(&mut out, b"-rw-r--r--");
        out.extend(attrs(of));
        out
    }

    /// A server that knows as much of the protocol as we need, and gives at most `most` bytes at once
    pub fn server(files: Files, most: usize) -> Sftp {
        let (ours, theirs) = UnixStream::pair().unwrap();
        std::thread::spawn(move || {
            let mut from = theirs.try_clone().unwrap();
            let mut to = theirs;
            assert_eq!(read_packet(&mut from).unwrap().kind, INIT);
            write_packet(&mut to, VERSION, [&3u32.to_be_bytes(), &[]]).unwrap();
            let mut listed: Vec<Vec<u8>> = Vec::new();
            while let Ok(packet) = read_packet(&mut from) {
                let mut fields = Fields(&packet.data);
                let id = fields.u32().unwrap().to_be_bytes();
                let path = String::from_utf8(fields.text().unwrap().to_vec()).unwrap();
                let mut files = files.lock().unwrap();
                let found = files.get(&path).cloned();
                let (kind, body) = match (packet.kind, found) {
                    (REALPATH, _) => {
                        let mut body = 1u32.to_be_bytes().to_vec();
                        body.extend(name("/home/ana", None));
                        (NAME, body)
                    }
                    (STAT | LSTAT, Some(file)) => (ATTRS, attrs(file.as_deref())),
                    (OPENDIR, Some(None)) => {
                        listed.clear();
                        listed.push(name(".", None));
                        let start = format!("{}/", path.trim_end_matches('/'));
                        for (other, file) in files.iter() {
                            if let Some(rest) = other.strip_prefix(&start)
                                && !rest.is_empty()
                                && !rest.contains('/')
                            {
                                listed.push(name(rest, file.as_deref()));
                            }
                        }
                        (HANDLE, with_text(path.as_bytes()))
                    }
                    (READDIR, _) if listed.is_empty() => status(1),
                    (READDIR, _) => {
                        let mut body = 1u32.to_be_bytes().to_vec();
                        body.extend(listed.remove(0));
                        (NAME, body)
                    }
                    (OPEN, found) => match (fields.u32().unwrap(), found) {
                        (FOR_READING, Some(Some(_))) => (HANDLE, with_text(path.as_bytes())),
                        (FOR_NEW, None) => {
                            files.insert(path.clone(), Some(Vec::new()));
                            (HANDLE, with_text(path.as_bytes()))
                        }
                        (FOR_NEW, _) => status(4),
                        _ => status(2),
                    },
                    (READ, Some(Some(file))) => {
                        let at = fields.u64().unwrap() as usize;
                        let count = (fields.u32().unwrap() as usize).min(most);
                        match file.get(at..).filter(|rest| !rest.is_empty()) {
                            Some(rest) => (DATA, with_text(&rest[..rest.len().min(count)])),
                            None => status(1),
                        }
                    }
                    (WRITE, Some(Some(mut file))) => {
                        let at = fields.u64().unwrap() as usize;
                        assert_eq!(at, file.len());
                        file.extend(fields.text().unwrap());
                        files.insert(path, Some(file));
                        status(0)
                    }
                    (MKDIR, None) => {
                        files.insert(path, None);
                        status(0)
                    }
                    (REMOVE, Some(Some(_))) | (RMDIR, Some(None)) => {
                        files.remove(&path);
                        status(0)
                    }
                    (RENAME, Some(file)) => {
                        let to = String::from_utf8(fields.text().unwrap().to_vec()).unwrap();
                        files.remove(&path);
                        files.insert(to, file);
                        status(0)
                    }
                    (CLOSE, _) => status(0),
                    (_, None) => status(2),
                    _ => status(3),
                };
                write_packet(&mut to, kind, [&id, &body]).unwrap();
            }
        });
        Sftp::start(ours.try_clone().unwrap(), ours).unwrap()
    }

    pub fn files(all: &[(&str, Option<&[u8]>)]) -> Files {
        let all = all.iter();
        let all = all.map(|(path, data)| ((*path).to_owned(), data.map(<[u8]>::to_vec)));
        Arc::new(Mutex::new(all.collect()))
    }

    #[test]
    fn folders_and_names() {
        let files = files(&[("/a", None), ("/a/b", None), ("/a/c.txt", Some(b"abc"))]);
        let sftp = server(files, PART);
        assert_eq!(sftp.real_path(".").unwrap(), "/home/ana");
        let all = sftp.list("/a").unwrap();
        let names: Vec<_> = all.iter().map(|(n, f)| (&**n, f.kind, f.size)).collect();
        assert_eq!(
            names,
            [("b", Kind::Folder, None), ("c.txt", Kind::File, Some(3))]
        );
        assert_eq!(all[1].1.time, Some(7));
        assert_eq!(sftp.list("/x"), Err(Trouble::Gone));
        assert_eq!(sftp.list("/a/c.txt"), Err(Trouble::Denied));
        assert_eq!(sftp.rename("/a/c.txt", "/a/b"), Err(Trouble::Exists));
        sftp.rename("/a/c.txt", "/a/d.txt").unwrap();
        sftp.make_folder("/a/e").unwrap();
        sftp.remove_folder("/a/b").unwrap();
        let names = sftp.list("/a").unwrap().into_iter().map(|(n, _)| n);
        assert_eq!(names.collect::<Vec<_>>(), ["d.txt", "e"]);
    }

    #[test]
    fn whole_files() {
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        for most in [PART, 1000] {
            let all = files(&[("/a", Some(&data)), ("/empty", Some(b""))]);
            let sftp = server(all.clone(), most);
            let mut copy = Vec::new();
            let mut count = 0;
            let mut tell = |n| {
                count += n;
                true
            };
            sftp.read("/a", &mut copy, &mut tell).unwrap();
            assert!(copy == data && count == 300_000);
            copy.clear();
            sftp.read("/empty", &mut copy, &mut |_| true).unwrap();
            assert!(copy.is_empty());
            sftp.write(&mut &data[..], "/b", &mut |_| true).unwrap();
            assert!(all.lock().unwrap()["/b"].as_ref() == Some(&data));
            let again = sftp.write(&mut &data[..], "/b", &mut |_| true);
            assert_eq!(again, Err(Trouble::Exists));
            let stopped = sftp.write(&mut &data[..], "/c", &mut |_| false);
            assert_eq!(stopped, Err(Trouble::Cancelled));
            assert!(!all.lock().unwrap().contains_key("/c"));
        }
    }

    #[test]
    fn a_server_that_talks_nonsense() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        theirs.write_all(b"Welcome to Office!\n").unwrap();
        assert!(Sftp::start(ours.try_clone().unwrap(), ours).is_err());
        assert_eq!(Fields(&[0, 0, 0, 9, 1]).text(), Err(odd()));
    }
}
