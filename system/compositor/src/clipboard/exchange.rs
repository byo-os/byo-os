//! What goes from one clipboard to the other, and when. How to get at the one outside is up to a [`Host`].
//!
//! From outside, only the types are told, and the data is read once someone pastes it. To the outside, the data goes
//! at once, as what is copied here should still be there after we have ended.

use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write as _;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use bevy::log::{debug, warn};
use byo::memory::{self, Stash};
use byo::mime::{self, TEXT};
use byo::{Command, Prop};

use crate::commands::prop_flag;
use crate::events::seat::SEAT;
use crate::io::StdoutEmitter;

pub const URIS: &str = "text/uri-list";
pub const HTML: &str = "text/html";
pub const PNG: &str = "image/png";
const JPEG: &str = "image/jpeg";

/// What goes from one side to the other, the best first
const KINDS: [&str; 6] = [URIS, HTML, "text/rtf", TEXT, PNG, JPEG];

/// What is larger is a file.
const SMALL: usize = 64 * 1024;

/// The most that goes from one side to the other, which has to go through the pipes for someone on another machine
const MOST: u64 = 32 * 1024 * 1024;

/// What was read is only read once if it isn't larger than this, as macOS may ask each time.
const KEPT: usize = 1024 * 1024;

/// How often to look whether someone has copied something outside while they use our window. Neither macOS nor all
/// others say so, and looking costs nothing.
const POLL: Duration = Duration::from_millis(500);

/// How long someone can take to say what they have copied
const SLOW: Duration = Duration::from_secs(10);

/// For how long a file stays open that someone was told about
const LENT: Duration = Duration::from_secs(10);

/// How long to wait for the settings. Without anyone who has them, it is shared.
const UNKNOWN: Duration = Duration::from_secs(3);

/// The object for the setting
const SETTING: &str = "share-clipboard";

/// The clipboard outside. Nothing here runs on the main thread.
pub trait Host {
    /// What the history calls it
    const NAME: &'static str;

    /// Another number each time that someone has copied something.
    fn count(&mut self) -> i64;

    /// What there is: MIME types, and other names that say something about it.
    fn types(&mut self) -> Vec<String>;

    /// The data of one of [`KINDS`].
    fn read(&mut self, kind: &str) -> Option<Vec<u8>>;

    /// Put this there instead of what there is. Returns whether that worked.
    fn write(&mut self, forms: &[Form]) -> bool;
}

/// The same thing in one type
pub struct Form {
    /// One of [`KINDS`]
    pub kind: &'static str,
    pub data: Vec<u8>,
}

impl Form {
    /// Enough to know it again
    fn mark(&self) -> Mark {
        let mut hasher = DefaultHasher::new();
        self.data.hash(&mut hasher);
        (self.kind, hasher.finish())
    }
}

