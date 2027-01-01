//! In front of the compositor of a session, which can be another one at any time: one here, or that of whoever looks. For everyone
//! else, it is always the same one, as if it had only become slow for a moment.
//!
//! The orchestrator tells a new one everything that there is. What only the old one knew is kept here: where things are scrolled
//! to, what has the focus, and what terminals show. If there is none at all, programs aren't left waiting, and terminals go on.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use byo::protocol::PragmaKind;
use byo::{ByteStr, Command, EventKind, MessageKind, Prop, RequestKind, ResponseKind};
use byo_kit::out::val;
use byo_kit::props::get;

use crate::parts::Part;

/// Numbers of our own requests, which are far away from those of the compositor
const OWN: u64 = 1 << 40;

/// An object that never exists. Whoever asks for it hears from the orchestrator that nobody can answer, after everything before.
const NOWHERE: &str = "nowhere:nothing";

/// What a terminal keeps of what was written to it, in base64
const MOST_WRITTEN: usize = 1 << 20;
const MOST_TERMINALS: usize = 64;
const MOST_SCROLLED: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// There is no compositor.
    Empty,
    /// One is there, but what comes now was still for the one before.
    Clearing,
    /// It hasn't said yet what it wants to have.
    New,
    /// It gets everything.
    Filling,
    There,
}

/// What a terminal shows
#[derive(Default)]
struct Written {
    data: Vec<ByteStr>,
    length: usize,
    used: u64,
}

#[derive(Default)]
pub struct Reply {
    /// For the compositor
    pub on: Vec<Part>,
    /// For the orchestrator
    pub back: Vec<Part>,
}

pub struct Keeper {
    stage: Stage,
    next: u64,
    /// The number of the request whose answer says that something is over
    barrier: u64,
    /// What the new one says before it may say anything
    held: Vec<Part>,
    observed: BTreeSet<String>,
    /// What the compositor was asked and hasn't answered
    asked: HashSet<(String, u64)>,
    /// Our own requests to it, and the terminal that each is about
    writes: HashMap<u64, String>,
    /// Objects at the top level that it has made, and the types
    made: BTreeMap<String, ByteStr>,
    /// Those of one before that it hasn't made yet
    stale: BTreeMap<String, ByteStr>,
    focus: BTreeMap<String, ByteStr>,
    /// What a pointer is over, by its ID, with what was said about it
    entered: BTreeMap<String, Vec<Prop>>,
    scrolled: HashMap<String, Vec<Prop>>,
    terminals: HashMap<String, Written>,
}

impl Default for Keeper {
    fn default() -> Self {
        Self {
            stage: Stage::Empty,
            next: OWN,
            barrier: 0,
            held: Vec::new(),
            observed: BTreeSet::new(),
            asked: HashSet::new(),
            writes: HashMap::new(),
            made: BTreeMap::new(),
            stale: BTreeMap::new(),
            focus: BTreeMap::new(),
            entered: BTreeMap::new(),
            scrolled: HashMap::new(),
            terminals: HashMap::new(),
        }
    }
}

fn request(kind: &str, seq: u64, target: &str, props: Vec<Prop>) -> Command {
    Command::Request {
        kind: RequestKind::Other(kind.to_owned().into()),
        seq,
        targets: vec![target.to_owned().into()],
        props,
    }
}

fn response(kind: &str, seq: u64, props: Vec<Prop>) -> Command {
    Command::Response {
        kind: ResponseKind::Other(kind.to_owned().into()),
        seq,
        props,
        body: None,
    }
}

fn message(kind: MessageKind, target: ByteStr, props: Vec<Prop>) -> Command {
    Command::Message {
        kind,
        target,
        props,
        body: None,
    }
}

impl Keeper {
    pub fn is_empty(&self) -> bool {
        self.stage == Stage::Empty
    }

    /// Another compositor is there from now on, instead of the one before.
    pub fn enter(&mut self) -> Vec<Part> {
        let mut back = self.leave();
        self.stage = Stage::Clearing;
        self.stale.append(&mut self.made);
        back.push(self.ask());
        back
    }

    /// The compositor is gone.
    pub fn leave(&mut self) -> Vec<Part> {
        self.stage = Stage::Empty;
        self.held.clear();
        self.writes.clear();
        let mut back = Vec::new();
        for (kind, seq) in std::mem::take(&mut self.asked) {
            back.push(response(&kind, seq, vec![val("error", "unhandled")]));
        }
        // Otherwise, whatever it was over would look like that until it comes back.
        for (id, props) in std::mem::take(&mut self.entered) {
            self.next += 1;
            back.push(Command::Event {
                kind: EventKind::PointerLeave,
                seq: self.next,
                id: id.into(),
                props,
            });
        }
        let observed = std::mem::take(&mut self.observed);
        if !observed.is_empty() {
            let types = observed.into_iter().map(ByteStr::from).collect();
            back.push(Command::Pragma(PragmaKind::Unobserve(types)));
        }
        match back.is_empty() {
            true => Vec::new(),
            false => vec![Part::Commands(back)],
        }
    }

