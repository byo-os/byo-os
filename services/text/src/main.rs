//! BYO/OS Text Daemon
//!
//! Claims `text-field`: a line of text that people can edit. It knows how editing
//! works, and the compositor where the glyphs are. Each seat has its own caret,
//! selection and history, even in the same field. See `INPUT.md`.

mod edit;
mod field;
mod verb;

use std::collections::HashMap;
use std::io::{self, Read, Write};

use byo::emitter::Emitter;
use byo::memory;
use byo::mime::{self, TEXT};
use byo::parser::parse;
use byo::protocol::{Command, EventKind, MessageKind, Prop, RequestKind, ResponseKind};
use byo::scanner::{Handler, Scanner};
use byo::{ByteStr, byo_write};

use crate::edit::{Composition, parse_spans};
use crate::field::{Field, id_prefix};
use crate::verb::Verb;

/// Why the compositor was asked for the character at a point.
struct Hit {
    /// ID of the field.
    field: String,
    seat: String,
    kind: HitKind,
    /// What was dropped there.
    drag: Option<String>,
}

/// Someone who waits for text.
struct Pasting {
    /// ID of the field.
    field: String,
    seat: String,
    /// What it is from, if it was dropped.
    drag: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitKind {
    Move,
    Extend,
    Word,
    /// Paste what was selected last there.
    Paste,
    /// Insert what was dropped.
    Drop,
}

/// Not everyone knows both names.
const WANTED: &str = "text/plain;charset=utf-8,text/plain";

/// More than this isn't pasted.
const MAX_TEXT: u64 = 16 * 1024 * 1024;

/// What someone has copied last.
struct Clipboard {
    /// The object that offers it to others.
    id: String,
    /// The text, if it was copied here. Otherwise its owner has to be asked.
    text: Option<String>,
}

struct Daemon {
    out: Box<dyn Write>,
    /// The name of this process, for IDs that others are given.
    client: String,
    fields: HashMap<String, Field>,
    /// Fields by the start of the IDs of their expansion.
    prefixes: HashMap<String, String>,
    /// Fields from before a crash that nobody has asked for yet.
    saved: HashMap<String, Vec<Prop>>,
    hits: HashMap<u64, Hit>,
    next_hit: u64,
    /// What each seat has copied, and with `true`, what it has selected last, which the
    /// middle button pastes.
    clipboards: HashMap<(String, bool), Clipboard>,
    /// Not everyone wants the latter.
    has_primary: bool,
    /// Fields and seats that wait for the answer to a `?paste`.
    pasting: HashMap<u64, Pasting>,
    /// How often something was copied here.
    copies: u64,
    /// Next sequence number of each kind of event.
    sequences: HashMap<&'static str, u64>,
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
        Prop::Remove { .. } => false,
    })
}

fn number(props: &[Prop], name: &str) -> Option<usize> {
    prop(props, name)?.parse().ok()
}

impl Handler for Daemon {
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

impl Daemon {
    fn new(out: impl Write + 'static, client: String) -> Self {
        Self {
            out: Box::new(out),
            client,
            fields: HashMap::new(),
            prefixes: HashMap::new(),
            saved: HashMap::new(),
            hits: HashMap::new(),
            next_hit: 0,
            clipboards: HashMap::new(),
            has_primary: true,
            pasting: HashMap::new(),
            copies: 0,
            sequences: HashMap::new(),
        }
    }

