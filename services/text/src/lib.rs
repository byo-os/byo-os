//! BYO/OS Text Daemon
//!
//! Claims `text-field`: text that people can edit. It knows how editing
//! works, and the compositor where the glyphs are. Each seat has its own caret,
//! selection and history, even in the same field. See `INPUT.md`.

mod actions;
mod amount;
mod choices;
mod edit;
mod field;
mod form;
mod html;
mod menu;
mod native;
mod rich;
mod speech;
mod touch;
mod verb;
mod vim;
mod writing;

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::rc::Rc;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::memory;
use byo::mime::{self, TEXT};
use byo::parser::parse;
use byo::pipes::Io;
use byo::protocol::{Command, EventKind, MessageKind, Prop, RequestKind, ResponseKind};
use byo::scanner::{Handler, Scanner};
use byo::{ByteStr, byo_write};
use byo_kit::device;
use byo_kit::native::Native;
use byo_kit::spelling::Spelling;
use byo_kit::text_tools::{OBSERVED, TextTools};
use byo_kit::{formats, mirror};

use crate::actions::Actions;
use crate::choices::Kind;
use crate::edit::{Composition, Step, parse_spans};
use crate::field::{Field, SearchSign, Unsaved, id_prefix};
use crate::menu::Menu;
use crate::speech::Speech;
use crate::touch::Asked;
use crate::verb::{Keys, Side, Verb};
use crate::vim::{Copied, Input, Register};
use crate::writing::Tools;

/// Why the compositor was asked for the character at a point.
struct Hit {
    /// ID of the field.
    field: String,
    seat: String,
    kind: HitKind,
    /// What was dropped there.
    drag: Option<String>,
    /// Where in the window
    point: [String; 2],
}

/// A verb that waits for the compositor to say where the caret goes.
struct Going {
    /// ID of the field.
    field: String,
    seat: String,
    verb: Verb,
    /// The key that it is for. The next one only comes once this is answered.
    key: Option<u64>,
}

/// What a seat has killed, yanked and so on, in any field
#[derive(Default)]
struct Pocket {
    /// The last one comes last.
    killed: Vec<String>,
    /// What Vim has deleted or yanked
    register: Option<Register>,
    /// Something was copied since then.
    has_copied: bool,
}

/// What became of an event
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Handled {
    Yes,
    No,
    /// The same, but the pointer isn't captured, as a finger may still scroll.
    Seen,
    /// It is answered once the compositor has said something.
    Later,
}

impl From<bool> for Handled {
    fn from(is_handled: bool) -> Self {
        match is_handled {
            true => Self::Yes,
            false => Self::No,
        }
    }
}

/// How many killed texts are kept
const MAX_KILLED: usize = 60;

/// If a pointer has moved this far, it was dragged.
const DRAGGED: f64 = 4.0;
/// How far from the left edge of a phone something starts that can go back, as in the controls daemon
const EDGE: f64 = 24.0;

/// Two clicks within this time after selecting a word are for more.
const CLICK: Duration = Duration::from_millis(500);

/// Someone who waits for text.
struct Pasting {
    /// ID of the field.
    field: String,
    seat: String,
    /// What it is from, if it was dropped.
    drag: Option<String>,
    /// Styles are wanted.
    is_rich: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitKind {
    Move,
    Extend,
    Word,
    /// All up to the line breaks
    Paragraph,
    /// Paste what was selected last there.
    Paste,
    /// Show the menu there.
    Menu,
    /// Insert what was dropped.
    Drop,
}

/// Not everyone knows both names.
const HTML: &str = "text/html";
const WANTED: &str = "text/plain;charset=utf-8,text/plain";

/// More than this isn't pasted.
const MAX_TEXT: u64 = 16 * 1024 * 1024;

/// What someone has copied last.
struct Clipboard {
    /// The object that offers it to others.
    id: String,
    /// The text, if it was copied here. Otherwise its owner has to be asked.
    text: Option<String>,
    /// The same with styles, if it had some
    html: Option<String>,
}

struct Daemon {
    out: Box<dyn Write>,
    /// The name of this process, for IDs that others are given.
    client: String,
    fields: HashMap<String, Field>,
    /// What the `appearance` objects say about search fields. There is one, usually.
    looks: BTreeMap<String, Look>,
    /// What numbers look like, and where someone is
    region: (formats::Since, String),
    /// Fields by the start of the IDs of their expansion.
    prefixes: HashMap<String, String>,
    /// Fields from before a crash that nobody has asked for yet.
    saved: HashMap<String, Vec<Prop>>,
    hits: HashMap<u64, Hit>,
    /// The same for fingers, see `touch.rs`. They have the same numbers.
    asked: HashMap<u64, Asked>,
    next_hit: u64,
    /// What each seat has copied, and with `true`, what it has selected last, which the
    /// middle button pastes.
    clipboards: HashMap<(String, bool), Clipboard>,
    /// Not everyone wants the latter.
    has_primary: bool,
    /// Whether whoever shows a field edits its text, see `native.rs`
    platform: Native,
    /// Fields and seats that wait for the answer to a `?paste`.
    pasting: HashMap<u64, Pasting>,
    /// How often something was copied here.
    copies: u64,
    /// Next sequence number of each kind of event.
    sequences: HashMap<&'static str, u64>,
    going: HashMap<u64, Going>,
    pockets: HashMap<String, Pocket>,
    keys: Keys,
    spelling: Rc<Spelling>,
    /// Open ones, by the start of their IDs
    menus: HashMap<String, Menu>,
    /// What the standard Edit menu knows, by the field and seat
    actions: Vec<Actions>,
    next_actions: u64,
    tools: Tools,
    /// What there is for its text
    helpers: TextTools,
    speech: Speech,
}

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
        Prop::Remove { .. } | Prop::Refer { .. } => false,
    })
}

fn number(props: &[Prop], name: &str) -> Option<usize> {
    prop(props, name)?.parse().ok()
}

/// Where on the screen the pointer is
fn place(props: &[Prop]) -> (f64, f64) {
    let value = |name| prop(props, name).and_then(|v| v.parse().ok());
    (
        value("client-x").unwrap_or(0.0),
        value("client-y").unwrap_or(0.0),
    )
}

/// Whether a press may be for something else, so that there is a click if it isn't
fn waits(field: &Field, seat: &str, props: &[Prop]) -> bool {
    // A finger from the edge of a phone may go back to the last page.
    let from_edge = device::from_edge(props).filter(|_| field.is_on_phone());
    let is_at_edge = from_edge.is_some_and(|x| x < EDGE);
    is_at_edge || field.waits_for_click() && !field.has(seat)
}

/// Whether it is for something that programs do, and not for typing.
fn is_shortcut(props: &[Prop]) -> bool {
    ["mod-ctrl", "mod-meta"].iter().any(|m| flag(props, m))
}

impl Handler for Daemon {
    fn on_byo(&mut self, payload: &[u8]) {
        let commands = std::str::from_utf8(payload)
            .map_err(|e| e.to_string())
            .and_then(|p| parse(p).map_err(|e| e.to_string()));
        match commands {
            Ok(commands) => {
                byo_kit::formats::hear(&commands);
                if let Err(e) = self.follow_region() {
                    tracing::warn!("can't write: {e}");
                }
                for command in commands {
                    if let Err(e) = self.command(command) {
                        tracing::warn!("can't write: {e}");
                    }
                }
                if let Err(e) = self.tell_actions() {
                    tracing::warn!("can't write: {e}");
                }
            }
            Err(e) => tracing::warn!("can't parse: {e}"),
        }
    }
}

/// What an `appearance` says about fields
#[derive(Debug, Clone, Copy, Default)]
struct Look {
    sign: Option<SearchSign>,
    is_vertical: bool,
    /// Shapes next to colors, for those who can't see all of them
    has_shapes: bool,
}

impl Look {
    fn learn(&mut self, props: &[Prop]) {
        let is_about = |name: &str| props.iter().any(|p| p.key() == name);
        if is_about("search-sign") {
            self.sign = prop(props, "search-sign").and_then(SearchSign::parse);
        }
        if is_about("direction") {
            self.is_vertical = prop(props, "direction") == Some("vertical");
        }
        if is_about("differentiate-without-color") {
            self.has_shapes = flag(props, "differentiate-without-color");
        }
    }
}

impl Daemon {
    /// Where search fields have their sign, as the first `appearance` says
    fn search_sign(&self) -> Option<SearchSign> {
        self.looks.values().next().and_then(|l| l.sign)
    }

