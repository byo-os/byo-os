//! Whoever has copied something keeps the data until someone wants it. When they end, this
//! takes over. See `system/compositor/CLIPBOARD.md`.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write as _};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::ByteStr;
use byo::memory::{self, Stash};
use byo::mime::{self, TEXT};
use byo::protocol::{Command, Prop, ResponseKind};
use byo_kit::objects::{local, owner};
use byo_kit::out::SharedOut;

use crate::history::{Form, is_secret};

/// What is larger is a file.
pub const SMALL: usize = 64 * 1024;

/// The most that goes through the pipes.
pub const MAX_INLINE: u64 = 32 * 1024 * 1024;

/// What is in memory and larger goes to a disk.
const MAX_IN_MEMORY: u64 = 64 * 1024 * 1024;

/// How many types of one thing are kept.
const MAX_TYPES: usize = 32;

/// The orchestrator removes what a process had, and then the process itself. If there is
/// more time between them, it has cleared its clipboard before.
const ENDING: Duration = Duration::from_millis(200);

pub fn prop<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

pub fn flag(props: &[Prop], name: &str) -> bool {
    props.iter().any(|p| match p {
        Prop::Boolean { key } => key == name,
        Prop::Value { key, value } => key == name && value != "false",
        Prop::Remove { .. } => false,
    })
}

pub fn types_of(props: &[Prop]) -> Vec<String> {
    let types = prop(props, "types").unwrap_or_default().split(',');
    let types = types.map(str::trim).filter(|t| !t.is_empty());
    types.map(str::to_owned).collect()
}