    fn command(&mut self, command: Command) -> io::Result<()> {
        match command {
            // What this process has saved before it crashed.
            Command::Upsert { kind, props, .. } if kind == "state" => {
                if let Some(id) = prop(&props, "for") {
                    self.saved.insert(id.to_owned(), props);
                }
                Ok(())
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
                self.set_clipboard((seat, is_primary), Clipboard { id, text: None })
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
                        let text = clipboards.find(|c| c.id == id).and_then(|c| c.text.clone());
                        let mut em = Emitter::new(&mut self.out);
                        em.frame(|em| match &text {
                            Some(text) => byo_write!(em, .paste {seq} text={text.as_str()}),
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
                let field = self.field_of(&id);
                let handled = match field {
                    Some(field) => self.event(&kind, &field, &props)?,
                    None => false,
                };
                // Move with the pointer until the button is up.
                let capture = handled && kind == EventKind::PointerDown;
                // Text can only be copied here.
                let copy = handled && kind == EventKind::DragOver;
                let handled = if handled { "true" } else { "false" };
                Emitter::new(&mut self.out).frame(|em| {
                    let kind = kind.as_str();
                    byo_write!(em,
                        !ack {kind} {seq} handled={handled}
                            if capture { capture=true } if copy { action=copy }
                    )
                })
            }
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } if kind == "text-hit" => self.hit(seq, &props),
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
                let old = field.editor.text().to_owned();
                field.editor.insert(&seat, text, 0, 0);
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
                let root = format!("{}-root", id_prefix(&target));
                let kind = kind.as_str();
                Emitter::new(&mut self.out).frame(|em| em.message(kind, &root, &props[..]))
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => match Verb::from_message(&kind, &props) {
                Some(verb) => self.verb(verb, &target, &props),
                None => Ok(()),
            },
            Command::Destroy { id, .. } => {
                self.saved.remove(id.as_ref());
                let Some(field) = self.fields.remove(id.as_ref()) else {
                    return Ok(());
                };
                self.prefixes.remove(&id_prefix(&id));
                Emitter::new(&mut self.out).frame(|em| em.destroy("state", &field.state_id()))
            }
            _ => Ok(()),
        }
    }

    /// The field that a part belongs to.
    fn field_of(&self, part: &str) -> Option<String> {
        let part = part.split_once(':').map_or(part, |(_, id)| id);
        let (prefix, _) = part.rsplit_once('-')?;
        self.prefixes.get(prefix).cloned()
    }

    fn expand(&mut self, seq: u64, id: &str, props: &[Prop]) -> io::Result<()> {
        self.prefixes.insert(id_prefix(id), id.to_owned());
        let field =
            self.fields
                .entry(id.to_owned())
                .or_insert_with(|| match self.saved.remove(id) {
                    Some(saved) => Field::restored(id, &saved),
                    None => Field::new(id, props),
                });
        field.set_props(props);
        Emitter::new(&mut self.out).frame(|em| em.expanded_with(seq, |em| field.expand(em)))
    }

    /// What an input method may want to know about the text and where it is.
    fn context(&mut self, seq: u64, part: &str, props: &[Prop]) -> io::Result<()> {
        let field = self.field_of(part).and_then(|f| self.fields.get_mut(&f));
        let mut em = Emitter::new(&mut self.out);
        let (Some(field), Some(seat)) = (field, prop(props, "seat")) else {
            return em.frame(|em| byo_write!(em, .text-context {seq} error="not-found"));
        };
        let caret = format!("{}:{}", self.client, field.caret_id(seat));
        let range = field.editor.seat(seat).range();
        let (text, secret) = (field.editor.text(), field.is_secret());
        let part = |range| if secret { "" } else { &text[range] };
        let (before, after) = (part(0..range.start), part(range.end..text.len()));
        let selected = part(range);
        em.frame(|em| {
            byo_write!(em,
                .text-context {seq} before={before} selected={selected} after={after}
                    caret={caret.as_str()}
            )
        })
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &EventKind, id: &str, props: &[Prop]) -> io::Result<bool> {
        let (Some(field), Some(seat)) = (self.fields.get_mut(id), prop(props, "seat")) else {
            return Ok(false);
        };
        let old = field.editor.text().to_owned();
        let mut commit = false;
        let mut handled = true;
        match kind {
            EventKind::Focus => field.focus(seat),
            EventKind::Blur => {
                field.blur(seat);
                commit = true;
            }
            EventKind::TextInput => {
                let text = prop(props, "text").unwrap_or_default();
                let around = |name| number(props, name).unwrap_or(0);
                let (before, after) = (around("delete-before"), around("delete-after"));
                field.editor.insert(seat, text, before, after);
            }
            EventKind::Composition => {
                let text = prop(props, "text").unwrap_or_default().to_owned();
                let spans = parse_spans(prop(props, "spans").unwrap_or_default());
                let cursor = number(props, "cursor").unwrap_or(usize::MAX);
                field.editor.seat(seat).composition = (!text.is_empty()).then(|| Composition {
                    cursor: cursor.min(text.chars().count()),
                    spans,
                    text,
                });
            }
            EventKind::KeyDown => {
                let verb = Verb::from_key(props);
                handled = verb.is_some();
                if let Some(verb) = verb {
                    self.perform(verb, id, seat)?;
                }
                commit = !handled && prop(props, "key") == Some("Enter");
            }
            EventKind::PointerDown => {
                match prop(props, "button") {
                    Some("0") => {}
                    Some("1") if self.has_primary => {
                        self.ask_for_hit(id, seat, HitKind::Paste, props)?;
                        return Ok(true);
                    }
                    _ => return Ok(false),
                }
                field.dragging.insert(seat.to_owned());
                let kind = match flag(props, "mod-shift") {
                    true => HitKind::Extend,
                    false => HitKind::Move,
                };
                self.ask_for_hit(id, seat, kind, props)?;
                return Ok(true);
            }
            EventKind::PointerMove => {
                let is_asking = self.hits.values().any(|h| h.field == id && h.seat == seat);
                if field.dragging.contains(seat) && !is_asking {
                    self.ask_for_hit(id, seat, HitKind::Extend, props)?;
                }
                return Ok(true);
            }
            EventKind::PointerUp | EventKind::LostPointerCapture => {
                if field.dragging.remove(seat) {
                    self.offer_selection(id, seat)?;
                }
                return Ok(true);
            }
            EventKind::DragOver => {
                let kinds = prop(props, "types").unwrap_or_default().split(',');
                let kinds: Vec<_> = kinds.map(|k| k.trim().to_owned()).collect();
                let actions = prop(props, "actions").unwrap_or_default();
                let can_copy = actions.split(',').any(|a| a.trim() == "copy");
                return Ok(can_copy && mime::choose(&kinds, TEXT).is_some());
            }
            EventKind::Drop => {
                self.ask_for_hit(id, seat, HitKind::Drop, props)?;
                let root = format!("{}-root", id_prefix(id));
                Emitter::new(&mut self.out)
                    .frame(|em| em.message("focus", &root, &[Prop::val("seat", seat)]))?;
                return Ok(true);
            }
            EventKind::DblClick => {
                self.ask_for_hit(id, seat, HitKind::Word, props)?;
                return Ok(true);
            }
            _ => return Ok(false),
        }
        if handled {
            self.update(id, seat, kind == &EventKind::Blur)?;
        }
        self.report(id, seat, old, commit)?;
        Ok(handled)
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
        let is_early = matches!(verb, Verb::Move { .. } | Verb::Select(_));
        let Some(seat) = seat.filter(|s| is_early || field.has(s)) else {
            return Ok(());
        };
        let old = field.editor.text().to_owned();
        self.perform(verb, &id, &seat)?;
        self.update(&id, &seat, false)?;
        self.report(&id, &seat, old, false)
    }

    fn perform(&mut self, verb: Verb, id: &str, seat: &str) -> io::Result<()> {
        let field = self.fields.get_mut(id).expect("it was looked up");
        let clipboard = self.clipboards.get(&(seat.to_owned(), false));
        if verb == Verb::Paste
            && let Some(Clipboard {
                id: from,
                text: None,
            }) = clipboard
        {
            let from = from.clone();
            return self.ask_for_text(id, seat, &from, false);
        }
        let text = clipboard.and_then(|c| c.text.as_deref());
        let secret = field.is_secret();
        let copied = verb.perform(&mut field.editor, seat, text.unwrap_or_default(), secret);
        let Some(copied) = copied else {
            return Ok(());
        };
        self.copies += 1;
        let clipboard = Clipboard {
            id: format!("copy{}", self.copies),
            text: Some(copied),
        };
        self.set_clipboard((seat.to_owned(), false), clipboard)
    }

    /// Paste what someone else has copied, once it is there.
    fn finish_drop(&mut self, drag: &str, is_taken: bool) -> io::Result<()> {
        let action = is_taken.then(|| Prop::val("action", "copy"));
        let action: Vec<_> = action.into_iter().collect();
        Emitter::new(&mut self.out).frame(|em| em.message("dropped", drag, &action))
    }

    fn ask_for_text(&mut self, id: &str, seat: &str, from: &str, is_drop: bool) -> io::Result<()> {
        let seq = self.next_hit;
        self.next_hit += 1;
        let pasting = Pasting {
            field: id.to_owned(),
            seat: seat.to_owned(),
            drag: is_drop.then(|| from.to_owned()),
        };
        self.pasting.insert(seq, pasting);
        Emitter::new(&mut self.out).frame(|em| byo_write!(em, ?paste {seq} {from} type={WANTED}))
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
        self.set_clipboard(key, Clipboard { id, text })
    }

    fn paste_selection(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let Some(clipboard) = self.clipboards.get(&(seat.to_owned(), true)) else {
            return Ok(());
        };
        let Some(text) = clipboard.text.clone() else {
            let from = clipboard.id.clone();
            return self.ask_for_text(id, seat, &from, false);
        };
        let field = self.fields.get_mut(id).expect("it was looked up");
        let old = field.editor.text().to_owned();
        field.editor.insert(seat, &text, 0, 0);
        self.update(id, seat, false)?;
        self.report(id, seat, old, false)
    }

    /// Only who was the last to copy something offers it to others.
    fn set_clipboard(&mut self, key: (String, bool), new: Clipboard) -> io::Result<()> {
        let is_primary = key.1;
        let offer = new.text.is_some().then(|| (new.id.clone(), key.0.clone()));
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
            let mut props = vec![Prop::val("seat", seat), Prop::val("types", TEXT)];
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
        let Some(props) = field.unsaved(id) else {
            return Ok(());
        };
        Emitter::new(&mut self.out).frame(|em| em.upsert("state", &state, props))
    }

    /// Show the new state of a field, and where the seat is in it.
    fn update(&mut self, id: &str, seat: &str, has_left: bool) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let caret = field.caret_id(seat);
        Emitter::new(&mut self.out).frame(|em| {
            field.update(em)?;
            if has_left {
                return Ok(());
            }
            em.message("reveal", &caret, &[] as &[Prop])
        })?;
        self.save(id)?;
        match has_left {
            true => Ok(()),
            false => self.offer_selection(id, seat),
        }
    }

