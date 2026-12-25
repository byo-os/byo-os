//! BYO/OS Clipboard Keeper
//!
//! Whoever has copied something keeps the data until someone wants it. When they end, this
//! takes over. See `system/compositor/CLIPBOARD.md`.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::emitter::Emitter;
use byo::memory::{self, Stash};
use byo::mime::{self, TEXT};
use byo::parser::parse;
use byo::protocol::{Command, Prop, ResponseKind};
use byo::scanner::{Handler, Scanner};
use byo::{ByteStr, byo_write};

/// What is larger is a file.
const SMALL: usize = 64 * 1024;

/// The most that goes through the pipes.
const MAX_INLINE: u64 = 32 * 1024 * 1024;

/// What is in memory and larger goes to a disk.
const MAX_IN_MEMORY: u64 = 64 * 1024 * 1024;

/// How many types of one thing are kept.
const MAX_TYPES: usize = 32;

/// The orchestrator removes what a process had, and then the process itself. If there is
/// more time between them, it has cleared its clipboard before.
const ENDING: Duration = Duration::from_millis(200);

fn prop<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

fn flag(props: &[Prop], name: &str) -> bool {
    props.iter().any(|p| match p {
        Prop::Boolean { key } => key == name,
        Prop::Value { key, value } => key == name && value != "false",
        Prop::Remove { .. } => false,
    })
}

fn types_of(props: &[Prop]) -> Vec<String> {
    let types = prop(props, "types").unwrap_or_default().split(',');
    let types = types.map(str::trim).filter(|t| !t.is_empty());
    types.map(str::to_owned).collect()
}

enum Data {
    Text(String),
    File(File),
}

/// A clipboard or an item in it.
struct Thing {
    id: String,
    name: Option<String>,
    types: Vec<String>,
    /// What we have of it.
    data: Vec<(String, Data)>,
}

impl Thing {
    fn new(id: &str, props: &[Prop]) -> Self {
        Self {
            id: id.to_owned(),
            name: prop(props, "name").map(str::to_owned),
            types: types_of(props),
            data: Vec::new(),
        }
    }

    /// The types that are worth having, each by one name only.
    fn all_types(&self) -> Vec<&str> {
        let mut all: Vec<&str> = Vec::new();
        for kind in &self.types {
            let is_data = kind.contains('/') || mime::is_text(kind);
            if is_data && !all.iter().any(|k| mime::is_same(k, kind)) {
                let name = mime::names(kind).first().copied().unwrap_or(kind);
                all.extend(mime::choose(&self.types, name));
            }
        }
        all.truncate(MAX_TYPES);
        all
    }

    fn props(&self) -> Vec<Prop> {
        let types: Vec<_> = self.data.iter().map(|(kind, _)| kind.as_str()).collect();
        let mut props = vec![Prop::val("types", types.join(","))];
        props.extend(self.name.clone().map(|name| Prop::val("name", name)));
        props
    }
}

/// What someone has copied. The first thing is the clipboard itself.
struct Copy {
    things: Vec<Thing>,
    is_leaving: bool,
    /// When it went away, unless it is still there.
    gone: Option<Instant>,
}

/// What we have asked for.
struct Asked {
    seat: String,
    thing: String,
    kind: String,
    is_inline: bool,
}

struct Keeper {
    out: Box<dyn Write>,
    client: String,
    /// What others have copied, by seat.
    copies: HashMap<String, Copy>,
    /// What we offer, by seat.
    kept: HashMap<String, Vec<Thing>>,
    asked: HashMap<u64, Asked>,
    next: u64,
    /// The objects around what comes next.
    parents: Vec<String>,
    last: String,
}

impl Handler for Keeper {
    fn on_byo(&mut self, payload: &[u8]) {
        let commands = std::str::from_utf8(payload)
            .map_err(|e| e.to_string())
            .and_then(|p| parse(p).map_err(|e| e.to_string()));
        match commands {
            Ok(commands) => {
                for command in commands {
                    if let Err(e) = self.command(command) {
                        tracing::warn!("can't write: {e}");
                    }
                }
            }
            Err(e) => tracing::warn!("can't parse: {e}"),
        }
    }
}

