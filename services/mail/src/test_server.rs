//! A small server for IMAP and SMTP that has everything in memory, to try the mail client without a real
//! account. It isn't part of what is installed: tests use it, and `examples/test-server.rs`.
//!
//! It only listens on this computer, and believes whatever it is told, as long as the password is right.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Clone)]
struct Mail {
    uid: u32,
    flags: Vec<String>,
    date: String,
    data: Vec<u8>,
    modseq: u64,
}

#[derive(Default)]
struct Folder {
    flags: &'static str,
    validity: u32,
    next: u32,
    mails: Vec<Mail>,
    /// Which are gone, and since when
    gone: Vec<(u64, u32)>,
}

#[derive(Default)]
struct State {
    folders: BTreeMap<String, Folder>,
    modseq: u64,
    /// What it was told, without what was in it
    log: Vec<String>,
    /// It only knows what every server does.
    is_old: bool,
    /// Whoever writes to these addresses gets an error.
    refused: Vec<String>,
}

#[derive(Clone)]
pub struct Server {
    state: Arc<Mutex<State>>,
    address: String,
    password: String,
    pub imap: SocketAddr,
    pub smtp: SocketAddr,
}

const DATE: &str = "24-Dec-2026 12:00:00 +0000";

impl Server {
    /// Begin to listen. With 0, any ports that are free are taken.
    pub fn start(address: &str, password: &str, imap: u16, smtp: u16) -> io::Result<Self> {
        let mut state = State {
            modseq: 1,
            ..State::default()
        };
        for (i, (name, flags)) in [
            ("INBOX", ""),
            ("Archive", "\\Archive"),
            ("Drafts", "\\Drafts"),
            ("Junk", "\\Junk"),
            ("Sent", "\\Sent"),
            ("Trash", "\\Trash"),
        ]
        .into_iter()
        .enumerate()
        {
            state.folders.insert(
                name.into(),
                Folder {
                    flags,
                    validity: 100 + i as u32,
                    next: 1,
                    ..Folder::default()
                },
            );
        }
        let imap = TcpListener::bind(("127.0.0.1", imap))?;
        let smtp = TcpListener::bind(("127.0.0.1", smtp))?;
        let server = Self {
            state: Arc::new(Mutex::new(state)),
            address: address.into(),
            password: password.into(),
            imap: imap.local_addr()?,
            smtp: smtp.local_addr()?,
        };
        let own = server.clone();
        std::thread::spawn(move || own.listen(&imap, Self::imap));
        let own = server.clone();
        std::thread::spawn(move || own.listen(&smtp, Self::smtp));
        Ok(server)
    }