    /// Tell the app about its content, if that has changed.
    fn report(&mut self, id: &str, seat: &str, old: String, commit: bool) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let text = field.editor.text().to_owned();
        let input = (text != old && field.wants(&EventKind::Input)).then_some("input");
        let is_here = field.has(seat);
        let change = commit && text != field.committed && field.wants(&EventKind::Change);
        if input.is_some() {
            field.expect_echo(&text);
        }
        if commit {
            field.committed.clone_from(&text);
        }
        for kind in input.into_iter().chain(change.then_some("change")) {
            let next = self.sequences.entry(kind).or_default();
            let seq = *next;
            *next += 1;
            let value = text.as_str();
            let mut props = vec![Prop::val("value", value), Prop::val("seat", seat)];
            // It has lost the focus already otherwise.
            props.extend((kind == "change" && is_here).then(|| Prop::flag("entered")));
            Emitter::new(&mut self.out).frame(|em| em.event(kind, seq, id, &props))?;
        }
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
        match hit.kind {
            HitKind::Word => field.editor.select_word(seat, position),
            kind => field
                .editor
                .put_caret(seat, position, kind == HitKind::Extend),
        }
        match hit.kind {
            HitKind::Paste => self.paste_selection(&hit.field, seat),
            HitKind::Drop => match &hit.drag {
                Some(drag) => self.ask_for_text(&hit.field, seat, drag, true),
                None => Ok(()),
            },
            _ => self.update(&hit.field, seat, false),
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "text".into());
    let mut daemon = Daemon::new(io::stdout(), client);
    daemon.has_primary = !std::env::args().any(|a| a == "--no-primary");
    Emitter::new(io::stdout())
        .frame(|em| {
            byo_write!(em,
                #claim text-field
                #observe clipboard
                #handle text-field?focus,text-field?blur,text-field?text,text-field?compose
            )?;
            for name in verb::NAMES {
                em.handle(&format!("text-field?{name}"))?;
            }
            Ok(())
        })
        .expect("can't write to stdout");

    let mut scanner = Scanner::new();
    let mut buffer = [0u8; 8192];
    loop {
        match io::stdin().lock().read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => scanner.feed(&buffer[..n], &mut daemon),
            Err(e) => {
                tracing::warn!("can't read stdin: {e}");
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests;