type Mark = (&'static str, u64);

pub enum Input {
    Command(Command),
    /// Whether our window has the focus
    Focus(bool),
}

/// Something that was copied outside, as an object of ours
struct Offer {
    id: String,
    types: Vec<&'static str>,
    /// What was read of it already
    known: Vec<Form>,
}

/// Something that was copied here, of which not everything has arrived yet
struct Getting {
    from: String,
    waiting: Vec<Asked>,
    forms: Vec<Form>,
    until: Instant,
}

struct Asked {
    seq: u64,
    kind: &'static str,
    /// What the owner calls it
    name: String,
    is_inline: bool,
}

pub struct Exchange<H> {
    host: H,
    emitter: StdoutEmitter,
    /// Our seat, as others call it
    seat: String,
    is_on: bool,
    is_focused: bool,
    /// Nothing is shared before that, or `None` if it is time.
    starts: Option<Instant>,
    /// The number of what is outside, once we know about it
    seen: Option<i64>,
    /// What we have put there, for as long as it is there
    given: Vec<Mark>,
    offer: Option<Offer>,
    getting: Option<Getting>,
    lent: Vec<(Instant, File)>,
    next: u64,
    now: Instant,
}

/// Whether the exchange wants to know about it.
pub fn concerns(command: &Command) -> bool {
    match command {
        Command::Upsert { kind, .. } | Command::Destroy { kind, .. } => kind == "clipboard",
        Command::Request { kind, .. } => kind.as_str() == "paste",
        Command::Response { kind, .. } => kind.as_str() == "paste",
        Command::Event { kind, .. } => kind.as_str() == "change",
        _ => false,
    }
}

fn prop<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

fn owner(id: &str) -> &str {
    id.split_once(':').map_or("", |(owner, _)| owner)
}

/// What is worth taking of these: our name for it, and theirs. Files have pictures of what is in them, which nobody
/// wants outside, and one kind of picture is enough.
fn wanted(types: &[&str]) -> Vec<(&'static str, String)> {
    let mut all: Vec<(&str, String)> = Vec::new();
    for kind in KINDS {
        let has = |other: &str| all.iter().any(|(kind, _)| *kind == other);
        let is_more = matches!(kind, PNG | JPEG) && (has(URIS) || has(PNG));
        if let Some(name) = mime::choose(types, kind).filter(|_| !is_more) {
            all.push((kind, name.to_owned()));
        }
    }
    all
}

impl<H: Host> Exchange<H> {
    pub fn new(host: H, emitter: StdoutEmitter, client: String, now: Instant) -> Self {
        Self {
            host,
            emitter,
            seat: format!("{client}:{SEAT}"),
            is_on: true,
            is_focused: false,
            starts: Some(now + UNKNOWN),
            seen: None,
            given: Vec::new(),
            offer: None,
            getting: None,
            lent: Vec::new(),
            next: 0,
            now,
        }
    }

    pub fn start(&self) {
        let setting = [
            Prop::val("domain", "clipboard"),
            Prop::val("key", "share-with-host"),
            Prop::val("default", "true"),
        ];
        self.emitter.frame(|em| {
            em.observe("clipboard")?;
            em.upsert("setting", SETTING, &setting)
        });
    }

    /// How long nothing has to be done
    pub fn wait(&self) -> Duration {
        let looks = self.is_focused && self.is_on && self.starts.is_none();
        let looks = looks.then(|| self.now + POLL);
        let late = self.getting.as_ref().map(|g| g.until);
        let closes = self.lent.iter().map(|(until, _)| *until).min();
        let next = [self.starts, looks, late, closes];
        let next = next.into_iter().flatten().min();
        let next = next.unwrap_or(self.now + Duration::from_secs(3600));
        next.saturating_duration_since(Instant::now())
    }

    pub fn input(&mut self, input: Input, now: Instant) {
        self.now = now;
        match input {
            Input::Focus(is_focused) => self.is_focused = is_focused,
            Input::Command(command) => self.command(command),
        }
    }

    /// Do what it is time for.
    pub fn tick(&mut self, now: Instant) {
        self.now = now;
        self.lent.retain(|(until, _)| *until > now);
        if self.getting.as_ref().is_some_and(|g| g.until <= now) {
            self.finish();
        }
        if self.starts.is_some_and(|starts| starts <= now) {
            // What is outside comes first, as nobody has copied anything here yet, or we have crashed.
            self.starts = None;
            self.look();
        } else if self.is_focused && self.starts.is_none() {
            self.look();
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Upsert { id, props, .. } => self.copied(&id, &props),
            Command::Destroy { id, .. } => {
                if self.getting.as_ref().is_some_and(|g| *g.from == *id) {
                    self.getting = None;
                }
            }
            Command::Response { seq, props, .. } => self.pasted(seq, &props),
            Command::Request {
                seq,
                targets,
                props,
                ..
            } => {
                let target = targets.first().map(|t| local(t)).unwrap_or_default();
                let answer = self
                    .paste(target, &props)
                    .unwrap_or_else(|error| vec![Prop::val("error", error)]);
                self.emitter.frame(|em| em.response("paste", seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } if local(&id) == SETTING => {
                self.emitter.frame(|em| {
                    let handled = [Prop::val("handled", "true")];
                    em.ack(kind.as_str(), seq, &handled)
                });
                self.set_on(prop(&props, "value") != Some("false"));
            }
            _ => {}
        }
    }

    fn set_on(&mut self, is_on: bool) {
        if !is_on {
            self.withdraw();
            self.getting = None;
        } else if !self.is_on {
            self.seen = None;
        }
        self.is_on = is_on;
        self.starts = self.starts.map(|_| self.now);
    }

    // -- From outside ---------------------------------------------------------

    /// Someone may have copied something outside.
    fn look(&mut self) {
        if !self.is_on {
            return;
        }
        let count = Some(self.host.count());
        if count == self.seen {
            return;
        }
        self.seen = count;
        self.given.clear();
        self.getting = None;
        let types = self.host.types();
        let is_offered = |kind: &&str| mime::choose(&types, kind).is_some();
        let types: Vec<_> = match mime::is_secret(&types) {
            true => Vec::new(),
            false => KINDS.into_iter().filter(is_offered).collect(),
        };
        if types.is_empty() {
            return self.withdraw();
        }
        self.next += 1;
        let id = format!("outside{}", self.next);
        let props = [
            Prop::val("seat", self.seat.clone()),
            Prop::val("types", types.join(",")),
            Prop::val("from", H::NAME),
        ];
        let known = Vec::new();
        let offer = Offer { id, types, known };
        let old = self.offer.replace(offer);
        let new = self.offer.as_ref().map(|o| o.id.as_str());
        self.emitter.frame(|em| {
            em.upsert("clipboard", new.unwrap_or_default(), &props)?;
            match old {
                Some(old) => em.destroy("clipboard", &old.id),
                None => Ok(()),
            }
        });
    }

    fn withdraw(&mut self) {
        if let Some(old) = self.offer.take() {
            self.emitter.frame(|em| em.destroy("clipboard", &old.id));
        }
    }

    /// Someone here wants what was copied outside.
    fn paste(&mut self, id: &str, props: &[Prop]) -> Result<Vec<Prop>, &'static str> {
        if self.seen != Some(self.host.count()) {
            self.look();
        }
        let offer = self.offer.as_mut().filter(|o| o.id == id);
        let offer = offer.ok_or("no-such-type")?;
        let wanted = prop(props, "type").unwrap_or("*/*");
        let kind = mime::choose(&offer.types, wanted).ok_or("no-such-type")?;
        let kind = KINDS.into_iter().find(|k| *k == kind);
        let kind = kind.ok_or("no-such-type")?;
        let is_inline = prop_flag(props, "inline");
        if let Some(form) = offer.known.iter().find(|f| f.kind == kind) {
            return answer(kind, &form.data, is_inline, &mut self.lent, self.now);
        }
        let data = self.host.read(kind).ok_or("failed")?;
        let result = answer(kind, &data, is_inline, &mut self.lent, self.now);
        if data.len() <= KEPT {
            offer.known.push(Form { kind, data });
        }
        result
    }

    // -- To the outside -------------------------------------------------------

    /// Someone here has copied something, or has something that was copied before by someone who has ended.
    fn copied(&mut self, id: &str, props: &[Prop]) {
        let is_ours = owner(id) == owner(&self.seat);
        let is_here = prop(props, "seat") == Some(&*self.seat);
        if is_ours || !is_here || prop_flag(props, "primary") {
            return;
        }
        self.withdraw();
        self.getting = None;
        if !self.is_on || self.starts.is_some() {
            return;
        }
        let count = Some(self.host.count());
        if self.is_focused && self.seen != count {
            // They were outside before that, so this is newer.
            self.seen = count;
            self.given.clear();
        }
        let types = prop(props, "types").unwrap_or_default().split(',');
        let types: Vec<_> = types.map(str::trim).filter(|t| !t.is_empty()).collect();
        // Data of another device only comes if someone pastes it, and it goes away again.
        let is_far = prop_flag(props, "remote");
        if is_far || prop_flag(props, "secret") || mime::is_secret(&types) {
            return;
        }
        let waiting = wanted(&types).into_iter().map(|(kind, name)| {
            self.next += 1;
            Asked {
                seq: self.next,
                kind,
                name,
                is_inline: false,
            }
        });
        let waiting: Vec<_> = waiting.collect();
        if waiting.is_empty() {
            return;
        }
        for asked in &waiting {
            self.ask(id, asked);
        }
        self.getting = Some(Getting {
            from: id.to_owned(),
            waiting,
            forms: Vec::new(),
            until: self.now + SLOW,
        });
    }

    fn ask(&self, id: &str, asked: &Asked) {
        let mut props = vec![Prop::val("type", asked.name.clone())];
        props.extend(asked.is_inline.then(|| Prop::flag("inline")));
        self.emitter
            .frame(|em| em.request("paste", asked.seq, id, &props));
    }

    fn pasted(&mut self, seq: u64, props: &[Prop]) {
        let Some(getting) = &mut self.getting else {
            return;
        };
        let Some(at) = getting.waiting.iter().position(|a| a.seq == seq) else {
            return;
        };
        let mut asked = getting.waiting.remove(at);
        let (path, text) = (prop(props, "path"), prop(props, "text"));
        let data = match (path, text, prop(props, "data")) {
            (Some(path), ..) => match memory::open(path) {
                Ok(_) => memory::read(path, MOST).ok(),
                Err(_) if !asked.is_inline => {
                    // It is on another machine.
                    self.next += 1;
                    (asked.seq, asked.is_inline) = (self.next, true);
                    let from = getting.from.clone();
                    self.ask(&from, &asked);
                    if let Some(getting) = &mut self.getting {
                        getting.waiting.push(asked);
                    }
                    return;
                }
                Err(_) => None,
            },
            (_, Some(text), _) => Some(text.as_bytes().to_owned()),
            (.., Some(data)) => BASE64.decode(data).ok(),
            _ => None,
        };
        let kind = asked.kind;
        let data = data.filter(|d| !d.is_empty());
        getting.forms.extend(data.map(|data| Form { kind, data }));
        if getting.waiting.is_empty() {
            self.finish();
        }
    }

    /// Put outside what has arrived.
    fn finish(&mut self) {
        let Some(getting) = self.getting.take() else {
            return;
        };
        let mut forms = getting.forms;
        forms.sort_by_key(|f| KINDS.iter().position(|k| *k == f.kind));
        let marks: Vec<_> = forms.iter().map(Form::mark).collect();
        // `byo-clipboard` offers the same thing again when an app ends. By now, there may be something newer outside.
        if marks.iter().all(|m| self.given.contains(m)) {
            return;
        }
        if !self.is_focused && self.seen != Some(self.host.count()) {
            debug!("something newer was copied outside");
            return;
        }
        if !self.host.write(&forms) {
            warn!("can't put what was copied on the clipboard outside");
        }
        // Otherwise, it would come back as something new.
        self.seen = Some(self.host.count());
        self.given = marks;
    }
}

/// The answer to `?paste` for this data
fn answer(
    kind: &str,
    data: &[u8],
    is_inline: bool,
    lent: &mut Vec<(Instant, File)>,
    now: Instant,
) -> Result<Vec<Prop>, &'static str> {
    let content = if data.len() > SMALL && !is_inline {
        let file = Stash::new().and_then(|mut stash| {
            stash.write_all(data)?;
            stash.into_file()
        });
        let file = file.map_err(|e| {
            warn!("can't pass on what was copied: {e}");
            "failed"
        })?;
        let path = memory::path_of(&file);
        lent.push((now + LENT, file));
        Prop::val("path", path)
    } else if data.len() as u64 > MOST {
        return Err("too-large");
    } else {
        match std::str::from_utf8(data) {
            Ok(text) if kind.starts_with("text/") => Prop::val("text", text),
            _ => Prop::val("data", BASE64.encode(data)),
        }
    };
    Ok(vec![Prop::val("type", kind), content])
}

#[cfg(test)]
#[path = "exchange_tests.rs"]
mod tests;