impl Keeper {
    fn new(out: impl Write + 'static, client: String) -> Self {
        Self {
            out: Box::new(out),
            client,
            copies: HashMap::new(),
            kept: HashMap::new(),
            asked: HashMap::new(),
            next: 0,
            parents: Vec::new(),
            last: String::new(),
        }
    }

    fn seat_of(&self, id: &str) -> Option<String> {
        let mut copies = self.copies.iter();
        let copy = copies.find(|(_, c)| c.things.iter().any(|t| t.id == id));
        copy.map(|(seat, _)| seat.clone())
    }

    fn command(&mut self, command: Command) -> io::Result<()> {
        match command {
            Command::Push { .. } => self.parents.push(self.last.clone()),
            Command::Pop => drop(self.parents.pop()),
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                self.last = id.to_string();
                let is_own = id.split_once(':').is_some_and(|(c, _)| c == self.client);
                if !is_own && !flag(&props, "primary") {
                    return self.copied(&id, &props);
                }
            }
            Command::Upsert { kind, id, props } if kind == "clipboard-item" => {
                self.last = id.to_string();
                let seat = self.parents.last().and_then(|p| self.seat_of(p));
                if let Some(copy) = seat.and_then(|s| self.copies.get_mut(&s)) {
                    copy.things.retain(|t| *t.id != *id);
                    copy.things.push(Thing::new(&id, &props));
                }
            }
            Command::Patch { kind, id, props } if kind == "clipboard" => {
                self.last = id.to_string();
                let seat = self.seat_of(&id).filter(|_| flag(&props, "leaving"));
                if let Some(seat) = seat {
                    return self.take_all(&seat);
                }
            }
            Command::Destroy { kind, id } if kind == "clipboard" => return self.gone(&id),
            Command::Destroy { kind, id } if kind == "process" => {
                let name = id.split_once(':').map_or(id.as_ref(), |(_, name)| name);
                return self.ended(name);
            }
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } if kind == "paste" => return self.pasted(seq, &props),
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(ByteStr::as_ref).unwrap_or_default();
                let answer = match kind.as_str() {
                    "paste" => self.paste(target, &props),
                    _ => vec![Prop::val("error", "unhandled")],
                };
                let mut em = Emitter::new(&mut self.out);
                return em.frame(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event { kind, seq, .. } => {
                let kind = kind.as_str();
                let mut em = Emitter::new(&mut self.out);
                return em.frame(|em| byo_write!(em, !ack {kind} {seq} handled=false));
            }
            _ => {}
        }
        Ok(())
    }

    /// Someone has copied something. What we have is old then.
    fn copied(&mut self, id: &str, props: &[Prop]) -> io::Result<()> {
        let seat = prop(props, "seat").unwrap_or_default().to_owned();
        self.asked.retain(|_, a| a.seat != seat);
        self.copies.remove(&seat);
        if let Some(old) = self.kept.remove(&seat) {
            let mut em = Emitter::new(&mut self.out);
            em.frame(|em| em.destroy("clipboard", &old[0].id))?;
        }
        if flag(props, "secret") {
            return Ok(());
        }
        let thing = Thing::new(id, props);
        // Not everyone says so before they end.
        let text = mime::choose(&thing.types, TEXT).map(str::to_owned);
        let copy = Copy {
            things: vec![thing],
            is_leaving: false,
            gone: None,
        };
        self.copies.insert(seat.clone(), copy);
        if let Some(text) = text {
            self.ask(&seat, id, &text, false)?;
        }
        if flag(props, "leaving") {
            self.take_all(&seat)?;
        }
        Ok(())
    }

    fn ask(&mut self, seat: &str, thing: &str, kind: &str, is_inline: bool) -> io::Result<()> {
        let seq = self.next;
        self.next += 1;
        let asked = Asked {
            seat: seat.to_owned(),
            thing: thing.to_owned(),
            kind: kind.to_owned(),
            is_inline,
        };
        self.asked.insert(seq, asked);
        let mut em = Emitter::new(&mut self.out);
        em.frame(|em| byo_write!(em, ?paste {seq} {thing} type={kind} if is_inline { inline }))
    }

    /// The owner will end soon.
    fn take_all(&mut self, seat: &str) -> io::Result<()> {
        let Some(copy) = self.copies.get_mut(seat).filter(|c| !c.is_leaving) else {
            return Ok(());
        };
        copy.is_leaving = true;
        let mut missing = Vec::new();
        for thing in &copy.things {
            for kind in thing.all_types() {
                let is_asked = |a: &Asked| a.thing == thing.id && a.kind == kind;
                if !thing.data.iter().any(|(k, _)| k == kind) && !self.asked.values().any(is_asked)
                {
                    missing.push((thing.id.clone(), kind.to_owned()));
                }
            }
        }
        for (thing, kind) in missing {
            self.ask(seat, &thing, &kind, false)?;
        }
        self.offer_if_complete(seat)
    }

    fn pasted(&mut self, seq: u64, props: &[Prop]) -> io::Result<()> {
        let Some(asked) = self.asked.remove(&seq) else {
            return Ok(());
        };
        let data = match (
            prop(props, "path"),
            prop(props, "text"),
            prop(props, "data"),
        ) {
            (Some(path), ..) => match open(path) {
                Ok(file) => Some(Data::File(file)),
                Err(_) if !asked.is_inline => {
                    // It is on another machine.
                    return self.ask(&asked.seat, &asked.thing, &asked.kind, true);
                }
                Err(e) => {
                    tracing::warn!("can't read a clipboard: {e}");
                    None
                }
            },
            (_, Some(text), _) if text.len() <= SMALL => Some(Data::Text(text.to_owned())),
            (_, Some(text), _) => stash(text.as_bytes()),
            (.., Some(data)) => BASE64.decode(data).ok().and_then(|data| stash(&data)),
            _ => None,
        };
        let copy = self.copies.get_mut(&asked.seat);
        let mut things = copy.into_iter().flat_map(|c| &mut c.things);
        let thing = things.find(|t| t.id == asked.thing);
        // Pixels are nothing without what describes them.
        let data = data.filter(|_| asked.kind != mime::PIXELS);
        if let (Some(thing), Some(data)) = (thing, data) {
            thing.data.push((asked.kind, data));
        }
        self.offer_if_complete(&asked.seat)
    }

    fn offer_if_complete(&mut self, seat: &str) -> io::Result<()> {
        let is_leaving = self.copies.get(seat).is_some_and(|c| c.is_leaving);
        match is_leaving && !self.asked.values().any(|a| a.seat == seat) {
            true => self.offer(seat),
            false => Ok(()),
        }
    }

    /// Offer what we have in place of the one who has copied it.
    fn offer(&mut self, seat: &str) -> io::Result<()> {
        self.asked.retain(|_, a| a.seat != seat);
        let Some(copy) = self.copies.remove(seat) else {
            return Ok(());
        };
        let mut things = copy.things;
        // In the order in which they were offered, which is that of how good they are.
        for thing in &mut things {
            let types = std::mem::take(&mut thing.types);
            let place = |k: &str| types.iter().position(|t| t == k);
            thing.data.sort_by_key(|(kind, _)| place(kind));
        }
        if things.iter().all(|t| t.data.is_empty()) {
            return Ok(());
        }
        let id = format!("kept{}", self.next);
        self.next += 1;
        for (i, thing) in things.iter_mut().enumerate() {
            thing.id = match i {
                0 => id.clone(),
                _ => format!("{id}-{i}"),
            };
        }
        let mut props = things[0].props();
        props.push(Prop::val("seat", seat.to_owned()));
        Emitter::new(&mut self.out).frame(|em| {
            em.upsert_with("clipboard", &id, &props, |em| {
                things[1..]
                    .iter()
                    .try_for_each(|t| em.upsert("clipboard-item", &t.id, &t.props()))
            })
        })?;
        self.kept.insert(seat.to_owned(), things);
        Ok(())
    }

    fn gone(&mut self, id: &str) -> io::Result<()> {
        let is_it = |c: &&mut Copy| c.things[0].id == id;
        let mut copies = self.copies.iter_mut();
        let Some((seat, copy)) = copies.find(|(_, c)| is_it(c)) else {
            return Ok(());
        };
        if copy.is_leaving {
            let seat = seat.clone();
            return self.offer(&seat);
        }
        copy.gone = Some(Instant::now());
        Ok(())
    }

    /// A process has ended. What it had is gone already.
    fn ended(&mut self, name: &str) -> io::Result<()> {
        let is_from = |c: &Copy| {
            let owner = c.things[0].id.split_once(':').map(|(owner, _)| owner);
            owner == Some(name) && c.gone.is_some_and(|gone| gone.elapsed() < ENDING)
        };
        let seats = self.copies.iter().filter(|(_, c)| is_from(c));
        let seats: Vec<_> = seats.map(|(seat, _)| seat.clone()).collect();
        for seat in seats {
            self.offer(&seat)?;
        }
        self.copies.retain(|_, c| c.gone.is_none());
        Ok(())
    }

    /// Someone wants what we have.
    fn paste(&mut self, id: &str, props: &[Prop]) -> Vec<Prop> {
        let id = id.split_once(':').map_or(id, |(_, id)| id);
        let error = |error: &str| vec![Prop::val("error", error.to_owned())];
        let mut things = self.kept.values_mut().flatten();
        let Some(thing) = things.find(|t| t.id == id) else {
            return error("no-such-type");
        };
        let types: Vec<_> = thing.data.iter().map(|(kind, _)| kind.clone()).collect();
        let kind = mime::choose(&types, prop(props, "type").unwrap_or("*/*"));
        let Some((kind, data)) = thing
            .data
            .iter_mut()
            .find(|(k, _)| Some(k.as_str()) == kind)
        else {
            return error("no-such-type");
        };
        let content = match data {
            Data::Text(text) => Prop::val("text", text.clone()),
            Data::File(file) if !flag(props, "inline") => Prop::val("path", memory::path_of(file)),
            Data::File(file) => match memory::read(&memory::path_of(file), MAX_INLINE) {
                Ok(data) => match String::from_utf8(data) {
                    Ok(text) if kind.starts_with("text/") => Prop::val("text", text),
                    Ok(text) => Prop::val("data", BASE64.encode(text)),
                    Err(e) => Prop::val("data", BASE64.encode(e.as_bytes())),
                },
                Err(_) => return error("too-large"),
            },
        };
        vec![Prop::val("type", kind.clone()), content]
    }
}

