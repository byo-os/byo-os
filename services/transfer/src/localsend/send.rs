//! Sending something with LocalSend. If it is interrupted, it has to begin again, as others don't keep half of a file.

use std::collections::BTreeMap;
use std::io::{self, Read};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use byo_drops::http;
use rustls::StreamOwned;

use super::tls;
use super::wire::{About, BASE, MOST_FILES, Meta, Wanted, Wish};
use crate::door::{lock, new_id};
use crate::send::CHUNK;
use crate::send::list::{Item, Trouble, scan};
use byo_kit::tr;

const REACH: Duration = Duration::from_secs(5);
/// How long someone there has to answer
const ANSWER: Duration = Duration::from_secs(180);
/// How long nothing can happen while files are sent
const SILENCE: Duration = Duration::from_secs(60);
/// Bytes of an answer
const MOST: usize = 2 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Preparing,
    /// Someone there has to accept it.
    Waiting,
    Sending,
    /// It wants a PIN, which only people there know.
    Pin,
    Done,
    Refused,
    Cancelled,
    Failed,
}

impl Phase {
    pub fn is_over(self) -> bool {
        matches!(
            self,
            Self::Done | Self::Refused | Self::Cancelled | Self::Failed
        )
    }
}

/// Whom something is for
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub address: SocketAddr,
    pub about: About,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub id: String,
    pub to: String,
    pub names: Vec<String>,
    pub items: usize,
    pub phase: Phase,
    pub problem: String,
    pub done: u64,
    pub total: u64,
    pub left_out: u64,
}

struct State {
    phase: Phase,
    problem: String,
    items: usize,
    left_out: u64,
    /// Ends whatever waits for the other side.
    control: Option<TcpStream>,
    session: String,
}

pub struct Outgoing {
    pub id: String,
    peer: Peer,
    paths: Vec<PathBuf>,
    text: Option<String>,
    state: Mutex<State>,
    halt: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
}

/// Why it has ended
enum End {
    Refused,
    Pin,
    Failed(String),
}

impl Outgoing {
    pub fn new(peer: Peer, paths: Vec<PathBuf>, text: Option<String>) -> Self {
        Self {
            id: new_id(),
            peer,
            paths,
            text,
            state: Mutex::new(State {
                phase: Phase::Preparing,
                problem: String::new(),
                items: 0,
                left_out: 0,
                control: None,
                session: String::new(),
            }),
            halt: AtomicBool::new(false),
            done: AtomicU64::new(0),
            total: AtomicU64::new(0),
        }
    }

    pub fn view(&self) -> View {
        let state = lock(&self.state);
        let names = self.paths.iter().filter_map(|p| p.file_name());
        View {
            id: self.id.clone(),
            to: self.peer.about.alias.clone(),
            names: names.map(|n| n.to_string_lossy().into_owned()).collect(),
            items: state.items,
            phase: state.phase,
            problem: state.problem.clone(),
            done: self.done.load(Ordering::Relaxed),
            total: self.total.load(Ordering::Relaxed),
            left_out: state.left_out,
        }
    }

    /// Returns whether there was anything to stop.
    pub fn cancel(&self) -> bool {
        self.halt.store(true, Ordering::SeqCst);
        let mut state = lock(&self.state);
        if state.phase.is_over() {
            return false;
        }
        state.phase = Phase::Cancelled;
        if let Some(control) = state.control.take() {
            let _ = control.shutdown(Shutdown::Both);
        }
        true
    }

    fn is_halted(&self) -> bool {
        self.halt.load(Ordering::SeqCst)
    }

    /// Send all of it. This ends with a [`Phase`] that is over, or with [`Phase::Pin`], and then it can be called again.
    pub fn run(&self, own: &About, pin: &str, tell: &dyn Fn()) {
        let end = self.send(own, pin, tell);
        let mut state = lock(&self.state);
        state.control = None;
        if !state.phase.is_over() {
            state.phase = match end {
                Ok(()) => Phase::Done,
                Err(End::Refused) => Phase::Refused,
                Err(End::Pin) => Phase::Pin,
                Err(End::Failed(why)) => {
                    state.problem = why;
                    Phase::Failed
                }
            };
        }
        let has_ended_early = matches!(state.phase, Phase::Cancelled | Phase::Failed);
        let session = std::mem::take(&mut state.session);
        drop(state);
        tell();
        // It would wait for the rest. If nobody has answered yet, there is no ID.
        if has_ended_early {
            let line = match &*session {
                "" => format!("POST {BASE}cancel"),
                id => format!(
                    "POST {BASE}cancel?sessionId={}",
                    byo_kit::uri::encode_part(id)
                ),
            };
            if let Ok(connection) = connect(&self.peer, SILENCE) {
                let _ = self.ask(connection, &line, (0, &mut io::empty()));
            }
        }
    }