    fn has_shapes(&self) -> bool {
        self.looks.values().next().is_some_and(|l| l.has_shapes)
    }

    /// Numbers are written in another way now, or someone is in another country.
    fn follow_region(&mut self) -> io::Result<()> {
        let country = formats::country();
        let is_same = self.region.1 == country;
        if !self.region.0.has_changed() && is_same {
            return Ok(());
        }
        self.region.1 = country;
        for field in self.fields.values_mut().filter(|f| f.wants_form()) {
            field.follow_region();
            Emitter::new(&mut self.out).frame(|em| field.expand(em))?;
        }
        Ok(())
    }

    fn use_look(&mut self) -> io::Result<()> {
        let has_shapes = self.has_shapes();
        for field in self.fields.values_mut() {
            if field.has_shapes != has_shapes {
                field.has_shapes = has_shapes;
                Emitter::new(&mut self.out).frame(|em| field.update(em))?;
            }
        }
        if mirror::set_vertical(self.looks.values().next().is_some_and(|l| l.is_vertical)) {
            for field in self.fields.values_mut() {
                Emitter::new(&mut self.out).frame(|em| field.turn(em))?;
            }
        }
        let sign = self.search_sign();
        for field in self.fields.values_mut().filter(|f| f.search != sign) {
            field.search = sign;
            if field.is_search() {
                Emitter::new(&mut self.out).frame(|em| field.update(em))?;
            }
        }
        Ok(())
    }

    fn new(out: impl Write + 'static, client: String) -> Self {
        Self {
            // Stdout alone would write each line by itself. Every frame ends with a flush.
            out: Box::new(io::BufWriter::new(out)),
            client,
            fields: HashMap::new(),
            looks: BTreeMap::new(),
            region: (formats::Since::now(), formats::country()),
            prefixes: HashMap::new(),
            saved: HashMap::new(),
            hits: HashMap::new(),
            asked: HashMap::new(),
            next_hit: 0,
            clipboards: HashMap::new(),
            has_primary: true,
            platform: Native::default(),
            pasting: HashMap::new(),
            copies: 0,
            sequences: HashMap::new(),
            going: HashMap::new(),
            pockets: HashMap::new(),
            keys: Keys::default(),
            spelling: Rc::default(),
            menus: HashMap::new(),
            actions: Vec::new(),
            next_actions: 0,
            tools: Tools::default(),
            helpers: TextTools::default(),
            speech: Speech::default(),
        }
    }