/// It stays even if the owner closes it. What takes much memory goes to a disk.
fn open(path: &str) -> io::Result<File> {
    let mut file = memory::open(path)?;
    let is_large = file.metadata()?.len() > MAX_IN_MEMORY;
    let is_in_memory = || {
        let target = std::fs::read_link(memory::path_of(&file));
        target.is_ok_and(|t| t.to_string_lossy().starts_with("/memfd:"))
    };
    if is_large && is_in_memory() {
        let mut stash = Stash::new()?;
        io::copy(&mut file, &mut stash)?;
        return stash.into_file();
    }
    Ok(file)
}

fn stash(data: &[u8]) -> Option<Data> {
    let file = Stash::new().and_then(|mut stash| {
        stash.write_all(data)?;
        stash.into_file()
    });
    match file {
        Ok(file) => Some(Data::File(file)),
        Err(e) => {
            tracing::warn!("can't keep a clipboard: {e}");
            None
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "clipboard".into());
    let mut keeper = Keeper::new(io::stdout(), client);
    Emitter::new(io::stdout())
        .frame(|em| em.observe_many(&["clipboard", "clipboard-item", "process"]))
        .expect("can't write to stdout");

    let mut scanner = Scanner::new();
    let mut buffer = [0u8; 65536];
    loop {
        match io::stdin().lock().read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => scanner.feed(&buffer[..n], &mut keeper),
            Err(e) => {
                tracing::warn!("can't read stdin: {e}");
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests;