    fn listen(&self, listener: &TcpListener, talk: fn(&Self, TcpStream) -> io::Result<()>) {
        for stream in listener.incoming().flatten() {
            let own = self.clone();
            std::thread::spawn(move || drop(talk(&own, stream)));
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Put a mail into a folder, as if it had just arrived.
    pub fn deliver(&self, folder: &str, flags: &[&str], data: &str) -> u32 {
        let flags = flags.iter().map(|f| (*f).to_owned()).collect();
        let data = data.replace("\r\n", "\n").replace('\n', "\r\n");
        self.state().add(folder, flags, data.into_bytes())
    }

    /// Only do what every server can.
    #[allow(dead_code)]
    pub fn be_old(&self) {
        self.state().is_old = true;
    }

    #[allow(dead_code)]
    pub fn refuse(&self, address: &str) {
        self.state().refused.push(address.into());
    }

    /// The numbers and flags of what is in a folder
    #[allow(dead_code)]
    pub fn mails(&self, folder: &str) -> Vec<(u32, String)> {
        let state = self.state();
        let mails = state
            .folders
            .get(folder)
            .map(|f| &f.mails[..])
            .unwrap_or_default();
        mails.iter().map(|m| (m.uid, m.flags.join(" "))).collect()
    }

    #[allow(dead_code)]
    pub fn text(&self, folder: &str, uid: u32) -> String {
        let state = self.state();
        let mut mails = state.folders.get(folder).into_iter().flat_map(|f| &f.mails);
        let found = mails.find(|m| m.uid == uid);
        found.map_or(String::new(), |m| String::from_utf8_lossy(&m.data).into())
    }

    /// Another program changes something.
    #[allow(dead_code)]
    pub fn change(&self, folder: &str, uid: u32, flags: Option<&str>) {
        let mut state = self.state();
        match flags {
            Some(flags) => {
                let flags = flags.split(' ').filter(|f| !f.is_empty());
                let flags: Vec<_> = flags.map(str::to_owned).collect();
                state.edit(folder, &[uid], |old| old.clone_from(&flags));
            }
            None => state.remove(folder, &[uid]),
        }
    }

    /// The folder counts anew.
    #[allow(dead_code)]
    pub fn renumber(&self, folder: &str) {
        if let Some(folder) = self.state().folders.get_mut(folder) {
            folder.validity += 1000;
            for mail in &mut folder.mails {
                mail.uid += 500;
            }
            folder.next += 500;
        }
    }

    /// What it was told so far
    #[allow(dead_code)]
    pub fn log(&self) -> Vec<String> {
        std::mem::take(&mut self.state().log)
    }
}

impl State {
    fn add(&mut self, folder: &str, flags: Vec<String>, data: Vec<u8>) -> u32 {
        self.modseq += 1;
        let modseq = self.modseq;
        let Some(folder) = self.folders.get_mut(folder) else {
            return 0;
        };
        let uid = folder.next;
        folder.next += 1;
        folder.mails.push(Mail {
            uid,
            flags,
            date: DATE.into(),
            data,
            modseq,
        });
        uid
    }

    fn edit(&mut self, folder: &str, uids: &[u32], f: impl Fn(&mut Vec<String>)) {
        self.modseq += 1;
        let modseq = self.modseq;
        let folder = self.folders.get_mut(folder);
        let mails = folder.into_iter().flat_map(|f| &mut f.mails);
        for mail in mails.filter(|m| uids.contains(&m.uid)) {
            f(&mut mail.flags);
            mail.modseq = modseq;
        }
    }

    fn remove(&mut self, folder: &str, uids: &[u32]) {
        self.modseq += 1;
        let modseq = self.modseq;
        if let Some(folder) = self.folders.get_mut(folder) {
            folder.mails.retain(|m| !uids.contains(&m.uid));
            folder.gone.extend(uids.iter().map(|u| (modseq, *u)));
        }
    }

    /// Copy mails to another folder. Returns their new numbers.
    fn copy(&mut self, from: &str, to: &str, uids: &[u32]) -> Vec<u32> {
        let mails = self
            .folders
            .get(from)
            .map(|f| f.mails.clone())
            .unwrap_or_default();
        let mails = mails.into_iter().filter(|m| uids.contains(&m.uid));
        mails.map(|m| self.add(to, m.flags, m.data)).collect()
    }
}

/// One line, without its end. Nothing if the other side is gone.
fn read_line(reader: &mut BufReader<TcpStream>) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    let count = reader.read_until(b'\n', &mut line)?;
    let line = String::from_utf8_lossy(&line);
    Ok((count > 0).then(|| line.trim_end_matches(['\r', '\n']).to_owned()))
}

/// The words of a command. Texts in quotes are one, and so are lists in parentheses.
fn words(line: &str) -> Vec<String> {
    let mut all = Vec::new();
    let mut word = String::new();
    let (mut depth, mut is_quoted, mut has_word) = (0, false, false);
    let mut letters = line.chars();
    while let Some(c) = letters.next() {
        match c {
            '\\' if is_quoted => word.extend(letters.next()),
            '"' if depth == 0 => {
                is_quoted = !is_quoted;
                has_word = true;
            }
            ' ' if !is_quoted && depth == 0 => {
                if has_word {
                    all.push(std::mem::take(&mut word));
                }
                has_word = false;
            }
            c => {
                if !is_quoted {
                    depth += i32::from(matches!(c, '(' | '[')) - i32::from(matches!(c, ')' | ']'));
                }
                has_word = true;
                word.push(c);
            }
        }
    }
    all.extend(has_word.then_some(word));
    all
}

/// Whether a number is in `1:3,7:*`
fn is_in(set: &str, uid: u32) -> bool {
    let number = |text: &str| {
        if text == "*" {
            u32::MAX
        } else {
            text.parse().unwrap_or(0)
        }
    };
    set.split(',').any(|part| {
        let (from, to) = part.split_once(':').unwrap_or((part, part));
        (number(from)..=number(to)).contains(&uid)
    })
}

fn show(numbers: &[u32]) -> String {
    let all: Vec<_> = numbers.iter().map(u32::to_string).collect();
    all.join(",")
}

/// A connection for IMAP
struct Talk<'a> {
    server: &'a Server,
    reader: BufReader<TcpStream>,
    out: TcpStream,
    open: String,
    /// What it has said about the folder that is open
    said: u64,
}