    /// Ask something that is answered after everything that is on its way now.
    fn ask(&mut self) -> Part {
        self.next += 1;
        self.barrier = self.next;
        Part::Commands(vec![request("measure", self.barrier, NOWHERE, Vec::new())])
    }

    // -- From the orchestrator --------------------------------------------------------

    pub fn from_orchestrator(&mut self, parts: Vec<Part>) -> Reply {
        let mut reply = Reply::default();
        for part in parts {
            let commands = match part {
                Part::Commands(commands) => commands,
                other => {
                    if self.is_open() {
                        reply.on.push(other);
                    }
                    continue;
                }
            };
            let mut on = Vec::with_capacity(commands.len());
            let mut back = Vec::new();
            for command in commands {
                self.hear(command, &mut on, &mut back, &mut reply);
            }
            if !on.is_empty() {
                reply.on.push(Part::Commands(on));
            }
            if !back.is_empty() {
                reply.back.push(Part::Commands(back));
            }
        }
        reply
    }

    fn is_open(&self) -> bool {
        matches!(self.stage, Stage::New | Stage::Filling | Stage::There)
    }

    fn hear(
        &mut self,
        command: Command,
        on: &mut Vec<Command>,
        back: &mut Vec<Command>,
        reply: &mut Reply,
    ) {
        match &command {
            // The compositor may be far away, and it is only us that has to respond.
            Command::Event { kind, seq, .. } if kind.as_str() == "ping" => {
                return back.push(Command::Ack {
                    kind: kind.clone(),
                    seq: *seq,
                    props: Vec::new(),
                });
            }
            Command::Response { seq, .. } if *seq > OWN => {
                if *seq == self.barrier {
                    self.passed(on, reply);
                }
                return;
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let is_write = kind.as_str() == "write";
                if let (true, Some(target), Some(data)) =
                    (is_write, targets.first(), value(props, "data"))
                {
                    self.write(target, data);
                }
                // Whoever asks when to draw next draws nothing for as long as nobody can see it.
                let can_wait = kind.as_str() == "frame";
                if !self.is_open() && !can_wait {
                    let error = (!is_write).then(|| val("error", "unhandled"));
                    let answer = response(kind.as_str(), *seq, error.into_iter().collect());
                    return back.push(answer);
                }
                let is_new = self.asked.insert((kind.as_str().to_owned(), *seq));
                debug_assert!(is_new, "numbers are only used once");
            }
            Command::Event { kind, seq, .. } if !self.is_open() => {
                return back.push(Command::Ack {
                    kind: kind.clone(),
                    seq: *seq,
                    props: vec![val("handled", "false")],
                });
            }
            Command::Message {
                kind: MessageKind::Focus,
                target,
                props,
                ..
            } if !self.is_open() && !props.iter().any(|p| p.key() == "inside") => {
                let seat = get(props, "seat").unwrap_or_default().to_owned();
                self.focus.insert(seat, target.clone());
            }
            Command::Destroy { id, .. } => {
                self.entered.remove(&**id);
                self.scrolled.remove(&**id);
                self.terminals.remove(&**id);
            }
            _ => {}
        }
        if self.is_open() {
            on.push(command);
        }
    }

    /// Everything before our question is over.
    fn passed(&mut self, on: &mut Vec<Command>, reply: &mut Reply) {
        match self.stage {
            Stage::Clearing => {
                self.stage = Stage::New;
                let held = std::mem::take(&mut self.held);
                let said = self.from_compositor(held);
                reply.back.extend(said);
            }
            Stage::Filling => {
                self.stage = Stage::There;
                self.restore(on);
            }
            _ => {}
        }
    }

    /// Tell a new one what the one before knew.
    fn restore(&mut self, on: &mut Vec<Command>) {
        let mut ids: Vec<&String> = self.terminals.keys().collect();
        ids.sort();
        for id in ids {
            for data in &self.terminals[id].data {
                self.next += 1;
                self.writes.insert(self.next, id.clone());
                let data = vec![Prop::val("data", data.clone())];
                on.push(request("write", self.next, id, data));
            }
        }
        for (id, props) in &self.scrolled {
            let id = id.clone().into();
            on.push(message(MessageKind::ScrollTo, id, props.clone()));
        }
        for (seat, id) in &self.focus {
            let seat = (!seat.is_empty()).then(|| val("seat", seat.as_str()));
            let seat = seat.into_iter().collect();
            on.push(message(MessageKind::Focus, id.clone(), seat));
        }
    }