    fn step(&self, phase: Phase, tell: &dyn Fn()) {
        let mut state = lock(&self.state);
        if !state.phase.is_over() {
            state.phase = phase;
        }
        drop(state);
        tell();
    }

    fn send(&self, own: &About, pin: &str, tell: &dyn Fn()) -> Result<(), End> {
        self.step(Phase::Preparing, tell);
        let failed = |text: &str| End::Failed(text.to_owned());
        let list = scan(&self.paths, &|| !self.is_halted());
        let list = list.map_err(|_| failed(tr!("The files couldn’t be read.")))?;
        // Folders are only there in the names of files, so empty ones are left out.
        let files: Vec<Item> = list.items.into_iter().filter(|i| !i.entry.folder).collect();
        if files.is_empty() && self.text.is_none() {
            return Err(failed(tr!("There are no files in it.")));
        }
        if files.len() > MOST_FILES {
            return Err(failed(tr!(
                "LocalSend can’t send so many files at once. Compress them first."
            )));
        }
        let mut wish = Wish {
            info: own.clone(),
            files: BTreeMap::new(),
        };
        for (i, item) in files.iter().enumerate() {
            let meta = Meta {
                id: i.to_string(),
                file_name: item.entry.path.join("/"),
                size: item.entry.size,
                file_type: "application/octet-stream".into(),
                ..Meta::default()
            };
            wish.files.insert(meta.id.clone(), meta);
        }
        if let Some(text) = &self.text {
            let meta = Meta {
                id: "text".into(),
                file_name: format!("{}.txt", self.id),
                size: text.len() as u64,
                file_type: "text/plain".into(),
                preview: Some(text.clone()),
                ..Meta::default()
            };
            wish.files.insert(meta.id.clone(), meta);
        }
        self.done.store(0, Ordering::Relaxed);
        self.total
            .store(wish.bytes().unwrap_or(0), Ordering::Relaxed);
        {
            let mut state = lock(&self.state);
            (state.items, state.left_out) = (wish.files.len(), list.left_out);
        }
        self.step(Phase::Waiting, tell);
        let body = serde_json::to_vec(&wish).map_err(|e| End::Failed(e.to_string()))?;
        let mut line = format!("POST {BASE}prepare-upload");
        if !pin.is_empty() {
            line += &format!("?pin={}", byo_kit::uri::encode_part(pin));
        }
        let asked = connect(&self.peer, ANSWER)
            .and_then(|c| self.ask(c, &line, (body.len() as u64, &mut &body[..])));
        let (status, answer) = asked.map_err(|e| self.lost(&e))?;
        match status {
            200 => {}
            204 => return Ok(()),
            401 => return Err(End::Pin),
            403 => return Err(End::Refused),
            409 => return Err(failed(tr!("The other device is busy with other files."))),
            429 => {
                return Err(failed(tr!(
                    "The other device doesn’t take anything for now."
                )));
            }
            _ => return Err(failed(tr!("The other device had a problem."))),
        }
        let wanted: Wanted = serde_json::from_slice(&answer).unwrap_or_default();
        if wanted.session_id.is_empty() || wanted.session_id.len() > 200 {
            return Err(failed(tr!("The other device answered something odd.")));
        }
        lock(&self.state).session.clone_from(&wanted.session_id);
        // It may only want some of them.
        let is_wanted = |id: &str| wanted.files.contains_key(id);
        let all = wish
            .files
            .values()
            .filter(|m| is_wanted(&m.id))
            .map(|m| m.size);
        self.total.store(all.sum(), Ordering::Relaxed);
        self.step(Phase::Sending, tell);
        for (i, item) in files.iter().enumerate() {
            let mut data = Reading::new(self, item);
            let sent = self.upload(&wanted, &i.to_string(), item.entry.size, &mut data);
            if let Some(trouble) = data.trouble {
                let name = item.entry.path.last().map_or("", String::as_str);
                return Err(End::Failed(match trouble {
                    Trouble::Changed => tr!("“{file}” has changed while it was sent.", file = name),
                    Trouble::Unreadable => tr!("“{file}” couldn’t be read.", file = name),
                }));
            }
            sent?;
        }
        if let Some(text) = &self.text {
            self.upload(&wanted, "text", text.len() as u64, &mut text.as_bytes())?;
        }
        Ok(())
    }