impl Server {
    fn imap(&self, stream: TcpStream) -> io::Result<()> {
        let mut talk = Talk {
            server: self,
            out: stream.try_clone()?,
            reader: BufReader::new(stream),
            open: String::new(),
            said: 0,
        };
        talk.say("* OK Test server")?;
        while let Some((line, data)) = talk.command()? {
            let (tag, rest) = line.split_once(' ').unwrap_or((&line, ""));
            let upper = rest.to_uppercase();
            let is_secret = upper.starts_with("LOGIN") || upper.starts_with("AUTH");
            let kept = if is_secret { "LOGIN" } else { rest };
            self.state().log.push(kept.to_owned());
            if upper == "LOGOUT" {
                break;
            }
            let answer = talk.answer(rest, &data)?;
            talk.say(&format!("{tag} {answer}"))?;
        }
        Ok(())
    }
}

impl Talk<'_> {
    fn say(&mut self, line: &str) -> io::Result<()> {
        self.out.write_all(format!("{line}\r\n").as_bytes())
    }

    /// A command with all its literals: short ones are put into it, and the last one is also returned as it is.
    fn command(&mut self) -> io::Result<Option<(String, Vec<u8>)>> {
        let Some(mut line) = read_line(&mut self.reader)? else {
            return Ok(None);
        };
        let mut data = Vec::new();
        loop {
            let length = line.strip_suffix('}').and_then(|l| l.rsplit_once('{'));
            let length = length.and_then(|(start, n)| Some((start.to_owned(), n.parse().ok()?)));
            let Some((start, length)) = length else {
                return Ok(Some((line, data)));
            };
            self.say("+ go on")?;
            data = vec![0; length];
            self.reader.read_exact(&mut data)?;
            let text = String::from_utf8_lossy(&data)
                .replace('\\', "\\\\")
                .replace('"', "\\\"");
            let rest = read_line(&mut self.reader)?.unwrap_or_default();
            let text = if length < 200 { text } else { String::new() };
            line = format!("{start}\"{text}\"{rest}");
        }
    }

    fn capabilities(&self) -> &'static str {
        match self.server.state().is_old {
            true => "IMAP4rev1",
            false => {
                "IMAP4rev1 AUTH=PLAIN IDLE UIDPLUS MOVE CONDSTORE QRESYNC ENABLE SPECIAL-USE LIST-EXTENDED"
            }
        }
    }

    fn check(&self, name: &str, password: &str) -> String {
        match name == self.server.address && password == self.server.password {
            true => "OK Welcome".into(),
            false => "NO [AUTHENTICATIONFAILED] Wrong name or password".into(),
        }
    }

    fn answer(&mut self, line: &str, data: &[u8]) -> io::Result<String> {
        let all = words(line);
        let all: Vec<&str> = all.iter().map(|w| &**w).collect();
        let is_uid = all.first().is_some_and(|w| w.eq_ignore_ascii_case("UID"));
        let all = if is_uid { &all[1..] } else { &all[..] };
        let name = all.first().map(|w| w.to_uppercase()).unwrap_or_default();
        let args = all.get(1..).unwrap_or_default();
        let done = Ok("OK Done".to_owned());
        match (&*name, args) {
            ("CAPABILITY", _) => {
                self.say(&format!("* CAPABILITY {}", self.capabilities()))?;
                done
            }
            ("LOGIN", [name, password]) => Ok(self.check(name, password)),
            ("AUTHENTICATE", _) => {
                self.say("+ ")?;
                let line = read_line(&mut self.reader)?.unwrap_or_default();
                let text = decode(&line);
                let parts: Vec<_> = text.split('\0').collect();
                Ok(match parts[..] {
                    [_, name, password] => self.check(name, password),
                    _ => "BAD What?".into(),
                })
            }
            ("ENABLE", _) => {
                self.say("* ENABLED QRESYNC")?;
                done
            }
            ("NOOP" | "SUBSCRIBE", _) => done,
            ("LIST", _) => {
                let state = self.server.state();
                let folders = state.folders.iter();
                let lines: Vec<_> = folders
                    .map(|(name, f)| format!("* LIST ({}) \"/\" \"{name}\"", f.flags))
                    .collect();
                drop(state);
                lines.iter().try_for_each(|l| self.say(l))?;
                done
            }
            ("CREATE", [name]) => {
                let mut state = self.server.state();
                let validity = 200 + state.folders.len() as u32;
                state.folders.entry((*name).to_owned()).or_insert(Folder {
                    validity,
                    next: 1,
                    ..Folder::default()
                });
                done
            }
            ("SELECT" | "EXAMINE", [name, ..]) => self.select(name),
            ("SEARCH", args) => self.search(args),
            ("FETCH", [set, what @ ..]) => self.fetch(set, &what.join(" ")),
            ("STORE", [set, how, flags]) => {
                let flags = flags.trim_matches(['(', ')']).to_owned();
                let is_on = how.starts_with('+');
                let uids = self.uids(set);
                self.server.state().edit(&self.open, &uids, |all| {
                    all.retain(|f| *f != flags);
                    all.extend(is_on.then(|| flags.clone()));
                });
                done
            }
            ("COPY" | "MOVE", [set, to]) => self.copy(set, to, name == "MOVE"),
            ("EXPUNGE", args) => {
                let set = args.first().copied().unwrap_or("1:*");
                let mut state = self.server.state();
                let folder = state.folders.get(&self.open);
                let mails = folder.into_iter().flat_map(|f| &f.mails);
                let marked =
                    mails.filter(|m| is_in(set, m.uid) && m.flags.iter().any(|f| f == "\\Deleted"));
                let marked: Vec<_> = marked.map(|m| m.uid).collect();
                state.remove(&self.open, &marked);
                done
            }
            ("APPEND", [folder, flags, ..]) => {
                let flags = flags.trim_matches(['(', ')']).split(' ');
                let flags = flags.map(str::to_owned).collect();
                let uid = self.server.state().add(folder, flags, data.to_vec());
                Ok(match uid {
                    0 => "NO [TRYCREATE] There is no such folder".into(),
                    _ => format!("OK [APPENDUID 1 {uid}] Done"),
                })
            }
            ("IDLE", _) => self.idle(),
            _ => Ok("BAD What?".into()),
        }
    }

    fn uids(&self, set: &str) -> Vec<u32> {
        let state = self.server.state();
        let mails = state
            .folders
            .get(&self.open)
            .into_iter()
            .flat_map(|f| &f.mails);
        mails.map(|m| m.uid).filter(|u| is_in(set, *u)).collect()
    }

    fn select(&mut self, name: &str) -> io::Result<String> {
        let state = self.server.state();
        let Some(folder) = state.folders.get(name) else {
            return Ok("NO There is no such folder".into());
        };
        let mut lines = vec![
            format!("* {} EXISTS", folder.mails.len()),
            format!("* OK [UIDVALIDITY {}] Fine", folder.validity),
            format!("* OK [UIDNEXT {}] Fine", folder.next),
        ];
        if !state.is_old {
            lines.push(format!("* OK [HIGHESTMODSEQ {}] Fine", state.modseq));
        }
        self.said = state.modseq;
        drop(state);
        lines.iter().try_for_each(|l| self.say(l))?;
        self.open = name.to_owned();
        Ok("OK Done".into())
    }

    fn search(&mut self, args: &[&str]) -> io::Result<String> {
        let at = args.iter().position(|a| a.eq_ignore_ascii_case("TEXT"));
        let text = at.and_then(|i| args.get(i + 1)).map(|t| t.to_lowercase());
        let state = self.server.state();
        let mails = state
            .folders
            .get(&self.open)
            .into_iter()
            .flat_map(|f| &f.mails);
        let has = |m: &&Mail| {
            let data = String::from_utf8_lossy(&m.data).to_lowercase();
            text.as_ref().is_none_or(|t| data.contains(&**t))
        };
        let found: Vec<_> = mails.filter(has).map(|m| format!(" {}", m.uid)).collect();
        drop(state);
        self.say(&format!("* SEARCH{}", found.concat()))?;
        Ok("OK Done".into())
    }

    fn fetch(&mut self, set: &str, what: &str) -> io::Result<String> {
        let upper = what.to_uppercase();
        let since = upper.split_once("CHANGEDSINCE ").map(|(_, rest)| {
            let digits = rest.split([' ', ')']).next().unwrap_or_default();
            digits.parse().unwrap_or(0_u64)
        });
        let state = self.server.state();
        let Some(folder) = state.folders.get(&self.open) else {
            return Ok("NO Nothing is open".into());
        };
        let gone = folder
            .gone
            .iter()
            .filter(|(at, _)| since.is_some_and(|s| *at > s));
        let gone: Vec<_> = gone.map(|(_, uid)| *uid).collect();
        let mails = folder.mails.iter().enumerate();
        let mails = mails.filter(|(_, m)| is_in(set, m.uid) && since.is_none_or(|s| m.modseq > s));
        let mails: Vec<_> = mails.map(|(i, m)| (i + 1, m.clone())).collect();
        drop(state);
        if upper.contains("VANISHED") && !gone.is_empty() {
            self.say(&format!("* VANISHED (EARLIER) {}", show(&gone)))?;
        }
        for (number, mail) in mails {
            let mut head = format!("* {number} FETCH (UID {}", mail.uid);
            if upper.contains("FLAGS") {
                head += &format!(" FLAGS ({})", mail.flags.join(" "));
            }
            if upper.contains("INTERNALDATE") {
                head += &format!(
                    " INTERNALDATE \"{}\" RFC822.SIZE {}",
                    mail.date,
                    mail.data.len()
                );
            }
            if upper.contains("BODY.PEEK") {
                let end = mail.data.windows(4).position(|w| w == b"\r\n\r\n");
                let (name, data) = match upper.contains("HEADER") {
                    true => (
                        "HEADER.FIELDS (SUBJECT)",
                        &mail.data[..end.map_or(0, |e| e + 4)],
                    ),
                    false => ("", &mail.data[..]),
                };
                self.out
                    .write_all(format!("{head} BODY[{name}] {{{}}}\r\n", data.len()).as_bytes())?;
                self.out.write_all(data)?;
                head.clear();
            }
            self.say(&format!("{head})"))?;
        }
        Ok("OK Done".into())
    }

    fn copy(&mut self, set: &str, to: &str, is_move: bool) -> io::Result<String> {
        let uids = self.uids(set);
        let mut state = self.server.state();
        let Some(validity) = state.folders.get(to).map(|f| f.validity) else {
            return Ok("NO [TRYCREATE] There is no such folder".into());
        };
        let new = state.copy(&self.open, to, &uids);
        if is_move {
            state.remove(&self.open, &uids);
        }
        let is_old = state.is_old;
        drop(state);
        let code = format!(
            "OK [COPYUID {validity} {} {}] Done",
            show(&uids),
            show(&new)
        );
        if is_old || uids.is_empty() {
            return Ok("OK Done".into());
        }
        if is_move {
            self.say(&format!("* {code}"))?;
            return Ok("OK Done".into());
        }
        Ok(code)
    }

    /// Say when there is something new, until the other side says that it is enough.
    fn idle(&mut self) -> io::Result<String> {
        self.say("+ waiting")?;
        let before = self.said;
        self.out.set_read_timeout(Some(Duration::from_millis(50)))?;
        let mut has_said = false;
        let mut line = Vec::new();
        loop {
            match self.reader.read_until(b'\n', &mut line) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(_) => break,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                Err(e) => return Err(e),
            }
            if !has_said && self.server.state().modseq > before {
                has_said = true;
                self.say("* 1 EXISTS")?;
            }
        }
        self.out.set_read_timeout(None)?;
        if has_said {
            self.said = self.server.state().modseq;
        }
        Ok("OK Done".into())
    }
}

