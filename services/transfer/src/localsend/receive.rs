//! What others send with LocalSend. Someone is asked each time, one after the other, and nothing is written before that.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write as _};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use byo_drops::http::{Answer, Head, whole};
use ring::digest::{Context, SHA256};
use serde_json::json;

use super::tls::hex;
use super::wire::{BASE, LONGEST_WISH, Wanted, Wish};
use crate::door::{lock, new_id};
use crate::landing::Landing;
use crate::outside::{HIDDEN, RESERVE};
use byo_kit::tr;

/// How long someone has to answer
const PATIENCE: Duration = Duration::from_secs(120);
/// How long nothing can come before it is over
const SILENCE: Duration = Duration::from_secs(120);
const HOUR: Duration = Duration::from_secs(3600);
/// After so many that weren't wanted in an hour, one device isn't heard any more.
const REFUSALS: usize = 3;
/// The same for all together, as anyone can have many addresses
const MOST_REFUSALS: usize = 10;
/// So many that are over are remembered.
const KEPT: usize = 20;
/// Folders of ours in the one for received files
const NAME: &str = "localsend-";

type Room = Box<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Someone here has to accept it.
    Asking,
    Taking,
    Done,
    Refused,
    /// The other side has changed its mind.
    Cancelled,
    Failed,
}

impl Phase {
    pub fn is_over(self) -> bool {
        !matches!(self, Self::Asking | Self::Taking)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub id: String,
    /// What the other device calls itself. That can be anything.
    pub from: String,
    pub names: Vec<String>,
    pub items: usize,
    pub text: Option<String>,
    pub phase: Phase,
    pub problem: String,
    pub done: u64,
    pub total: u64,
    pub got: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Open,
    Busy,
    Complete,
}

struct Taken {
    token: String,
    state: Part,
    /// What it is called in the [`Landing`]
    here: Option<String>,
}

struct Session {
    view: View,
    ip: IpAddr,
    wish: Wish,
    files: BTreeMap<String, Taken>,
    landing: Option<Arc<Landing>>,
    last: Instant,
}

#[derive(Default)]
struct State {
    /// The last one is the only one that isn't over.
    sessions: Vec<Session>,
    refusals: Vec<(IpAddr, Instant)>,
    to: PathBuf,
}

impl State {
    fn current(&mut self) -> Option<&mut Session> {
        self.sessions.last_mut().filter(|s| !s.view.phase.is_over())
    }
}

pub struct Inbox {
    state: Mutex<State>,
    decided: Condvar,
    room: Room,
    tell: Box<dyn Fn() + Send + Sync>,
}

pub fn answer(status: u16, body: Vec<u8>) -> Answer {
    Answer {
        status,
        kind: "application/json",
        headers: &[],
        body,
    }
}

fn refusal(status: u16, why: &str) -> Answer {
    answer(status, json!({ "message": why }).to_string().into_bytes())
}

impl Inbox {
    pub fn new(room: Room, tell: Box<dyn Fn() + Send + Sync>) -> Self {
        Self {
            state: Mutex::default(),
            decided: Condvar::new(),
            room,
            tell,
        }
    }