    fn upload(&self, wanted: &Wanted, id: &str, size: u64, data: &mut dyn Read) -> Result<(), End> {
        let Some(token) = wanted.files.get(id) else {
            return Ok(());
        };
        let part = byo_kit::uri::encode_part;
        let session = part(&wanted.session_id);
        let line = format!(
            "POST {BASE}upload?sessionId={session}&fileId={id}&token={}",
            part(token)
        );
        let asked = connect(&self.peer, SILENCE).and_then(|c| self.ask(c, &line, (size, data)));
        match asked.map_err(|e| self.lost(&e))?.0 {
            200..=299 => Ok(()),
            403 => Err(End::Refused),
            422 => Err(End::Failed(
                tr!("A file didn’t arrive as it was sent.").into(),
            )),
            _ => Err(End::Failed(
                tr!("The other device couldn’t save a file.").into(),
            )),
        }
    }

    fn ask(
        &self,
        connection: Connection,
        line: &str,
        body: (u64, &mut dyn Read),
    ) -> io::Result<(u16, Vec<u8>)> {
        {
            let mut state = lock(&self.state);
            // Someone may have cancelled it before there was anything to shut down.
            if state.phase == Phase::Cancelled && !line.contains("cancel") {
                return Err(io::ErrorKind::Interrupted.into());
            }
            state.control = Some(connection.control()?);
        }
        let host = self.peer.address.to_string();
        const KIND: &str = "application/octet-stream";
        let kind = if line.contains("prepare-upload") {
            "application/json"
        } else {
            KIND
        };
        match connection {
            Connection::Plain(stream) => http::request(stream, line, &host, kind, body, MOST),
            Connection::Tls(stream) => http::request(*stream, line, &host, kind, body, MOST),
        }
    }

    fn lost(&self, e: &io::Error) -> End {
        tracing::debug!("LocalSend with {}: {e}", self.peer.address);
        End::Failed(match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                tr!("The other device didn’t answer.").into()
            }
            _ => tr!("The connection was lost.").into(),
        })
    }
}

enum Connection {
    Plain(TcpStream),
    Tls(Box<StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Connection {
    fn control(&self) -> io::Result<TcpStream> {
        match self {
            Self::Plain(stream) => stream.try_clone(),
            Self::Tls(stream) => stream.sock.try_clone(),
        }
    }
}

fn connect(peer: &Peer, patience: Duration) -> io::Result<Connection> {
    let stream = TcpStream::connect_timeout(&peer.address, REACH)?;
    stream.set_read_timeout(Some(patience))?;
    stream.set_write_timeout(Some(SILENCE))?;
    if !peer.about.is_encrypted() {
        return Ok(Connection::Plain(stream));
    }
    let client = tls::client(peer.address.ip(), &peer.about.fingerprint)?;
    Ok(Connection::Tls(Box::new(StreamOwned::new(client, stream))))
}

/// Say who we are. Nobody has to answer.
pub fn register(peer: &Peer, own: &About) -> io::Result<()> {
    let body = serde_json::to_vec(own)?;
    let host = peer.address.to_string();
    let line = format!("POST {BASE}register");
    let data = (body.len() as u64, &mut &body[..] as &mut dyn Read);
    match connect(peer, REACH)? {
        Connection::Plain(stream) => {
            http::request(stream, &line, &host, "application/json", data, MOST)?
        }
        Connection::Tls(stream) => {
            http::request(*stream, &line, &host, "application/json", data, MOST)?
        }
    };
    Ok(())
}

/// A file, as long as it stays as it was
struct Reading<'a> {
    of: &'a Outgoing,
    item: &'a Item,
    chunk: u32,
    data: Vec<u8>,
    at: usize,
    left: u64,
    trouble: Option<Trouble>,
}

impl<'a> Reading<'a> {
    fn new(of: &'a Outgoing, item: &'a Item) -> Self {
        Self {
            of,
            item,
            chunk: 0,
            data: Vec::new(),
            at: 0,
            left: item.entry.size,
            trouble: None,
        }
    }
}

impl Read for Reading<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.of.is_halted() {
            return Err(io::Error::other("it was cancelled"));
        }
        if self.at == self.data.len() {
            if self.left == 0 {
                return Ok(0);
            }
            if let Err(trouble) = self.item.read(self.chunk, &mut self.data) {
                self.trouble = Some(trouble);
                return Err(io::Error::other("the file isn't the same"));
            }
            self.left = self.left.saturating_sub(CHUNK);
            self.chunk += 1;
            self.at = 0;
        }
        let rest = self.data.get(self.at..).unwrap_or_default();
        let count = rest.len().min(into.len());
        into[..count].copy_from_slice(&rest[..count]);
        self.at += count;
        self.of.done.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}