/// Base64, as far as a test needs it
fn decode(text: &str) -> String {
    let signs = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bits = text
        .bytes()
        .filter_map(|b| signs.iter().position(|s| *s == b));
    let (mut all, mut held, mut count) = (Vec::new(), 0_u32, 0);
    for value in bits {
        held = held << 6 | value as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            all.push((held >> count) as u8);
            held &= (1 << count) - 1;
        }
    }
    String::from_utf8_lossy(&all).into_owned()
}

impl Server {
    fn smtp(&self, stream: TcpStream) -> io::Result<()> {
        let mut out = stream.try_clone()?;
        let mut reader = BufReader::new(stream);
        let mut say = |line: &str| out.write_all(format!("{line}\r\n").as_bytes());
        let mut to: Vec<String> = Vec::new();
        let mut is_in = false;
        say("220 Test server")?;
        while let Some(line) = read_line(&mut reader)? {
            let upper = line.to_uppercase();
            let kept = if upper.starts_with("AUTH") {
                "AUTH"
            } else {
                &*line
            };
            self.state().log.push(kept.to_owned());
            if let Some(login) = line.strip_prefix("AUTH PLAIN ") {
                is_in = decode(login) == format!("\0{}\0{}", self.address, self.password);
                say(if is_in {
                    "235 Welcome"
                } else {
                    "535 Wrong name or password"
                })?;
            } else if upper.starts_with("EHLO") {
                say("250-Hello")?;
                say("250-SIZE 60000000")?;
                say("250-8BITMIME")?;
                say("250 AUTH PLAIN")?;
            } else if upper.starts_with("QUIT") {
                return say("221 Bye");
            } else if !is_in {
                say("530 Log in first")?;
            } else if upper.starts_with("MAIL FROM:") {
                to.clear();
                say("250 Fine")?;
            } else if upper.starts_with("RCPT TO:") {
                let address = line.split(['<', '>']).nth(1).unwrap_or_default();
                match self.state().refused.iter().any(|r| r == address) {
                    true => say("550 5.1.1 Nobody has this address")?,
                    false => {
                        to.push(address.to_owned());
                        say("250 Fine")?;
                    }
                }
            } else if upper == "DATA" {
                say("354 Go on")?;
                let mut data = String::new();
                while let Some(line) = read_line(&mut reader)?.filter(|l| l != ".") {
                    data += line.strip_prefix('.').unwrap_or(&line);
                    data += "\r\n";
                }
                // What is for others goes nowhere.
                if to.iter().any(|t| t.eq_ignore_ascii_case(&self.address)) {
                    self.deliver("INBOX", &[], &data);
                }
                say("250 Sent")?;
            } else {
                say("502 What?")?;
            }
        }
        Ok(())
    }
}