    pub fn set_folder(&self, to: PathBuf) {
        let mut state = lock(&self.state);
        if state.current().is_none() {
            // What is left of a crash
            for entry in fs::read_dir(&to).into_iter().flatten().flatten() {
                let name = entry.file_name();
                let name = name.to_str().and_then(|n| n.strip_prefix(HIDDEN));
                if name.is_some_and(|n| n.starts_with(NAME)) {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        }
        state.to = to;
    }

    pub fn views(&self) -> Vec<View> {
        lock(&self.state)
            .sessions
            .iter()
            .map(|s| s.view.clone())
            .collect()
    }

    /// Change what is going on now, if it is this one.
    fn change(&self, id: &str, change: impl FnOnce(&mut Session)) {
        let mut state = lock(&self.state);
        if let Some(session) = state.current().filter(|s| s.view.id == id) {
            change(session);
        }
        drop(state);
        self.decided.notify_all();
        (self.tell)();
    }

    pub fn accept(&self, id: &str) {
        self.change(id, |session| {
            if session.view.phase == Phase::Asking {
                session.view.phase = Phase::Taking;
                session.last = Instant::now();
            }
        });
    }

    /// Refuse it, or stop what was accepted.
    pub fn refuse(&self, id: &str) {
        self.change(id, |session| {
            session.view.phase = Phase::Refused;
            session.landing = None;
        });
    }

    /// Nothing is received any more.
    pub fn stop(&self) {
        let id = lock(&self.state).current().map(|s| s.view.id.clone());
        if let Some(id) = id {
            self.refuse(&id);
        }
    }

    /// End what nothing comes for any more.
    pub fn tidy(&self) {
        let mut state = lock(&self.state);
        let is_late =
            |s: &&mut Session| s.view.phase == Phase::Taking && s.last.elapsed() > SILENCE;
        let Some(session) = state.current().filter(is_late) else {
            return;
        };
        session.view.phase = Phase::Failed;
        session.view.problem = tr!("The other device stopped sending.").into();
        session.landing = None;
        drop(state);
        (self.tell)();
    }

    // -- What others ask for ---------------------------------------------------------------------------

    /// Answer a request, if it is about files.
    pub fn answer(&self, head: &Head, body: &mut dyn Read, ip: IpAddr) -> Option<Answer> {
        let what = head.path().strip_prefix(BASE)?;
        if head.method() != "POST" {
            return None;
        }
        Some(match what {
            "prepare-upload" => match whole(body, LONGEST_WISH).ok().and_then(|b| Wish::read(&b)) {
                Some(wish) => self.wished(wish, ip),
                None => refusal(400, "Invalid body"),
            },
            "upload" => self.upload(head, body, ip),
            "cancel" => {
                self.cancelled(&head.value("sessionId").unwrap_or_default(), ip);
                answer(200, Vec::new())
            }
            _ => return None,
        })
    }

    fn wished(&self, wish: Wish, ip: IpAddr) -> Answer {
        let id = new_id();
        let mut state = lock(&self.state);
        state.refusals.retain(|(_, at)| at.elapsed() < HOUR);
        let of_this = state.refusals.iter().filter(|(i, _)| *i == ip).count();
        if of_this >= REFUSALS || state.refusals.len() >= MOST_REFUSALS {
            return refusal(429, "Too many requests");
        }
        if state.current().is_some() {
            return refusal(409, "Blocked by another session");
        }
        let session = Session {
            view: View {
                id: id.clone(),
                from: wish.info.alias.clone(),
                names: wish.names(),
                items: wish.files.len(),
                text: wish.message().map(str::to_owned),
                phase: Phase::Asking,
                problem: String::new(),
                done: 0,
                total: wish.bytes().unwrap_or(0),
                got: Vec::new(),
            },
            ip,
            wish,
            files: BTreeMap::new(),
            landing: None,
            last: Instant::now(),
        };
        if state.sessions.len() >= KEPT {
            state.sessions.remove(0);
        }
        state.sessions.push(session);
        (self.tell)();
        let is_open = |state: &mut State| {
            let now = state.current();
            now.is_some_and(|s| s.view.id == id && s.view.phase == Phase::Asking)
        };
        let waited = self.decided.wait_timeout_while(state, PATIENCE, is_open);
        let mut state = waited.unwrap_or_else(std::sync::PoisonError::into_inner).0;
        let reply = self.decision(&mut state, &id, ip);
        drop(state);
        (self.tell)();
        reply
    }

    /// Someone has answered, or nobody has.
    fn decision(&self, state: &mut State, id: &str, ip: IpAddr) -> Answer {
        let to = state.to.clone();
        let Some(session) = state.sessions.iter_mut().find(|s| s.view.id == id) else {
            return refusal(403, "Rejected");
        };
        match session.view.phase {
            Phase::Taking => {}
            Phase::Cancelled => return refusal(403, "Cancelled"),
            _ => {
                session.view.phase = Phase::Refused;
                state.refusals.push((ip, Instant::now()));
                return refusal(403, "Rejected");
            }
        }
        if session.view.text.is_some() {
            session.view.phase = Phase::Done;
            return answer(204, Vec::new());
        }
        let need = session.view.total.saturating_add(RESERVE);
        let landing = fs::create_dir_all(&to).and_then(|()| {
            match (self.room)(&to).is_some_and(|room| room < need) {
                true => Err(io::ErrorKind::StorageFull.into()),
                false => Landing::new(&to, &format!("{NAME}{id}")),
            }
        });
        match landing {
            Ok(landing) => session.landing = Some(Arc::new(landing)),
            Err(e) => {
                session.view.phase = Phase::Failed;
                session.view.problem = problem(&e);
                return refusal(500, "The files can't be saved");
            }
        }
        let new = |file: &String| {
            let taken = Taken {
                token: new_id(),
                state: Part::Open,
                here: None,
            };
            (file.clone(), taken)
        };
        session.files = session.wish.files.keys().map(new).collect();
        session.last = Instant::now();
        let wanted = Wanted {
            session_id: id.to_owned(),
            files: session
                .files
                .iter()
                .map(|(f, t)| (f.clone(), t.token.clone()))
                .collect(),
        };
        answer(200, serde_json::to_vec(&wanted).unwrap_or_default())
    }

    fn cancelled(&self, id: &str, ip: IpAddr) {
        let mut state = lock(&self.state);
        let Some(session) = state.current().filter(|s| s.ip == ip) else {
            return;
        };
        // While someone is asked, the other side doesn't know the ID yet.
        let is_this =
            session.view.id == id || (id.is_empty() && session.view.phase == Phase::Asking);
        if !is_this {
            return;
        }
        session.view.phase = Phase::Cancelled;
        session.landing = None;
        drop(state);
        self.decided.notify_all();
        (self.tell)();
    }

    fn upload(&self, head: &Head, body: &mut dyn Read, ip: IpAddr) -> Answer {
        let value = |name: &str| head.value(name).unwrap_or_default();
        let (id, file, token) = (value("sessionId"), value("fileId"), value("token"));
        let (landing, meta, here) = {
            let mut state = lock(&self.state);
            let session = state.current().filter(|s| s.view.id == id && s.ip == ip);
            let Some(session) = session.filter(|s| s.view.phase == Phase::Taking) else {
                return refusal(403, "Invalid token or IP address");
            };
            let known = session.files.get_mut(&file).filter(|t| t.token == token);
            let (Some(known), Some(landing), Some(meta)) = (
                known,
                session.landing.clone(),
                session.wish.files.get(&file).cloned(),
            ) else {
                return refusal(403, "Invalid token or IP address");
            };
            match known.state {
                Part::Open => known.state = Part::Busy,
                Part::Busy => return refusal(409, "Blocked by another session"),
                Part::Complete => return answer(200, Vec::new()),
            }
            (landing, meta, known.here.clone())
        };
        let opened = match here {
            Some(here) => landing.again(&here).map(|f| (here, f)),
            None => landing.file(&meta.path()),
        };
        // Nothing else may have it once all is complete.
        drop(landing);
        let (here, saved, count) = match opened {
            Ok((here, mut out)) => {
                let mut count = 0;
                let saved = self.save(&id, body, &mut out, meta.size, &mut count);
                (Some(here), saved, count)
            }
            Err(e) => (None, Err(Trouble::Disk(e)), 0),
        };
        let saved = saved.and_then(|hash| match &meta.sha256 {
            Some(theirs) if !theirs.is_empty() && !theirs.eq_ignore_ascii_case(&hash) => {
                Err(Trouble::Other(422, "Checksum mismatch"))
            }
            _ => Ok(()),
        });
        let mut state = lock(&self.state);
        let Some(session) = state.current().filter(|s| s.view.id == id) else {
            return refusal(403, "Cancelled");
        };
        if let Some(known) = session.files.get_mut(&file) {
            known.here = here;
            known.state = if saved.is_ok() {
                Part::Complete
            } else {
                Part::Open
            };
        }
        let reply = match saved {
            Ok(()) => {
                if session.files.values().all(|f| f.state == Part::Complete) {
                    complete(session);
                }
                match session.view.phase {
                    Phase::Failed => refusal(500, "The files can't be saved"),
                    _ => answer(200, Vec::new()),
                }
            }
            Err(trouble) => {
                session.view.done = session.view.done.saturating_sub(count);
                match trouble {
                    Trouble::Disk(e) => {
                        session.view.phase = Phase::Failed;
                        session.view.problem = problem(&e);
                        session.landing = None;
                        refusal(500, "The files can't be saved")
                    }
                    Trouble::Other(status, why) => refusal(status, why),
                }
            }
        };
        drop(state);
        (self.tell)();
        reply
    }

    /// Returns the hash of all that was read.
    fn save(
        &self,
        id: &str,
        body: &mut dyn Read,
        out: &mut fs::File,
        size: u64,
        count: &mut u64,
    ) -> Result<String, Trouble> {
        let mut hash = Context::new(&SHA256);
        let mut buffer = vec![0; 128 * 1024];
        loop {
            let read = match body.read(&mut buffer) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                read => read.map_err(|_| Trouble::Other(400, "Not all has arrived"))?,
            };
            let Some(data) = buffer.get(..read).filter(|d| !d.is_empty()) else {
                break;
            };
            if *count + read as u64 > size {
                return Err(Trouble::Other(400, "This is more than was announced"));
            }
            out.write_all(data).map_err(Trouble::Disk)?;
            hash.update(data);
            *count += read as u64;
            let mut state = lock(&self.state);
            let Some(session) = state.current().filter(|s| s.view.id == id) else {
                return Err(Trouble::Other(403, "Cancelled"));
            };
            session.view.done += read as u64;
            session.last = Instant::now();
        }
        match *count == size {
            true => Ok(hex(hash.finish().as_ref())),
            false => Err(Trouble::Other(400, "Not all has arrived")),
        }
    }
}

enum Trouble {
    Disk(io::Error),
    /// Something with the other side, which can try again
    Other(u16, &'static str),
}

fn problem(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::StorageFull => tr!("There isn’t enough space on this computer.").into(),
        _ => tr!("The files couldn’t be saved: {error}", error = e),
    }
}

fn complete(session: &mut Session) {
    let landing = session.landing.take().and_then(|l| Arc::try_unwrap(l).ok());
    let got = landing
        .ok_or_else(|| io::ErrorKind::Other.into())
        .and_then(Landing::finish);
    match got {
        Ok(got) => {
            session.view.got = got;
            session.view.phase = Phase::Done;
        }
        Err(e) => {
            session.view.phase = Phase::Failed;
            session.view.problem = problem(&e);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::thread;

    use super::super::wire::tests::{file, wish};
    use super::*;
    use crate::send::tests::Folder;

    const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    const OTHER: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9));

    struct Test {
        inbox: Arc<Inbox>,
        folder: Folder,
    }

    impl Test {
        fn new(name: &str, room: u64) -> Self {
            let folder = Folder::new(name);
            let inbox = Inbox::new(Box::new(move |_| Some(room)), Box::new(|| ()));
            inbox.set_folder(folder.0.clone());
            Self {
                inbox: Arc::new(inbox),
                folder,
            }
        }

        fn ask(&self, path: &str, body: &[u8], ip: IpAddr) -> (u16, Vec<u8>) {
            ask(&self.inbox, path, body, ip)
        }

        /// Ask, and have someone answer that.
        fn wish(&self, body: Vec<u8>, decide: impl FnOnce(&Inbox, &str)) -> (u16, Vec<u8>) {
            let inbox = self.inbox.clone();
            let asking = thread::spawn(move || ask(&inbox, "prepare-upload", &body, HERE));
            let begin = Instant::now();
            let id = loop {
                let views = self.inbox.views();
                if let Some(view) = views.last().filter(|v| v.phase == Phase::Asking) {
                    break view.id.clone();
                }
                assert!(
                    begin.elapsed() < Duration::from_secs(10),
                    "nobody was asked"
                );
                thread::sleep(Duration::from_millis(2));
            };
            decide(&self.inbox, &id);
            asking.join().unwrap()
        }

        fn last(&self) -> View {
            self.inbox.views().pop().unwrap()
        }
    }

    fn ask(inbox: &Inbox, path: &str, body: &[u8], ip: IpAddr) -> (u16, Vec<u8>) {
        let head = Head::new(["POST".into(), format!("{BASE}{path}"), "HTTP/1.1".into()]);
        let answer = inbox.answer(&head, &mut &*body, ip).unwrap();
        (answer.status, answer.body)
    }

    fn place(wanted: &Wanted, id: &str) -> String {
        format!(
            "upload?sessionId={}&fileId={id}&token={}",
            wanted.session_id, wanted.files[id]
        )
    }

    #[test]
    fn files() {
        let test = Test::new("ls-files", u64::MAX);
        let mut first = file("1", "a/b.txt", 5);
        first.sha256 =
            Some("2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824".into());
        let body = wish(&[first, file("2", "empty", 0)]);
        let (status, answer) = test.wish(body.clone(), Inbox::accept);
        assert_eq!(status, 200);
        let wanted: Wanted = serde_json::from_slice(&answer).unwrap();
        // Only one at a time, only from there, and only with the token
        assert_eq!(test.ask("prepare-upload", &body, HERE).0, 409);
        let one = place(&wanted, "1");
        assert_eq!(test.ask(&one, b"hello", OTHER).0, 403);
        assert_eq!(test.ask(&format!("{one}x"), b"hello", HERE).0, 403);
        test.ask(
            &format!("cancel?sessionId={}", wanted.session_id),
            b"",
            OTHER,
        );
        // Too little, too much, and something else
        assert_eq!(test.ask(&one, b"hell", HERE).0, 400);
        assert_eq!(test.ask(&one, b"hello!", HERE).0, 400);
        assert_eq!(test.ask(&one, b"hallo", HERE).0, 422);
        assert_eq!(test.last().done, 0);
        assert_eq!(test.ask(&one, b"hello", HERE).0, 200);
        assert!(!test.folder.at("a").exists());
        assert_eq!(test.ask(&place(&wanted, "2"), b"", HERE).0, 200);
        let view = test.last();
        assert_eq!((view.phase, view.done, view.got.len()), (Phase::Done, 5, 2));
        assert_eq!(fs::read(test.folder.at("a/b.txt")).unwrap(), b"hello");
        assert_eq!(fs::read_dir(&test.folder.0).unwrap().count(), 2);
        assert_eq!(test.ask(&one, b"hello", HERE).0, 403);
    }

    #[test]
    fn answers() {
        let test = Test::new("ls-answers", u64::MAX);
        let mut text = file("1", "x.txt", 2);
        (text.file_type, text.preview) = ("text/plain".into(), Some("Hi".into()));
        assert_eq!(test.wish(wish(&[text]), Inbox::accept).0, 204);
        assert_eq!(
            (test.last().phase, test.last().text.as_deref()),
            (Phase::Done, Some("Hi"))
        );
        let one = || wish(&[file("1", "a", 1)]);
        let cancel = |inbox: &Inbox, _: &str| drop(ask(inbox, "cancel", b"", HERE));
        assert_eq!(test.wish(one(), cancel).0, 403);
        assert_eq!(test.last().phase, Phase::Cancelled);
        assert_eq!(test.ask("prepare-upload", b"{}", HERE).0, 400);
        let (_, answer) = test.wish(one(), Inbox::accept);
        let wanted: Wanted = serde_json::from_slice(&answer).unwrap();
        test.ask(
            &format!("cancel?sessionId={}", wanted.session_id),
            b"",
            HERE,
        );
        assert_eq!(test.ask(&place(&wanted, "1"), b"a", HERE).0, 403);
        // Whoever isn't wanted can't go on asking.
        for _ in 0..REFUSALS {
            assert_eq!(test.wish(one(), Inbox::refuse).0, 403);
        }
        assert_eq!(test.ask("prepare-upload", &one(), HERE).0, 429);
        assert_eq!(fs::read_dir(&test.folder.0).unwrap().count(), 0);
        let full = Test::new("ls-full", 1000);
        assert_eq!(full.wish(one(), Inbox::accept).0, 500);
        assert!(full.last().problem.contains("enough space"));
    }
}