    fn write(&mut self, id: &str, data: &ByteStr) {
        let used = self.next;
        self.next += 1;
        if !self.terminals.contains_key(id) && self.terminals.len() >= MOST_TERMINALS {
            let oldest = self.terminals.iter().min_by_key(|(_, t)| t.used);
            if let Some(oldest) = oldest.map(|(id, _)| id.clone()) {
                self.terminals.remove(&oldest);
            }
        }
        let terminal = self.terminals.entry(id.to_owned()).or_default();
        terminal.used = used;
        terminal.length += data.len();
        terminal.data.push(data.clone());
        // Not each time, as that moves everything
        if terminal.length > 2 * MOST_WRITTEN {
            let mut end = 0;
            while terminal.length > MOST_WRITTEN && end + 1 < terminal.data.len() {
                terminal.length -= terminal.data[end].len();
                end += 1;
            }
            terminal.data.drain(..end);
        }
    }

    // -- From the compositor ----------------------------------------------------------

    pub fn from_compositor(&mut self, parts: Vec<Part>) -> Vec<Part> {
        match self.stage {
            Stage::Empty => return Vec::new(),
            Stage::Clearing => {
                self.held.extend(parts);
                return Vec::new();
            }
            _ => {}
        }
        let mut all = Vec::with_capacity(parts.len());
        for part in parts {
            let Part::Commands(commands) = part else {
                all.push(part);
                continue;
            };
            let mut depth = 0;
            let mut gone = Vec::new();
            let mut commands = commands;
            commands.retain(|command| self.says(command, &mut depth, &mut gone));
            commands.extend(gone);
            if !commands.is_empty() {
                all.push(Part::Commands(commands));
            }
            if self.stage == Stage::New && !self.observed.is_empty() {
                self.stage = Stage::Filling;
                all.push(self.ask());
            }
        }
        all
    }

    /// Returns whether others have to hear it.
    fn says(&mut self, command: &Command, depth: &mut usize, gone: &mut Vec<Command>) -> bool {
        match command {
            Command::Push { .. } => *depth += 1,
            Command::Pop => *depth = depth.saturating_sub(1),
            Command::Pragma(PragmaKind::Observe(types)) => {
                self.observed.extend(types.iter().map(ToString::to_string));
            }
            Command::Pragma(PragmaKind::Unobserve(types)) => {
                self.observed.retain(|o| !types.iter().any(|t| **t == **o));
            }
            Command::Upsert { kind, id, .. } if *depth == 0 => {
                self.stale.remove(&**id);
                self.made.insert(id.to_string(), kind.clone());
                // Now it has all that one can see, so that nothing has to move away from what isn't there any more.
                if &**kind == "screen" {
                    for (id, kind) in std::mem::take(&mut self.stale) {
                        let id = id.into();
                        gone.push(Command::Destroy { kind, id });
                    }
                }
            }
            Command::Destroy { id, .. } => {
                self.made.remove(&**id);
            }
            Command::Response { kind, seq, .. } => {
                if self.writes.remove(seq).is_some() {
                    return false;
                }
                // One before may have been asked, and that is answered already.
                return self.asked.remove(&(kind.as_str().to_owned(), *seq))
                    || kind.as_str() == "expand";
            }
            Command::Event {
                kind, id, props, ..
            } => {
                let is_again = self.writes.values().any(|t| **t == **id);
                // Programs have had these answers, and what they wanted, a long time ago.
                if is_again && matches!(kind.as_str(), "reply" | "bell" | "copy") {
                    return false;
                }
                self.event(kind, id, props);
            }
            _ => {}
        }
        true
    }

    fn event(&mut self, kind: &EventKind, id: &ByteStr, props: &[Prop]) {
        let seat = || get(props, "seat").unwrap_or_default().to_owned();
        match kind {
            // An input method gets the same, and says what it is about.
            EventKind::Focus => {
                let target = value(props, "target").unwrap_or(id);
                self.focus.insert(seat(), target.clone());
            }
            EventKind::Blur => {
                let target = value(props, "target").unwrap_or(id);
                let seat = seat();
                if self.focus.get(&seat) == Some(target) {
                    self.focus.remove(&seat);
                }
            }
            EventKind::PointerEnter => {
                self.entered.insert(id.to_string(), props.to_vec());
            }
            EventKind::PointerLeave => {
                self.entered.remove(&**id);
            }
            EventKind::Scroll => {
                let side = |name, to| Some(val(to, get(props, name)?));
                let to = side("scroll-x", "x").zip(side("scroll-y", "y"));
                let is_known = self.scrolled.contains_key(&**id);
                if let Some((x, y)) = to
                    && (is_known || self.scrolled.len() < MOST_SCROLLED)
                {
                    self.scrolled.insert(id.to_string(), vec![x, y]);
                }
            }
            _ => {}
        }
    }
}

fn value<'a>(props: &'a [Prop], name: &str) -> Option<&'a ByteStr> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if &**key == name => Some(value),
        _ => None,
    })
}