pub enum Data {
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

/// What was copied here before something of another device. It comes back when that is gone.
struct Aside {
    /// The object of the other device
    of: String,
    things: Vec<Thing>,
}

pub struct Keeper {
    out: SharedOut,
    client: String,
    /// What others have copied, by seat.
    copies: HashMap<String, Copy>,
    /// What we offer, by seat.
    kept: HashMap<String, Vec<Thing>>,
    aside: HashMap<String, Aside>,
    /// The `?keep` that aren't answered yet
    keeping: Vec<u64>,
    asked: HashMap<u64, Asked>,
    next: u64,
    /// The objects around what comes next.
    parents: Vec<String>,
    last: String,
}

impl Keeper {
    pub fn new(out: SharedOut, client: String) -> Self {
        Self {
            out,
            client,
            copies: HashMap::new(),
            kept: HashMap::new(),
            aside: HashMap::new(),
            keeping: Vec::new(),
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

    pub fn command(&mut self, command: Command) {
        match command {
            Command::Push { .. } => self.parents.push(self.last.clone()),
            Command::Pop => drop(self.parents.pop()),
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                self.last = id.to_string();
                let is_own = owner(&id) == self.client;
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
                return self.ended(local(&id));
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
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            _ => {}
        }
    }

    /// Someone has copied something. What we have is old then.
    fn copied(&mut self, id: &str, props: &[Prop]) {
        let seat = prop(props, "seat").unwrap_or_default().to_owned();
        if flag(props, "remote") {
            return self.covered(id, seat);
        }
        self.aside.remove(&seat);
        self.asked.retain(|_, a| a.seat != seat);
        self.copies.remove(&seat);
        if let Some(old) = self.kept.remove(&seat) {
            self.out.batch(|em| em.destroy("clipboard", &old[0].id));
        }
        if flag(props, "secret") || is_secret(&types_of(props)) {
            return;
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
            self.ask(&seat, id, &text, false);
        }
        if flag(props, "leaving") {
            self.take_all(&seat);
        }
    }

    /// Something of another device is there now. It isn't asked for its data, as it only sends that if someone pastes it.
    fn covered(&mut self, id: &str, seat: String) {
        self.asked.retain(|_, a| a.seat != seat);
        let copy = self.copies.remove(&seat).filter(|c| c.gone.is_none());
        let kept = self.kept.remove(&seat);
        if let Some(old) = &kept {
            self.out.batch(|em| em.destroy("clipboard", &old[0].id));
        }
        let of = id.to_owned();
        if let Some(things) = copy.map(|c| c.things).or(kept) {
            self.aside.insert(seat, Aside { of, things });
        } else if let Some(aside) = self.aside.get_mut(&seat) {
            // It is there instead of an older one, also from another device.
            aside.of = of;
        }
        self.answer_keeping();
    }

    /// `?keep`: something of another device is about to come. Get all of what was copied here first, as its app may take it
    /// away then.
    pub fn keep(&mut self, seq: u64) {
        self.keeping.push(seq);
        let copies = self.copies.iter().filter(|(_, c)| c.gone.is_none());
        let seats: Vec<_> = copies.map(|(seat, _)| seat.clone()).collect();
        seats.iter().for_each(|seat| self.ask_for_all(seat));
        self.answer_keeping();
    }

    fn answer_keeping(&mut self) {
        if self.asked.is_empty() {
            for seq in std::mem::take(&mut self.keeping) {
                self.out.batch(|em| em.response("keep", seq, &[]));
            }
        }
    }

    /// Offer something in place of what was copied there last. Returns what the object is called.
    pub fn put(&mut self, seat: &str, forms: Vec<Form>) -> Option<String> {
        self.aside.remove(seat);
        self.asked.retain(|_, a| a.seat != seat);
        self.copies.remove(seat);
        let data = |form: Form| match String::from_utf8(form.data) {
            Ok(text) if mime::is_text(&form.kind) && text.len() <= SMALL => {
                Some((form.kind, Data::Text(text)))
            }
            Ok(text) => Some((form.kind, stash(text.as_bytes())?)),
            Err(e) => Some((form.kind, stash(e.as_bytes())?)),
        };
        let thing = Thing {
            id: format!("kept{}", self.next),
            name: None,
            types: Vec::new(),
            data: forms.into_iter().filter_map(data).collect(),
        };
        self.next += 1;
        if thing.data.is_empty() {
            return None;
        }
        let id = thing.id.clone();
        let mut props = thing.props();
        #[cfg(target_os = "wasi")]
        if let Some((_, Data::Text(text))) = thing.data.iter().find(|(kind, _)| kind == mime::TEXT)
        {
            props.push(Prop::val("text", text.as_str()));
        }
        props.push(Prop::val("seat", seat.to_owned()));
        let old = self.kept.insert(seat.to_owned(), vec![thing]);
        self.out.batch(|em| {
            em.upsert("clipboard", &id, &props)?;
            match old {
                Some(old) => em.destroy("clipboard", &old[0].id),
                None => Ok(()),
            }
        });
        Some(id)
    }

    fn ask(&mut self, seat: &str, thing: &str, kind: &str, is_inline: bool) {
        let seq = self.next;
        self.next += 1;
        let asked = Asked {
            seat: seat.to_owned(),
            thing: thing.to_owned(),
            kind: kind.to_owned(),
            is_inline,
        };
        self.asked.insert(seq, asked);
        let mut props = vec![Prop::val("type", kind)];
        props.extend(is_inline.then(|| Prop::flag("inline")));
        self.out.batch(|em| em.request("paste", seq, thing, &props));
    }

    /// The owner will end soon.
    fn take_all(&mut self, seat: &str) {
        let Some(copy) = self.copies.get_mut(seat).filter(|c| !c.is_leaving) else {
            return;
        };
        copy.is_leaving = true;
        self.ask_for_all(seat);
        self.offer_if_complete(seat);
    }

    /// Ask for what we don't have yet.
    fn ask_for_all(&mut self, seat: &str) {
        let Some(copy) = self.copies.get(seat) else {
            return;
        };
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
            self.ask(seat, &thing, &kind, false);
        }
    }

    fn pasted(&mut self, seq: u64, props: &[Prop]) {
        let Some(asked) = self.asked.remove(&seq) else {
            return;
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
        self.offer_if_complete(&asked.seat);
        self.answer_keeping();
    }

    fn offer_if_complete(&mut self, seat: &str) {
        let is_leaving = self.copies.get(seat).is_some_and(|c| c.is_leaving);
        if is_leaving && !self.asked.values().any(|a| a.seat == seat) {
            self.offer(seat);
        }
    }

    /// Offer what we have in place of the one who has copied it.
    fn offer(&mut self, seat: &str) {
        self.asked.retain(|_, a| a.seat != seat);
        let Some(copy) = self.copies.remove(seat) else {
            return;
        };
        self.offer_things(seat, copy.things);
    }

    /// They aren't new, so others that have a copy already don't need another one.
    fn offer_things(&mut self, seat: &str, mut things: Vec<Thing>) {
        // In the order in which they were offered, which is that of how good they are.
        for thing in &mut things {
            let types = std::mem::take(&mut thing.types);
            let place = |k: &str| types.iter().position(|t| t == k);
            thing.data.sort_by_key(|(kind, _)| place(kind));
        }
        if things.iter().all(|t| t.data.is_empty()) {
            return;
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
        props.extend([Prop::val("seat", seat.to_owned()), Prop::flag("again")]);
        self.out.batch(|em| {
            em.upsert_with("clipboard", &id, &props, |em| {
                things[1..]
                    .iter()
                    .try_for_each(|t| em.upsert("clipboard-item", &t.id, &t.props()))
            })
        });
        self.kept.insert(seat.to_owned(), things);
    }

    fn gone(&mut self, id: &str) {
        let mut aside = self.aside.iter();
        let back = aside.find(|(_, a)| a.of == id).map(|(s, _)| s.clone());
        if let Some((seat, aside)) = back.and_then(|s| self.aside.remove_entry(&s)) {
            return self.offer_things(&seat, aside.things);
        }
        let is_it = |c: &&mut Copy| c.things[0].id == id;
        let mut copies = self.copies.iter_mut();
        let Some((seat, copy)) = copies.find(|(_, c)| is_it(c)) else {
            return;
        };
        if copy.is_leaving {
            let seat = seat.clone();
            return self.offer(&seat);
        }
        copy.gone = Some(Instant::now());
    }

    /// A process has ended. What it had is gone already.
    fn ended(&mut self, name: &str) {
        let is_from = |c: &Copy| {
            owner(&c.things[0].id) == name && c.gone.is_some_and(|gone| gone.elapsed() < ENDING)
        };
        let seats = self.copies.iter().filter(|(_, c)| is_from(c));
        let seats: Vec<_> = seats.map(|(seat, _)| seat.clone()).collect();
        for seat in seats {
            self.offer(&seat);
        }
        self.copies.retain(|_, c| c.gone.is_none());
    }

    /// Someone wants what we have.
    pub fn paste(&mut self, id: &str, props: &[Prop]) -> Vec<Prop> {
        let id = local(id);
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

pub fn stash(data: &[u8]) -> Option<Data> {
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

#[cfg(test)]
#[path = "keeper_tests.rs"]
mod tests;