    fn command(&mut self, command: Command) -> io::Result<()> {
        if device::learn_screen(&command) {
            return Ok(());
        }
        if self.platform.learn(&command) {
            self.set_native()?;
        }
        match command {
            // What this process has saved before it crashed.
            Command::Upsert { kind, props, .. } if kind == "state" => {
                if let Some(id) = prop(&props, "for") {
                    self.saved.insert(id.to_owned(), props);
                }
                Ok(())
            }
            Command::Upsert { kind, id, props } if kind == "appearance" => {
                let mut look = Look::default();
                look.learn(&props);
                self.looks.insert(id.to_string(), look);
                self.use_look()
            }
            Command::Patch { kind, id, props } if kind == "appearance" => {
                self.looks.entry(id.to_string()).or_default().learn(&props);
                self.use_look()
            }
            Command::Destroy { kind, id } if kind == "appearance" => {
                self.looks.remove(&*id);
                self.use_look()
            }
            Command::Upsert { kind, props, .. } if kind == "key-bindings" => {
                self.set_keys(Keys::from_props(&props))
            }
            Command::Destroy { kind, .. } if kind == "key-bindings" => {
                self.set_keys(Keys::default())
            }
            // They say themselves whether they are there. Only our services can make such objects.
            Command::Upsert { kind, id, props } if OBSERVED.contains(&&*kind) => {
                self.helpers.learn(&kind, &id, &props, true);
                Ok(())
            }
            Command::Patch { kind, id, props } if OBSERVED.contains(&&*kind) => {
                self.helpers.learn(&kind, &id, &props, false);
                Ok(())
            }
            Command::Destroy { kind, id } if OBSERVED.contains(&&*kind) => {
                self.helpers.forget(&kind, &id);
                match self.helpers.reader() {
                    Some(_) => Ok(()),
                    // It won't say any more where it is.
                    None => self.end_speaking(),
                }
            }
            // Someone has copied something elsewhere.
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                let is_own = id.split_once(':').is_some_and(|(c, _)| c == self.client);
                let is_primary = flag(&props, "primary");
                if is_own || (is_primary && !self.has_primary) {
                    return Ok(());
                }
                let seat = prop(&props, "seat").unwrap_or_default().to_owned();
                let id = id.to_string();
                self.set_clipboard(
                    (seat, is_primary),
                    Clipboard {
                        id,
                        text: None,
                        html: None,
                    },
                )
            }
            Command::Destroy { kind, id } if kind == "clipboard" => {
                self.clipboards.retain(|_, c| *c.id != *id);
                Ok(())
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(ByteStr::as_ref).unwrap_or_default();
                match kind {
                    RequestKind::Expand => self.expand(seq, target, &props),
                    kind if kind.as_str() == "text-context" => self.context(seq, target, &props),
                    kind if kind.as_str() == "paste" => {
                        let id = target.split_once(':').map_or(target, |(_, id)| id);
                        let mut clipboards = self.clipboards.values();
                        let found = clipboards.find(|c| c.id == id);
                        let wanted = prop(&props, "type").unwrap_or(TEXT);
                        let html = found.and_then(|c| c.html.as_ref());
                        let html =
                            html.filter(|_| mime::choose(&[HTML, TEXT], wanted) == Some(HTML));
                        let text = html.or(found.and_then(|c| c.text.as_ref()));
                        let kind = if html.is_some() { HTML } else { TEXT };
                        let mut em = Emitter::new(&mut self.out);
                        em.frame(|em| match text {
                            Some(text) => {
                                byo_write!(em, .paste {seq} type={kind} text={text.as_str()})
                            }
                            None => byo_write!(em, .paste {seq} error="not-found"),
                        })
                    }
                    kind => {
                        let kind = kind.as_str();
                        Emitter::new(&mut self.out)
                            .frame(|em| byo_write!(em, .{kind} {seq} error=unhandled))
                    }
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                if self.is_menu(&id) {
                    let handled = self.menu_event(&kind, &id, &props)?.into();
                    return self.acknowledge(&kind, seq, handled);
                }
                if Self::is_problem(&id) {
                    self.close_problem(&props)?;
                    return self.acknowledge(&kind, seq, Handled::Yes);
                }
                if kind == EventKind::Change
                    && let id @ ("spelling" | "learned") = id.as_ref()
                {
                    let value = prop(&props, "value").unwrap_or_default();
                    match id {
                        "spelling" => self.spelling.set_languages(value),
                        _ => self.spelling.set_learned(value),
                    }
                    return self.acknowledge(&kind, seq, Handled::Yes);
                }
                if kind.as_str() == "activate-action" {
                    let handled = self.choose_action(&id, &props)?.into();
                    return self.acknowledge(&kind, seq, handled);
                }
                if let Some(handled) = self.part_event(&kind, &id, &props)? {
                    return self.acknowledge(&kind, seq, handled);
                }
                if kind == EventKind::Fire && self.timer_event(&id)? {
                    return self.acknowledge(&kind, seq, Handled::Yes);
                }
                let handled = match self.grip_event(&kind, &id, &props)? {
                    Some(handled) => Some(handled),
                    None => self.bar_event(&kind, &id, &props)?,
                };
                if let Some(handled) = handled {
                    // The grip has asked for the pointer itself.
                    return self.acknowledge(&kind, seq, handled);
                }
                let field = self.field_of(&id);
                // What is read aloud has got to another word, or to the end.
                if matches!(kind.as_str(), "speaking" | "spoken") {
                    match (kind.as_str(), &field) {
                        ("speaking", Some(field)) => self.show_spoken(field, &props)?,
                        _ => self.end_speaking()?,
                    }
                    return self.acknowledge(&kind, seq, Handled::Yes);
                }
                let handled = match field {
                    Some(field) => self.event(&kind, &field, &props, seq)?,
                    None => Handled::No,
                };
                self.acknowledge(&kind, seq, handled)
            }
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } if kind == "text-move" => self.arrive(seq, &props),
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } if kind == "text-hit" || kind == "measure" => match self.asked.remove(&seq) {
                Some(asked) => self.answer(asked, &props),
                None => self.hit(seq, &props),
            },
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } if kind == "write" => self.take_answer(seq, &props),
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } if kind == "paste" => {
                let Some(pasting) = self.pasting.remove(&seq) else {
                    return Ok(());
                };
                let (id, seat) = (pasting.field, pasting.seat);
                let read;
                let text = match prop(&props, "path") {
                    Some(path) => match memory::read(path, MAX_TEXT) {
                        Ok(data) => {
                            read = String::from_utf8_lossy(&data).into_owned();
                            Some(read.as_str())
                        }
                        Err(e) => {
                            tracing::warn!("can't read what was copied: {e}");
                            None
                        }
                    },
                    None => prop(&props, "text"),
                };
                if let Some(drag) = &pasting.drag {
                    self.finish_drop(drag, text.is_some())?;
                }
                let field = self.fields.get_mut(&id);
                // The focus may only come after it was dropped.
                let field = field.filter(|f| f.has(&seat) || pasting.drag.is_some());
                let (Some(field), Some(text)) = (field, text) else {
                    return Ok(());
                };
                let old = field.editor.snapshot();
                match prop(&props, "type") {
                    Some(HTML) if pasting.is_rich => field.editor.paste(&seat, &html::read(text)),
                    _ => field.editor.insert(&seat, text, 0, 0),
                }
                field.moved(&seat);
                self.update(&id, &seat, false)?;
                self.report(&id, &seat, old, false)
            }
            // For the field, but the compositor only knows its parts.
            Command::Message {
                kind,
                target,
                props,
                ..
            } if matches!(
                kind,
                MessageKind::Focus | MessageKind::Blur | MessageKind::Text | MessageKind::Compose
            ) && self.fields.contains_key(target.as_ref()) =>
            {
                let root = self.fields[target.as_ref()].focus_part();
                let kind = kind.as_str();
                Emitter::new(&mut self.out).frame(|em| em.message(kind, &root, &props[..]))
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "format" && prop(&props, "link").is_some() => {
                let id = target.to_string();
                let Some(field) = self.fields.get_mut(&id) else {
                    return Ok(());
                };
                let seat = prop(&props, "seat")
                    .or(field.only_seat())
                    .map(str::to_owned);
                let Some(seat) = seat.filter(|s| field.has(s)) else {
                    return Ok(());
                };
                let old = field.editor.snapshot();
                let link = prop(&props, "link").unwrap_or_default();
                field.editor.set_link(&seat, link);
                self.update(&id, &seat, false)?;
                self.report(&id, &seat, old, false)
            }
            // About places that the app has found in the text itself
            Command::Message {
                kind,
                target,
                props,
                ..
            } if matches!(kind.as_str(), "replace" | "mark") => {
                let id = target.to_string();
                let Some(field) = self.fields.get_mut(&id).filter(|f| !f.is_secret()) else {
                    return Ok(());
                };
                let ranges = prop(&props, "ranges").unwrap_or_default();
                let ranges = field.editor.places(ranges);
                if kind.as_str() == "mark" {
                    if field.marked == ranges {
                        return Ok(());
                    }
                    field.marked = ranges;
                    return Emitter::new(&mut self.out).frame(|em| field.update(em));
                }
                let seat = prop(&props, "seat").or(field.only_seat());
                let Some(seat) = seat.map(str::to_owned) else {
                    return Ok(());
                };
                let old = field.editor.snapshot();
                let text = prop(&props, "text").unwrap_or_default();
                field.editor.replace_all(&seat, &ranges, text);
                field.moved(&seat);
                self.update(&id, &seat, false)?;
                self.report(&id, &seat, old, false)
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => match Verb::from_message(&kind, &props) {
                // Only the element knows where the caret is.
                Some(_) if self.native_part(&target).is_some() => {
                    let part = self.native_part(&target).unwrap_or_default();
                    Emitter::new(&mut self.out)
                        .frame(|em| em.message(kind.as_str(), &part, &props[..]))
                }
                Some(verb) => self.verb(verb, &target, &props),
                None => Ok(()),
            },
            Command::Destroy { id, .. } => {
                self.saved.remove(id.as_ref());
                self.remove_touch(&id)?;
                let Some(field) = self.fields.remove(id.as_ref()) else {
                    return Ok(());
                };
                self.prefixes.remove(&id_prefix(&id));
                self.stop_tools(&id)?;
                self.forget_list(&id, &field)?;
                Emitter::new(&mut self.out).frame(|em| em.destroy("state", &field.state_id()))
            }
            _ => Ok(()),
        }
    }

    fn acknowledge(&mut self, kind: &EventKind, seq: u64, handled: Handled) -> io::Result<()> {
        // Move with the pointer until the button is up.
        let capture = handled == Handled::Yes && *kind == EventKind::PointerDown;
        // Text can only be copied here.
        let copy = handled == Handled::Yes && *kind == EventKind::DragOver;
        let handled = match handled {
            Handled::Yes | Handled::Seen => "true",
            Handled::No => "false",
            Handled::Later => return Ok(()),
        };
        Emitter::new(&mut self.out).frame(|em| {
            let kind = kind.as_str();
            byo_write!(em,
                !ack {kind} {seq} handled={handled}
                    if capture { capture=true } if copy { action=copy }
            )
        })
    }

    /// Fields are drawn in another way if there is a compositor that edits text now, or none any more.
    fn set_native(&mut self) -> io::Result<()> {
        let is_native = self.platform.has(native::PART);
        let has_frame = self.platform.has(native::FRAME);
        for field in self.fields.values_mut() {
            Emitter::new(&mut self.out).frame(|em| {
                if field.has_frame != has_frame {
                    if field.is_framed() {
                        em.destroy("native", &format!("{}-frame", field.prefix))?;
                    }
                    field.has_frame = has_frame;
                    field.expand(em)?;
                }
                field.set_native(em, is_native)
            })?;
        }
        Ok(())
    }

    fn set_keys(&mut self, keys: Keys) -> io::Result<()> {
        if keys == self.keys {
            return Ok(());
        }
        self.keys = keys;
        let fields = self.fields.values_mut();
        for field in fields {
            field.set_keys(keys);
            Emitter::new(&mut self.out).frame(|em| field.update(em))?;
        }
        Ok(())
    }

    /// The field that a part belongs to.
    fn field_of(&self, part: &str) -> Option<String> {
        let part = part.split_once(':').map_or(part, |(_, id)| id);
        let (prefix, _) = part.rsplit_once('-')?;
        self.prefixes.get(prefix).cloned()
    }

    fn expand(&mut self, seq: u64, id: &str, props: &[Prop]) -> io::Result<()> {
        self.prefixes.insert(id_prefix(id), id.to_owned());
        let sign = self.search_sign();
        let has_shapes = self.has_shapes();
        let field =
            self.fields
                .entry(id.to_owned())
                .or_insert_with(|| match self.saved.remove(id) {
                    Some(saved) => Field::restored(id, &saved),
                    None => Field::new(id, props),
                });
        field.spelling = self.spelling.clone();
        field.search = sign;
        field.has_shapes = has_shapes;
        if self.platform.has(native::PART) && field.native.is_none() {
            field.native = Some(Default::default());
        }
        field.has_frame = self.platform.has(native::FRAME);
        field.set_props(props);
        field.set_keys(self.keys);
        Emitter::new(&mut self.out).frame(|em| em.expanded_with(seq, |em| field.expand(em)))?;
        self.suggest_again(id)?;
        self.show_touch(id)?;
        self.save(id)
    }

    /// What an input method may want to know about the text and where it is.
    fn context(&mut self, seq: u64, part: &str, props: &[Prop]) -> io::Result<()> {
        let id = self.field_of(part);
        let field = id.as_ref().and_then(|f| self.fields.get_mut(f));
        let mut em = Emitter::new(&mut self.out);
        let (Some(field), Some(seat)) = (field, prop(props, "seat")) else {
            return em.frame(|em| byo_write!(em, .text-context {seq} error="not-found"));
        };
        let range = field.editor.seat(seat).range();
        let (caret, index) = field.caret_of(seat).unwrap_or_default();
        let (caret, index) = (format!("{}:{caret}", self.client), index.to_string());
        let (text, secret) = (field.editor.text(), field.is_secret());
        // A text can be long, and whoever asks may only need what is next to the caret.
        let most = prop(props, "around").and_then(|n| n.parse::<usize>().ok());
        let most = most.unwrap_or(usize::MAX);
        let start = text[..range.start].char_indices().rev();
        let start = start.take(most).last().map_or(range.start, |(i, _)| i);
        let mut end = text[range.end..].char_indices();
        let end = end.nth(most).map_or(text.len(), |(i, _)| range.end + i);
        let part = |range| if secret { "" } else { &text[range] };
        let (before, after) = (part(start..range.start), part(range.end..end));
        let selected = part(range);
        let mut answer = vec![
            Prop::val("before", before),
            Prop::val("selected", selected),
            Prop::val("after", after),
            Prop::val("caret", caret),
            Prop::val("caret-index", index),
        ];
        // For the return key and capital letters of a keyboard on the screen
        answer.extend(field.editor.is_multiline.then(|| Prop::flag("multiline")));
        for name in ["enter", "capitals", "spelling"] {
            answer.extend(field.said(name).map(|v| Prop::val(name, v)));
        }
        if field.form.is_some() && field.said("spelling").is_none() {
            answer.push(Prop::val("spelling", "off"));
        }
        // What the app calls it, which has made `typing-hints` for it
        answer.push(Prop::val("for", id.unwrap_or_default()));
        em.frame(|em| em.response("text-context", seq, &answer))
    }

    fn event(
        &mut self,
        kind: &EventKind,
        id: &str,
        props: &[Prop],
        seq: u64,
    ) -> io::Result<Handled> {
        let (Some(field), Some(seat)) = (self.fields.get_mut(id), prop(props, "seat")) else {
            return Ok(Handled::No);
        };
        if field.is_native() {
            return self.native_event(kind, id, seat, props);
        }
        if let Some(handled) = self.before(kind, id, seat, props)? {
            return Ok(handled);
        }
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(Handled::No);
        };
        let old = field.editor.snapshot();
        let mut commit = false;
        let mut handled = true;
        match kind {
            EventKind::Focus => {
                field.spelling.look_again();
                field.is_entered |= !field.has(seat);
                field.focus(seat);
                field.person(seat).is_over = flag(props, "over");
            }
            EventKind::Blur => {
                field.settle(seat);
                field.blur(seat);
                self.close_list(id)?;
                self.leave_tokens(id);
                commit = true;
            }
            EventKind::TextInput => {
                field.replace_picked();
                let text = prop(props, "text").unwrap_or_default();
                let around = |name| number(props, name).unwrap_or(0);
                let (before, after) = (around("delete-before"), around("delete-after"));
                let replaced = match field.has_vim() {
                    true => {
                        let vim = &mut field.person(seat).vim;
                        vim.typed(text);
                        let vim = std::mem::take(vim);
                        let replaced = vim.replaces(&field.editor, seat, text);
                        field.person(seat).vim = vim;
                        replaced
                    }
                    false => 0,
                };
                field.editor.insert(seat, text, before, after + replaced);
                let is_inserting = field.person(seat).vim.is_inserting();
                if !(field.has_vim() && is_inserting) {
                    field.moved(seat);
                }
                if text == " " {
                    field.editor.expand_typed(seat);
                }
                field.stay_at_typed(seat);
                field.person(seat).is_typing = true;
            }
            EventKind::Composition => {
                let text = prop(props, "text").unwrap_or_default().to_owned();
                let spans = parse_spans(prop(props, "spans").unwrap_or_default());
                let cursor = number(props, "cursor").unwrap_or(usize::MAX);
                let is_shown = !text.is_empty() && !field.editor.is_read_only;
                field.editor.seat(seat).composition = is_shown.then(|| Composition {
                    cursor: cursor.min(text.chars().count()),
                    spans,
                    text,
                });
            }
            EventKind::KeyDown => {
                let result = self.key(id, seat, props, Some(seq))?;
                if result == Handled::Later {
                    // `arrive` does the rest.
                    return Ok(result);
                }
                handled = result == Handled::Yes;
                commit = !handled && prop(props, "key") == Some("Enter");
                if commit {
                    let field = self.fields.get_mut(id).expect("it was looked up");
                    let typed = field.editor.text().to_owned();
                    field.settle(seat);
                    if field.editor.text() != typed {
                        self.update(id, seat, false)?;
                    }
                }
            }
            EventKind::PointerDown => {
                field.pressed.remove(seat);
                let waits = waits(field, seat, props);
                match prop(props, "button") {
                    Some("0") if waits => {
                        // It may be for the window. If it isn't, there is a click.
                        field.pressed.insert(seat.to_owned(), place(props));
                        return Ok(Handled::No);
                    }
                    Some("0") => {}
                    Some("1") if self.has_primary => {
                        self.ask_for_hit(id, seat, HitKind::Paste, props)?;
                        return self.take_focus(id, seat, waits);
                    }
                    Some("2") if !field.has_no_menu() => {
                        self.ask_for_hit(id, seat, HitKind::Menu, props)?;
                        return self.take_focus(id, seat, waits);
                    }
                    _ => return Ok(Handled::No),
                }
                let clicked = field.person(seat).clicked.take();
                let kind = match flag(props, "mod-shift") {
                    _ if clicked.is_some_and(|c| c.elapsed() < CLICK) => HitKind::Paragraph,
                    true => HitKind::Extend,
                    false => HitKind::Move,
                };
                if kind != HitKind::Paragraph {
                    field.dragging.insert(seat.to_owned());
                }
                self.ask_for_hit(id, seat, kind, props)?;
                return Ok(Handled::Yes);
            }
            EventKind::PointerMove => {
                if field.pressed.contains_key(seat) {
                    return Ok(Handled::No);
                }
                let is_asking = self.hits.values().any(|h| h.field == id && h.seat == seat);
                if field.dragging.contains(seat) && !is_asking {
                    self.ask_for_hit(id, seat, HitKind::Extend, props)?;
                }
                return Ok(Handled::Yes);
            }
            EventKind::PointerUp | EventKind::LostPointerCapture => {
                if field.pressed.contains_key(seat) {
                    return Ok(Handled::No);
                }
                if field.dragging.remove(seat) {
                    self.offer_selection(id, seat)?;
                }
                return Ok(Handled::Yes);
            }
            EventKind::Click => {
                let Some(from) = field.pressed.remove(seat) else {
                    return Ok(Handled::No);
                };
                let to = place(props);
                if (to.0 - from.0).hypot(to.1 - from.1) >= DRAGGED {
                    return Ok(Handled::Yes);
                }
                // The app may have selected all of it, as browsers do.
                let is_selected = !field.editor.seat(seat).range().is_empty();
                if touch::is_finger(props) {
                    self.tap_later(id, seat, props)?;
                } else if !is_selected {
                    self.ask_for_hit(id, seat, HitKind::Move, props)?;
                }
                return self.take_focus(id, seat, true);
            }
            EventKind::DragOver => {
                let kinds = prop(props, "types").unwrap_or_default().split(',');
                let kinds: Vec<_> = kinds.map(|k| k.trim().to_owned()).collect();
                let actions = prop(props, "actions").unwrap_or_default();
                let can_copy = actions.split(',').any(|a| a.trim() == "copy");
                return Ok((can_copy && mime::choose(&kinds, TEXT).is_some()).into());
            }
            EventKind::Drop => {
                self.ask_for_hit(id, seat, HitKind::Drop, props)?;
                return self.take_focus(id, seat, true);
            }
            EventKind::DblClick => {
                field.person(seat).clicked = Some(Instant::now());
                self.ask_for_hit(id, seat, HitKind::Word, props)?;
                return Ok(Handled::Yes);
            }
            _ => return Ok(Handled::No),
        }
        if handled {
            self.update(id, seat, kind == &EventKind::Blur)?;
        }
        let is_typed = matches!(kind, EventKind::TextInput | EventKind::KeyDown) && !commit;
        let now = self.fields.get(id).map(|f| f.editor.snapshot());
        if is_typed && now.is_some_and(|n| n != old) {
            self.suggest(id, seat)?;
        }
        self.report(id, seat, old, commit)?;
        Ok(handled.into())
    }

    /// What fingers do is for `touch.rs`. What is there for them goes as soon as someone uses something else.
    fn before(
        &mut self,
        kind: &EventKind,
        id: &str,
        seat: &str,
        props: &[Prop],
    ) -> io::Result<Option<Handled>> {
        let Some(field) = self.fields.get(id) else {
            return Ok(None);
        };
        let is_pointer = match kind {
            EventKind::PointerDown
            | EventKind::PointerMove
            | EventKind::PointerUp
            | EventKind::PointerCancel
            | EventKind::LostPointerCapture
            | EventKind::DblClick => true,
            EventKind::KeyDown
            | EventKind::TextInput
            | EventKind::Composition
            | EventKind::Blur => false,
            _ => return Ok(None),
        };
        if is_pointer && touch::is_finger(props) {
            let is_first = *kind == EventKind::PointerDown && prop(props, "button") == Some("0");
            let waits = match is_first {
                true => waits(field, seat, props),
                // Until it is held
                false => field.pressed.contains_key(seat) && *kind != EventKind::PointerDown,
            };
            return match waits {
                true => Ok(None),
                false => self.finger_event(kind, id, seat, props),
            };
        }
        let is_over = !is_pointer || *kind == EventKind::PointerDown;
        if is_over && field.touch.as_ref().is_some_and(|t| t.is_of(seat)) {
            self.end_touch(id)?;
        }
        Ok(None)
    }

    /// Ask for the focus, if that is `needed`, after something in the field was pressed.
    fn take_focus(&mut self, id: &str, seat: &str, needed: bool) -> io::Result<Handled> {
        if needed {
            let field = self.fields.get(id);
            let root = field.map_or_else(String::new, Field::focus_part);
            Emitter::new(&mut self.out)
                .frame(|em| em.message("focus", &root, &[Prop::val("seat", seat)]))?;
        }
        Ok(Handled::Yes)
    }

    /// The element that has the text of a field, if that isn't drawn here
    fn native_part(&self, target: &str) -> Option<String> {
        let field = self.fields.get(target)?;
        field.is_native().then(|| field.focus_part())
    }

    /// The same as [`Self::event`] for a field whose text is edited by whoever shows it
    fn native_event(
        &mut self,
        kind: &EventKind,
        id: &str,
        seat: &str,
        props: &[Prop],
    ) -> io::Result<Handled> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(Handled::No);
        };
        let old = field.editor.snapshot();
        let mut commit = false;
        let mut caret = None;
        let mut is_handled = Handled::Yes;
        match kind {
            EventKind::Focus => field.focus(seat),
            EventKind::Blur => {
                field.settle(seat);
                field.blur(seat);
                self.close_list(id)?;
                self.leave_tokens(id);
                commit = true;
            }
            EventKind::Input => {
                field.replace_picked();
                caret = field.typed(prop(props, "value").unwrap_or_default());
            }
            EventKind::KeyDown if field.has_form() => {
                let handled = self.choice_key(id, seat, props)?;
                let field = self.fields.get_mut(id).expect("it was looked up");
                let handled = handled.unwrap_or(Handled::No);
                commit = handled == Handled::No && prop(props, "key") == Some("Enter");
                if handled == Handled::No && !commit {
                    return Ok(handled);
                }
                if commit {
                    field.settle(seat);
                }
                is_handled = handled;
            }
            EventKind::KeyDown => {
                // The app may do something else with it.
                let is_enter = prop(props, "key") == Some("Enter") && !field.editor.is_multiline;
                if is_enter {
                    self.report(id, seat, old, true)?;
                }
                return Ok(Handled::No);
            }
            // Next to the text, such as on the sign for searching
            EventKind::PointerDown if prop(props, "button") == Some("0") => {
                return self.take_focus(id, seat, true);
            }
            _ => return Ok(Handled::No),
        }
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(Handled::No);
        };
        field.take_tokens(seat, false);
        Emitter::new(&mut self.out).frame(|em| {
            field.update(em)?;
            let Some(caret) = caret.map(|c: usize| c.to_string()) else {
                return Ok(());
            };
            let part = field.focus_part();
            let to = [Prop::val("from", caret.as_str()), Prop::val("to", caret)];
            em.message("select", &part, &to)
        })?;
        self.save(id)?;
        if kind == &EventKind::Input {
            self.suggest(id, seat)?;
        }
        self.report(id, seat, old, commit)?;
        Ok(is_handled)
    }

    /// A verb that someone has sent for a field, or for the part that has the focus.
    fn verb(&mut self, verb: Verb, target: &str, props: &[Prop]) -> io::Result<()> {
        let id = match self.fields.contains_key(target) {
            true => target.to_owned(),
            false => self.field_of(target).unwrap_or_default(),
        };
        let Some(field) = self.fields.get_mut(&id) else {
            return Ok(());
        };
        // Without a name, it can only be about the one who is there.
        let seat = prop(props, "seat").or(field.only_seat()).map(str::to_owned);
        // One can say what is selected before the focus gets there.
        let is_early = matches!(
            verb,
            Verb::Move { .. }
                | Verb::Side { .. }
                | Verb::Select(_)
                | Verb::Deselect
                | Verb::Range(..)
        );
        let Some(seat) = seat.filter(|s| is_early || field.has(s)) else {
            return Ok(());
        };
        let old = field.editor.snapshot();
        if self.perform(verb, &id, &seat, None)? == Handled::Later {
            return Ok(());
        }
        if let Some(field) = self.fields.get_mut(&id).filter(|f| f.has_vim()) {
            field.moved(&seat);
        }
        self.update(&id, &seat, false)?;
        self.report(&id, &seat, old, false)
    }

    /// A key in a field. `seq` is that of the event, if there is one.
    fn key(
        &mut self,
        id: &str,
        seat: &str,
        props: &[Prop],
        seq: Option<u64>,
    ) -> io::Result<Handled> {
        // If lines go down, ↓ goes to the next letter, and so on.
        let is_vertical = mirror::Writing::of(props).is_vertical();
        let along = is_vertical.then(|| mirror::event(props));
        let props = along.as_deref().unwrap_or(props);
        if let Some(handled) = self.choice_key(id, seat, props)? {
            return Ok(handled);
        }
        let field = self.fields.get_mut(id).expect("it was looked up");
        let is_multiline = field.editor.is_multiline;
        if field.has_vim() {
            let handled = self.vim_key(id, seat, props)?;
            let field = self.fields.get_mut(id).expect("it was looked up");
            // In one line, keys with names are what they are everywhere.
            let is_named = |k: &str| k.chars().count() > 1 && k != "Escape";
            let is_usual =
                is_shortcut(props) || !is_multiline && prop(props, "key").is_some_and(is_named);
            if handled || !field.person(seat).vim.is_inserting() && !is_usual {
                return Ok(handled.into());
            }
        }
        let field = self.fields.get_mut(id).expect("it was looked up");
        let key = prop(props, "key").unwrap_or_default();
        let has_mod = ["mod-ctrl", "mod-meta", "mod-alt", "mod-shift"]
            .iter()
            .any(|m| flag(props, m));
        if key == "Enter" && is_multiline && field.has_flag("submit") && !has_mod {
            return Ok(Handled::No);
        }
        // The key next to the right Control, or what stands for it
        let is_menu = key == "ContextMenu" || (key == "F10" && flag(props, "mod-shift"));
        if is_menu && !field.has_no_menu() {
            let caret = field.caret_of(seat).map(|(id, _)| id).unwrap_or_default();
            self.open_menu(id, seat, &[Prop::val("at", caret)])?;
            return Ok(Handled::Yes);
        }
        let verb = match key {
            "Tab" if is_multiline && field.has_flag("tabs") && !has_mod => Some(Verb::Insert("\t")),
            // To stop selecting. Then it is for others.
            "Escape" if field.person(seat).is_marking => Some(Verb::Mark(false)),
            _ => Verb::from_key(props, self.keys, is_multiline),
        };
        let is_rich = field.editor.is_rich;
        let verb = verb.filter(|v| is_rich || !matches!(v, Verb::Style(_) | Verb::Kind(_)));
        // With a controller, that is how to get out of the field if there is nowhere else to go in it.
        let is_arrow = flag(props, "directional") && key.starts_with("Arrow");
        if let Some(verb) = verb.filter(|_| is_arrow) {
            let place = |s: &edit::Selection| (s.anchor, s.head);
            let old = place(field.editor.seat(seat));
            let done = self.perform(verb, id, seat, None)?;
            let field = self.fields.get_mut(id).expect("it was looked up");
            let is_same = place(field.editor.seat(seat)) == old;
            return Ok(if is_same { Handled::No } else { done });
        }
        match verb {
            Some(verb) => self.perform(verb, id, seat, seq),
            None => Ok(Handled::No),
        }
    }

    /// Returns whether Vim has done something with it.
    fn vim_key(&mut self, id: &str, seat: &str, props: &[Prop]) -> io::Result<bool> {
        let clipboard = self.clipboards.get(&(seat.to_owned(), false));
        let pocket = self.pockets.entry(seat.to_owned()).or_default();
        let copied = match clipboard.filter(|_| pocket.has_copied) {
            None => Copied::Nothing,
            Some(Clipboard { text: None, .. }) => Copied::Elsewhere,
            Some(Clipboard { text: Some(t), .. }) => Copied::Text(t.clone()),
        };
        let field = self.fields.get_mut(id).expect("it was looked up");
        // The two are borrowed at once.
        let mut vim = std::mem::take(&mut field.person(seat).vim);
        let old = pocket.register.clone();
        let register = &mut pocket.register;
        let outcome = vim.key(&mut field.editor, seat, props, register, &copied);
        if pocket.register != old {
            pocket.has_copied = false;
        }
        if !outcome.replay.is_empty() {
            vim.set_replaying(true);
        }
        field.person(seat).vim = vim;
        for input in &outcome.replay {
            match input {
                Input::Key(props) => {
                    self.key(id, seat, props, None)?;
                }
                Input::Text(text) => {
                    let field = self.fields.get_mut(id).expect("it was looked up");
                    let mut vim = std::mem::take(&mut field.person(seat).vim);
                    vim.typed(text);
                    let after = vim.replaces(&field.editor, seat, text);
                    field.person(seat).vim = vim;
                    field.editor.insert(seat, text, 0, after);
                }
            }
        }
        if !outcome.replay.is_empty() {
            let field = self.fields.get_mut(id).expect("it was looked up");
            field.person(seat).vim.set_replaying(false);
        }
        if let Some(copied) = outcome.copied {
            self.copy(seat, copied, None)?;
            self.pockets.entry(seat.to_owned()).or_default().has_copied = false;
        }
        if outcome.paste
            && let Some(from) = self.clipboards.get(&(seat.to_owned(), false))
        {
            let from = from.id.clone();
            self.ask_for_text(id, seat, &from, false, false)?;
        }
        Ok(outcome.is_handled)
    }

    /// Offer something to others.
    fn copy(&mut self, seat: &str, text: String, html: Option<String>) -> io::Result<()> {
        self.copies += 1;
        let clipboard = Clipboard {
            id: format!("copy{}", self.copies),
            text: Some(text),
            html,
        };
        self.set_clipboard((seat.to_owned(), false), clipboard)
    }

    /// Do it, or ask the compositor first. `seq` is that of the key that it is for.
    fn perform(
        &mut self,
        verb: Verb,
        id: &str,
        seat: &str,
        seq: Option<u64>,
    ) -> io::Result<Handled> {
        let field = self.fields.get_mut(id).expect("it was looked up");
        let person = field.person(seat);
        let verb = match verb {
            Verb::Move { by, forwards, .. } if person.is_marking => Verb::Move {
                by,
                forwards,
                extend: true,
            },
            Verb::Side { by, is_right, .. } if person.is_marking => Verb::Side {
                by,
                is_right,
                extend: true,
            },
            verb => verb,
        };
        let verb = match verb {
            Verb::Side { extend, .. } => {
                let selection = field.editor.seat(seat);
                let (head, is_empty) = (selection.head, selection.range().is_empty());
                let paragraph = field.editor.paragraph(head);
                let side = match field.is_secret() {
                    true => Side::Left,
                    false => Side::of(&field.editor.text()[paragraph]),
                };
                match (verb.seen(side), side) {
                    (Some(verb), _) => verb,
                    // To the end of what is selected, as in the paragraph
                    (None, Side::Mixed { is_right }) if !extend && !is_empty => verb
                        .seen(if is_right { Side::Right } else { Side::Left })
                        .unwrap_or(verb),
                    (None, _) => return self.go_aside(verb, id, seat, seq),
                }
            }
            verb => verb,
        };
        if !field.editor.is_multiline {
            return self.perform_at(verb, id, seat, None);
        }
        let range = field.editor.seat(seat).range();
        let Some((by, forwards)) = verb.needs_layout() else {
            return self.perform_at(verb, id, seat, None);
        };
        let from = match verb {
            // It goes on from the side where one is going.
            Verb::Move { extend: false, .. } if by != Step::Line && !range.is_empty() => {
                if forwards { range.end } else { range.start }
            }
            Verb::Move { .. } => field.editor.seat(seat).head,
            // The selection is all that goes.
            _ if !range.is_empty() => return self.perform_at(verb, id, seat, None),
            _ => field.editor.seat(seat).head,
        };
        let Some((text, index)) = field.place_of(from) else {
            return self.perform_at(verb, id, seat, None);
        };
        let going = Going {
            field: id.to_owned(),
            seat: seat.to_owned(),
            verb,
            key: seq,
        };
        // Only the target would be qualified by itself.
        let text = format!("{}:{text}", self.client);
        let goal = field.person(seat).goal.map(|x| x.to_string());
        let goal = goal.filter(|_| by != Step::Line);
        let seq = self.next_hit;
        self.next_hit += 1;
        self.going.insert(seq, going);
        // A page is as high as what one sees, not as all lines together.
        let place = match by {
            Step::Page => format!("{}-root", id_prefix(id)),
            _ => format!("{}-line", id_prefix(id)),
        };
        let by = match by {
            Step::Page => "page",
            Step::Line => "edge",
            _ => "line",
        };
        let to = if forwards { "forward" } else { "backward" };
        Emitter::new(&mut self.out).frame(|em| {
            byo_write!(em,
                ?text-move {seq} {place.as_str()} text={text.as_str()} index={index.to_string()}
                    by={by} to={to} if let Some(x) = &goal { x={x.as_str()} }
            )
        })?;
        Ok(Handled::Later)
    }

    /// Ask the compositor what is at the left or right of the caret, as the text goes to both sides there.
    fn go_aside(
        &mut self,
        verb: Verb,
        id: &str,
        seat: &str,
        key: Option<u64>,
    ) -> io::Result<Handled> {
        let field = self.fields.get_mut(id).expect("it was looked up");
        let head = field.editor.seat(seat).head;
        let Some((text, index)) = field.place_of(head) else {
            return Ok(Handled::Yes);
        };
        let is_upstream = field.person(seat).upstream == Some(head);
        let going = Going {
            field: id.to_owned(),
            seat: seat.to_owned(),
            verb,
            key,
        };
        let text = format!("{}:{text}", self.client);
        let seq = self.next_hit;
        self.next_hit += 1;
        self.going.insert(seq, going);
        let place = format!("{}-line", id_prefix(id));
        let to = match verb {
            Verb::Side { is_right: true, .. } => "right",
            _ => "left",
        };
        Emitter::new(&mut self.out).frame(|em| {
            byo_write!(em,
                ?text-move {seq} {place.as_str()} text={text.as_str()} index={index.to_string()}
                    by=character to={to} if is_upstream { upstream }
            )
        })?;
        Ok(Handled::Later)
    }

    /// The compositor has said where the caret goes.
    fn arrive(&mut self, seq: u64, props: &[Prop]) -> io::Result<()> {
        let Some(going) = self.going.remove(&seq) else {
            return Ok(());
        };
        let (id, seat, verb) = (going.field, going.seat, going.verb);
        if let Some(field) = self.fields.get_mut(&id).filter(|f| f.has(&seat)) {
            let index = number(props, "index").unwrap_or(0);
            let place = prop(props, "target").and_then(|t| field.position(t, index));
            let is_vertical = verb.needs_layout().is_some_and(|(by, _)| by != Step::Line);
            // As on a Mac, going up in the first line leads to its start.
            let place = match verb.needs_layout() {
                Some((_, forwards)) if is_vertical && flag(props, "end") => Some(if forwards {
                    field.editor.text().len()
                } else {
                    0
                }),
                _ => place,
            };
            let old = field.editor.snapshot();
            self.perform_at(verb, &id, &seat, place)?;
            let field = self.fields.get_mut(&id).expect("it is still there");
            field.person(&seat).upstream = place.filter(|_| flag(props, "upstream"));
            let goal = prop(props, "x").and_then(|x| x.parse().ok());
            field.person(&seat).goal = goal.filter(|_| is_vertical && !flag(props, "end"));
            self.update(&id, &seat, false)?;
            self.report(&id, &seat, old, false)?;
        }
        match going.key {
            Some(seq) => self.acknowledge(&EventKind::KeyDown, seq, Handled::Yes),
            None => Ok(()),
        }
    }

    /// `place` is where to go, if the compositor has been asked.
    fn perform_at(
        &mut self,
        verb: Verb,
        id: &str,
        seat: &str,
        place: Option<usize>,
    ) -> io::Result<Handled> {
        let field = self.fields.get_mut(id).expect("it was looked up");
        let person = field.person(seat);
        person.goal = None;
        person.upstream = None;
        let was_killing = std::mem::take(&mut person.is_killing);
        let yanked = person.yanked.take();
        person.is_typing &= matches!(verb, Verb::Delete { .. });
        if !matches!(verb, Verb::Move { .. } | Verb::Side { .. }) {
            person.is_marking = verb == Verb::Mark(true);
        }
        match verb {
            Verb::Mark(_) => {
                let head = field.editor.seat(seat).head;
                field.editor.put_caret(seat, head, false);
                return Ok(Handled::Yes);
            }
            Verb::Yank | Verb::YankOther => {
                self.yank(id, seat, yanked.filter(|_| verb == Verb::YankOther));
                return Ok(Handled::Yes);
            }
            _ => {}
        }
        let clipboard = self.clipboards.get(&(seat.to_owned(), false));
        if matches!(verb, Verb::Paste | Verb::PastePlain) {
            match clipboard {
                Some(Clipboard { html: Some(h), .. })
                    if field.editor.is_rich && verb == Verb::Paste =>
                {
                    field.editor.paste(seat, &html::read(h));
                }
                Some(Clipboard { text: Some(t), .. }) => field.editor.insert(seat, t, 0, 0),
                Some(Clipboard { id: from, .. }) => {
                    let from = from.clone();
                    self.ask_for_text(id, seat, &from, false, verb == Verb::PastePlain)?;
                }
                None => {}
            }
            return Ok(Handled::Yes);
        }
        let secret = field.is_secret();
        let taken = verb.perform(&mut field.editor, seat, place, secret);
        if let Some((text, is_after)) = taken.killed {
            field.person(seat).is_killing = true;
            let killed = &mut self.pockets.entry(seat.to_owned()).or_default().killed;
            match killed.last_mut().filter(|_| was_killing) {
                Some(last) if is_after => last.push_str(&text),
                Some(last) => last.insert_str(0, &text),
                None => {
                    if killed.len() == MAX_KILLED {
                        killed.remove(0);
                    }
                    killed.push(text);
                }
            }
        }
        if let Some(copied) = taken.copied {
            self.copy(seat, copied, taken.html)?;
        }
        Ok(Handled::Yes)
    }

    /// Insert what was killed last, or in place of what was `yanked`, what was killed before that.
    fn yank(&mut self, id: &str, seat: &str, yanked: Option<(std::ops::Range<usize>, usize)>) {
        let killed = self.pockets.get(seat).map_or(&[][..], |p| &p.killed);
        let field = self.fields.get_mut(id).expect("it was looked up");
        let which = match &yanked {
            Some((_, last)) => (last + killed.len() - 1) % killed.len().max(1),
            None => killed.len().wrapping_sub(1),
        };
        let Some(text) = killed.get(which) else {
            return;
        };
        if let Some((range, _)) = yanked {
            field.editor.put_caret(seat, range.start, false);
            field.editor.put_caret(seat, range.end, true);
        }
        let start = field.editor.seat(seat).range().start;
        field.editor.insert(seat, text, 0, 0);
        let end = field.editor.seat(seat).head;
        field.person(seat).yanked = Some((start..end, which));
    }

    /// Paste what someone else has copied, once it is there.
    fn finish_drop(&mut self, drag: &str, is_taken: bool) -> io::Result<()> {
        let action = is_taken.then(|| Prop::val("action", "copy"));
        let action: Vec<_> = action.into_iter().collect();
        Emitter::new(&mut self.out).frame(|em| em.message("dropped", drag, &action))
    }

    fn ask_for_text(
        &mut self,
        id: &str,
        seat: &str,
        from: &str,
        is_drop: bool,
        is_plain: bool,
    ) -> io::Result<()> {
        let seq = self.next_hit;
        self.next_hit += 1;
        let field = self.fields.get(id);
        let is_rich = !is_plain && field.is_some_and(|f| f.editor.is_rich);
        let pasting = Pasting {
            field: id.to_owned(),
            seat: seat.to_owned(),
            drag: is_drop.then(|| from.to_owned()),
            is_rich,
        };
        self.pasting.insert(seq, pasting);
        let wanted = match is_rich {
            true => format!("{HTML},{WANTED}"),
            false => WANTED.to_owned(),
        };
        Emitter::new(&mut self.out)
            .frame(|em| byo_write!(em, ?paste {seq} {from} type={wanted.as_str()}))
    }

    /// What is selected can be pasted with the middle button.
    fn offer_selection(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let field = self.fields.get_mut(id).filter(|_| self.has_primary);
        let Some(field) = field.filter(|f| !f.is_secret() && !f.dragging.contains(seat)) else {
            return Ok(());
        };
        let range = field.editor.seat(seat).range();
        let text = &field.editor.text()[range];
        let key = (seat.to_owned(), true);
        let old = self.clipboards.get(&key).and_then(|c| c.text.as_deref());
        // It stays until something else is selected.
        if text.is_empty() || old == Some(text) {
            return Ok(());
        }
        let text = Some(text.to_owned());
        self.copies += 1;
        let id = format!("copy{}", self.copies);
        self.set_clipboard(
            key,
            Clipboard {
                id,
                text,
                html: None,
            },
        )
    }

    fn paste_selection(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let Some(clipboard) = self.clipboards.get(&(seat.to_owned(), true)) else {
            return Ok(());
        };
        let Some(text) = clipboard.text.clone() else {
            let from = clipboard.id.clone();
            return self.ask_for_text(id, seat, &from, false, false);
        };
        let field = self.fields.get_mut(id).expect("it was looked up");
        let old = field.editor.snapshot();
        field.editor.insert(seat, &text, 0, 0);
        self.update(id, seat, false)?;
        self.report(id, seat, old, false)
    }

    /// Only who was the last to copy something offers it to others.
    fn set_clipboard(&mut self, key: (String, bool), new: Clipboard) -> io::Result<()> {
        let is_primary = key.1;
        if !is_primary {
            self.pockets.entry(key.0.clone()).or_default().has_copied = true;
        }
        let offer = new.text.is_some().then(|| (new.id.clone(), key.0.clone()));
        let has_html = new.html.is_some();
        let old = self.clipboards.insert(key, new);
        let old = old.filter(|c| c.text.is_some());
        if old.is_none() && offer.is_none() {
            return Ok(());
        }
        Emitter::new(&mut self.out).frame(|em| {
            if let Some(old) = old {
                em.destroy("clipboard", &old.id)?;
            }
            let Some((id, seat)) = offer else {
                return Ok(());
            };
            let types = match has_html {
                true => format!("{HTML},{TEXT}"),
                false => TEXT.to_owned(),
            };
            let mut props = vec![Prop::val("seat", seat), Prop::val("types", types)];
            props.extend(is_primary.then(|| Prop::flag("primary")));
            em.upsert("clipboard", &id, &props)
        })
    }

    /// Have the orchestrator keep what would be lost if this process crashed.
    fn save(&mut self, id: &str) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let state = field.state_id();
        let Some(unsaved) = field.unsaved(id) else {
            return Ok(());
        };
        Emitter::new(&mut self.out).frame(|em| match unsaved {
            Unsaved::Gone => em.destroy("state", &state),
            Unsaved::All(props) => em.upsert("state", &state, &props),
            Unsaved::Some(props) => em.patch("state", &state, &props),
        })
    }

    /// Show the new state of a field, and where the seat is in it.
    fn update(&mut self, id: &str, seat: &str, has_left: bool) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        field.take_tokens(seat, false);
        Emitter::new(&mut self.out).frame(|em| {
            field.update(em)?;
            match field.in_sight(seat).filter(|_| !has_left) {
                Some((id, index)) => {
                    em.message("reveal", &id, &[Prop::val("index", index.to_string())])
                }
                None => Ok(()),
            }
        })?;
        self.show_touch(id)?;
        self.save(id)?;
        self.tell_format(id, seat)?;
        if !has_left {
            self.tell_selection(id, seat)?;
        }
        match has_left {
            true => Ok(()),
            false => self.offer_selection(id, seat),
        }
    }

    /// Tell the app how what the seat has selected looks, for the buttons that change it.
    fn tell_format(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let format = EventKind::Other("format".into());
        let field = self.fields.get_mut(id);
        let Some(field) = field.filter(|f| f.editor.is_rich && f.wants(&format)) else {
            return Ok(());
        };
        let look = field.editor.look(seat);
        let start = field.editor.seat(seat).range().start;
        let paragraph = field.editor.block(start).name();
        let all = format!("{} {paragraph}", look.names());
        if field.formats.get(seat) == Some(&all) {
            return Ok(());
        }
        field.formats.insert(seat.to_owned(), all);
        let mut props = vec![Prop::val("paragraph", paragraph)];
        let styles = rich::STYLES.iter().enumerate();
        let styles = styles.filter(|(i, _)| look.styles & (1 << i) != 0);
        props.extend(styles.map(|(_, name)| Prop::flag(*name)));
        props.extend(look.link.as_deref().map(|l| Prop::val("link", l)));
        props.push(Prop::val("seat", seat));
        let next = self.sequences.entry("format").or_default();
        let seq = *next;
        *next += 1;
        Emitter::new(&mut self.out).frame(|em| em.event("format", seq, id, &props))
    }

    /// Tell the app where the caret of a seat is, if it wants to know.
    fn tell_selection(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let selection = EventKind::Other("selection".into());
        let field = self.fields.get_mut(id);
        let Some(field) = field.filter(|f| f.wants(&selection) && !f.is_secret()) else {
            return Ok(());
        };
        let (range, head) = (
            field.editor.seat(seat).range(),
            field.editor.seat(seat).head,
        );
        let text = field.editor.text();
        let from = text[..range.start].chars().count();
        let to = from + text[range.clone()].chars().count();
        let at = if head == range.start { from } else { to };
        if field.told.get(seat) == Some(&(from, to, at)) {
            return Ok(());
        }
        field.told.insert(seat.to_owned(), (from, to, at));
        let props = [("from", from), ("to", to), ("caret", at)];
        let mut props = props.map(|(k, v)| Prop::val(k, v.to_string())).to_vec();
        props.push(Prop::val("seat", seat));
        let next = self.sequences.entry("selection").or_default();
        let seq = *next;
        *next += 1;
        Emitter::new(&mut self.out).frame(|em| em.event("selection", seq, id, &props))
    }

    /// Tell the app about its content, if that has changed.
    fn report(&mut self, id: &str, seat: &str, old: String, commit: bool) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let text = field.editor.snapshot();
        let input = (text != old && field.wants(&EventKind::Input)).then_some("input");
        let is_here = field.has(seat);
        let change = commit && text != field.committed && field.wants(&EventKind::Change);
        let said = match field.has_form() {
            true => field.said_for(field.editor.text()),
            false => text.clone(),
        };
        if input.is_some() {
            field.expect_echo(&said);
        }
        if commit {
            field.committed.clone_from(&text);
        }
        let mut more = Vec::new();
        if field.has_form() {
            let shown = field.editor.text();
            match &field.form {
                Some(form) => more = form.details(shown),
                None if said != shown => more.push(Prop::val("text", shown)),
                None => {}
            }
        }
        more.extend(field.problem().map(|p| Prop::val("problem", p)));
        for kind in input.into_iter().chain(change.then_some("change")) {
            let next = self.sequences.entry(kind).or_default();
            let seq = *next;
            *next += 1;
            let mut parts = said.split('\0');
            let value = parts.next().unwrap_or_default();
            let mut props = vec![Prop::val("value", value), Prop::val("seat", seat)];
            for (name, value) in ["spans", "paragraphs"].into_iter().zip(parts) {
                props.push(Prop::val(name, value));
            }
            props.extend(more.iter().cloned());
            // It has lost the focus already otherwise.
            props.extend((kind == "change" && is_here).then(|| Prop::flag("entered")));
            Emitter::new(&mut self.out).frame(|em| em.event(kind, seq, id, &props))?;
        }
        self.report_tokens(id, seat)?;
        self.save(id)
    }

    fn ask_for_hit(
        &mut self,
        id: &str,
        seat: &str,
        kind: HitKind,
        props: &[Prop],
    ) -> io::Result<()> {
        let seq = self.next_hit;
        self.next_hit += 1;
        let hit = Hit {
            field: id.to_owned(),
            seat: seat.to_owned(),
            kind,
            drag: prop(props, "drag").map(str::to_owned),
            point: ["client-x", "client-y"].map(|n| prop(props, n).unwrap_or("0").to_owned()),
        };
        self.hits.insert(seq, hit);
        let line = format!("{}-line", id_prefix(id));
        let point = |name| prop(props, name).unwrap_or("0");
        let (x, y) = (point("client-x"), point("client-y"));
        Emitter::new(&mut self.out)
            .frame(|em| byo_write!(em, ?text-hit {seq} {line} client-x={x} client-y={y}))
    }

    fn hit(&mut self, seq: u64, props: &[Prop]) -> io::Result<()> {
        let Some(hit) = self.hits.remove(&seq) else {
            return Ok(());
        };
        let Some(field) = self.fields.get_mut(&hit.field) else {
            if let Some(drag) = &hit.drag {
                self.finish_drop(drag, false)?;
            }
            return Ok(());
        };
        let index = number(props, "index").unwrap_or(0);
        let position = prop(props, "target").and_then(|t| field.position(t, index));
        // There may be nothing at that point.
        let end = || (hit.kind == HitKind::Drop).then(|| field.editor.text().len());
        let Some(position) = position.or_else(end) else {
            return Ok(());
        };
        let seat = &hit.seat;
        field.tokens.leave();
        match hit.kind {
            HitKind::Word => field.editor.select_word(seat, position),
            HitKind::Menu => {
                // What is selected stays, if that is there.
                let range = field.editor.seat(seat).range();
                if range.is_empty() || !(range.start..=range.end).contains(&position) {
                    match field.wrong_at(position) {
                        Some(word) => {
                            field.editor.put_caret(seat, word.start, false);
                            field.editor.put_caret(seat, word.end, true);
                        }
                        None => field.editor.select_word(seat, position),
                    }
                    self.tools.is_guess = true;
                }
            }
            HitKind::Paragraph => field.editor.select_paragraph(seat, position),
            kind => field
                .editor
                .put_caret(seat, position, kind == HitKind::Extend),
        }
        field.moved(seat);
        field.person(seat).upstream = Some(position).filter(|_| flag(props, "upstream"));
        match hit.kind {
            HitKind::Menu => {
                self.update(&hit.field, seat, false)?;
                let [x, y] = &hit.point;
                self.open_menu(
                    &hit.field,
                    seat,
                    &[Prop::val("x", x.as_str()), Prop::val("y", y.as_str())],
                )
            }
            HitKind::Paste => self.paste_selection(&hit.field, seat),
            HitKind::Drop => match &hit.drag {
                Some(drag) => self.ask_for_text(&hit.field, seat, drag, true, false),
                None => Ok(()),
            },
            _ => self.update(&hit.field, seat, false),
        }
    }
}

/// Until the input ends
pub fn run(mut io: Io, args: Vec<String>) -> i32 {
    let mut daemon = Daemon::new(io.output, io.client);
    daemon.has_primary = !args.iter().any(|a| a == "--no-primary");
    byo_kit::formats::begin();
    Emitter::new(&mut daemon.out)
        .frame(|em| {
            byo_write!(em,
                #claim text-field,combo-box,token-field
                +setting spelling domain=text key=spelling default=auto
                +setting learned domain=text key=learned default=""
                #observe appearance,screen,clipboard,key-bindings,writing-tools,dictionary,speech,dictation,native-widgets,region
            )?;
            for kind in Kind::ALL {
                for name in ["focus", "blur", "text", "compose"].iter().chain(&verb::NAMES) {
                    em.handle(&format!("{kind}?{name}"))?;
                }
            }
            Ok(())
        })
        .expect("can't write to stdout");

    let mut scanner = Scanner::new();
    let mut buffer = [0u8; 8192];
    loop {
        match io.input.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => scanner.feed(&buffer[..n], &mut daemon),
            Err(e) => {
                tracing::warn!("can't read stdin: {e}");
                break;
            }
        }
    }
    0
}

#[cfg(test)]
mod tests;
