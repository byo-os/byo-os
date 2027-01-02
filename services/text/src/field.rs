//! A text field, and what it looks like.
//!
//! What is between two line breaks is a `text` of its own. Carets and so on are marks in it, which the
//! compositor draws where they belong. See its `TEXT.md`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, Write};
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use byo::byo_write;
use byo::emitter::Emitter;
use byo::events::EventSubscriptionSet;
use byo::protocol::{EventKind, Prop};
use byo_kit::mirror;
use byo_kit::spelling::Spelling;

use crate::choices::{Kind, List, Tokens};
use crate::edit::{Editor, SpanKind};
use crate::form::Form;
use crate::native::Shown;
use crate::rich::{BOLD, Block, CODE, ITALIC, Look, STRIKE, UNDERLINE};
use crate::touch::Touch;
use crate::verb::{Habit, Keys, Side};
use crate::vim::Vim;
use crate::{flag, prop};

/// Carets and selections of the seats in a field. The first is the usual one.
const COLORS: [(&str, &str); 5] = [
    ("bg-fg", "bg-selected"),
    ("bg-pink-400", "bg-pink-500/50"),
    ("bg-emerald-400", "bg-emerald-500/50"),
    ("bg-amber-400", "bg-amber-500/50"),
    ("bg-violet-400", "bg-violet-500/50"),
];

/// How many values an app may be behind with echoing, and how many bytes these may have. Some apps never
/// do it.
const MAX_ECHOES: usize = 256;
const MAX_ECHOED: usize = 4 << 20;

pub const TEXT: &str = "text-sm text-fg leading-[1.4]";

/// All of the text is saved whenever it changes, so there is an end to that.
const MAX_SAVED: usize = 1 << 20;

/// How high a line is, in pixels
const LINE: usize = 20;

/// A `text`: what is between two line breaks, and unfinished text in that
#[derive(Debug, Clone, PartialEq, Eq)]
struct Paragraph {
    /// It keeps this while others come and go around it.
    number: u64,
    /// Where it starts in the content, and how long it is
    start: usize,
    len: usize,
    /// Unfinished text in it: after which character of the content, and how many it has
    composed: Vec<(usize, usize)>,
    content: String,
    marks: String,
    spans: String,
    class: &'static str,
    /// For the view around it, if there is one
    around: &'static str,
    /// What is before it, in a list
    marker: String,
}

impl Paragraph {
    /// Whether nobody would see a difference
    fn looks_like(&self, other: &Self) -> bool {
        self.number == other.number
            && self.content == other.content
            && self.marks == other.marks
            && self.spans == other.spans
            && (self.class, self.around) == (other.class, other.around)
            && self.marker == other.marker
    }
}

/// What has to be saved, see [`Field::unsaved`]
#[derive(Debug, Clone, PartialEq)]
pub enum Unsaved {
    All(Vec<Prop>),
    /// Only these are different. The others are saved already.
    Some(Vec<Prop>),
    /// What was saved has to go.
    Gone,
}

/// What a seat is doing in the field, besides where it is
#[derive(Default)]
pub struct Person {
    /// Where the caret wants to be in lines when it goes up and down
    pub goal: Option<f32>,
    /// The caret is at the character before it, if it is still at that place. Where text changes its direction, that
    /// is somewhere else.
    pub upstream: Option<usize>,
    /// Moving selects, as after C-Space in Emacs.
    pub is_marking: bool,
    /// What was yanked just now, and which one that is of those that were killed
    pub yanked: Option<(Range<usize>, usize)>,
    /// Something was typed just now, so the word at the caret may only be unfinished.
    pub is_typing: bool,
    /// Something was killed just now, so what follows belongs to it.
    pub is_killing: bool,
    pub vim: Vim,
    /// When a word was selected with the pointer. Another click then is for the line.
    pub clicked: Option<Instant>,
    /// Something below it still has the focus, too.
    pub is_over: bool,
}

/// Where search fields have a magnifying glass
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchSign {
    Left,
    Right,
}

impl SearchSign {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

pub struct Field {
    pub kind: Kind,
    /// What can be in it, if that isn't any text. Its text has it, too, except for tokens.
    pub form: Option<Rc<Form>>,
    pub list: List,
    pub tokens: Tokens,
    /// What is wrong is also shown with a sign, for those who can't tell colors apart.
    pub has_shapes: bool,
    /// What is drawn besides the text
    signs: Vec<&'static str>,
    /// The sign that it has if it is for that, and whether it is there
    pub search: Option<SearchSign>,
    has_sign: bool,
    /// What one sees of it is in a view of its own, which can be larger than its place, see [`Self::can_hang`].
    hangs: bool,
    /// Whoever shows it edits the text, see `native.rs`.
    pub native: Option<Shown>,
    /// The platform draws what is around the text, see `native.rs`.
    pub has_frame: bool,
    pub prefix: String,
    pub editor: Editor,
    pub props: Vec<Prop>,
    events: EventSubscriptionSet,
    /// Seats that are selecting with the pointer.
    pub dragging: HashSet<String>,
    /// Where seats have pressed it that didn't have the focus, if it is in a toolbar
    pub pressed: HashMap<String, (f64, f64)>,
    /// The content that the app was last told is final.
    pub committed: String,
    /// The `value` prop as it was last seen.
    value: Option<String>,
    /// Seats that had the focus before this process crashed.
    returning: Vec<String>,
    /// The focus has been in the field.
    touched: bool,
    /// The props of the `state` object that is saved for it.
    saved: Vec<Prop>,
    /// Contents that the app was told about, and may set as `value`.
    echoes: VecDeque<String>,
    /// Seats in the order they came, which decides on colors.
    seats: Vec<String>,
    /// What fingers do with it
    pub touch: Option<Touch>,
    /// The seat whose caret and selection are drawn for them
    pub touched_by: Option<String>,
    /// The focus has only come now, so what someone taps isn't about the caret that was there before.
    pub is_entered: bool,
    /// What is shown
    paragraphs: Vec<Paragraph>,
    next: u64,
    has_status: bool,
    pub people: HashMap<String, Person>,
    keys: Keys,
    pub spelling: Rc<Spelling>,
    /// What each seat was last told about how what it types looks
    pub formats: HashMap<String, String>,
    /// Where the app was last told that each seat is
    pub told: HashMap<String, (usize, usize, usize)>,
    /// What the app has marked, such as what was searched for
    pub marked: Vec<Range<usize>>,
    /// The word that is being read aloud
    pub spoken: Option<Range<usize>>,
}

/// IDs of all parts are in the namespace of the daemon, so they have to say which
/// client the field is from. See `expansion_prefix` in the controls daemon.
pub fn id_prefix(id: &str) -> String {
    match id.split_once(':') {
        Some((client, local)) => format!("{}_-{local}", client.replace('_', "__")),
        None => id.to_owned(),
    }
}

impl Field {
    pub fn new(id: &str, props: &[Prop]) -> Self {
        let kind = Kind::new(prop(props, "kind").unwrap_or_default());
        let form = Form::new(props)
            .filter(|_| kind != Kind::Tokens)
            .map(Rc::new);
        let text = prop(props, "value").or(prop(props, "default-value"));
        let shown = form.as_ref().zip(text).map(|(f, t)| f.show(t));
        let text = shown.as_deref().or(text);
        let mut editor = Editor::new("", flag(props, "multiline"));
        editor.is_rich = is_rich(props);
        editor.set_rich_text(
            text.unwrap_or_default(),
            prop(props, "spans").unwrap_or_default(),
            prop(props, "paragraphs").unwrap_or_default(),
        );
        let mut field = Self {
            kind,
            form: None,
            list: List::default(),
            tokens: Tokens::default(),
            has_shapes: false,
            signs: Vec::new(),
            search: None,
            has_sign: false,
            hangs: false,
            native: None,
            has_frame: false,
            prefix: id_prefix(id),
            committed: editor.snapshot(),
            value: prop(props, "value").map(str::to_owned),
            editor,
            props: Vec::new(),
            events: EventSubscriptionSet::default(),
            dragging: HashSet::new(),
            pressed: HashMap::new(),
            returning: Vec::new(),
            touched: false,
            saved: Vec::new(),
            echoes: VecDeque::new(),
            seats: Vec::new(),
            touch: None,
            touched_by: None,
            is_entered: false,
            paragraphs: Vec::new(),
            next: 0,
            has_status: false,
            people: HashMap::new(),
            keys: Keys::default(),
            spelling: Rc::default(),
            formats: HashMap::new(),
            told: HashMap::new(),
            marked: Vec::new(),
            spoken: None,
        };
        // Its text may be that of one of the options.
        if kind == Kind::Combo {
            field.props = props.to_vec();
            field.set_choices();
            if let Some(label) = field.label_of(field.editor.text()).map(str::to_owned) {
                field.editor.set_text(&label);
                field.committed = label;
            }
        }
        field
    }

    /// Whether someone has been in it
    pub fn is_touched(&self) -> bool {
        self.touched
    }

    /// Whether anything is known about what it can have in it
    pub fn has_form(&self) -> bool {
        self.form.is_some() || self.kind != Kind::Field
    }

    /// What an app gets as the value for a text in it
    pub fn said_for(&self, text: &str) -> String {
        match &self.form {
            Some(form) if form.amount().is_some() => form.plain(text),
            _ => self.value_of(text).unwrap_or(text).to_owned(),
        }
    }

    /// What it shows for a value
    fn shown_for(&self, value: &str) -> String {
        match &self.form {
            Some(form) => form.show(value),
            None => self.label_of(value).unwrap_or(value).to_owned(),
        }
    }

    /// Whether it says what can be in it, even if nobody knows what that means here
    pub fn wants_form(&self) -> bool {
        ["format", "mask"]
            .iter()
            .any(|n| prop(&self.props, n).is_some())
    }

    /// Numbers are written in another way now, or the country is another one.
    pub fn follow_region(&mut self) {
        let old = self.form.take();
        self.set_form();
        // Those of tokens, too
        self.set_choices();
        let text = self.editor.text();
        let new = match (old, &self.form) {
            (Some(old), Some(form)) if old.amount().is_some() => form.show(&old.plain(text)),
            // There was no form for it before someone said which country it is.
            (None, Some(form)) => form.show(text),
            _ => return,
        };
        if new != text {
            self.editor.set_text(&new);
            self.committed = new;
        }
    }

    fn set_form(&mut self) {
        let form =
            Form::new(&self.props).filter(|_| self.kind != Kind::Tokens && !self.editor.is_rich);
        self.form = form.map(Rc::new);
        self.editor.form.clone_from(&self.form);
        let first = self.separators().chars().next().unwrap_or(',');
        self.editor.line_break = (self.kind == Kind::Tokens).then_some(first);
    }

    /// Someone is done with it, so what was typed gets its last form.
    pub fn settle(&mut self, seat: &str) {
        if let Some(form) = &self.form {
            let text = form.finish(self.editor.text());
            self.editor.settle(seat, &text);
        }
        if self.kind == Kind::Combo && self.has_flag("strict") {
            let text = self.editor.text().to_owned();
            let known = match text.is_empty() {
                true => Some(text.clone()),
                false => self.known_label(&text),
            };
            let new = known.unwrap_or_else(|| self.committed.clone());
            self.editor.settle(seat, &new);
        }
        self.take_tokens(seat, true);
    }

    /// Why what is in it isn't right, if it isn't
    pub fn problem(&self) -> Option<&'static str> {
        let text = self.editor.text();
        let is_empty = text.is_empty() && self.tokens.is_empty();
        if is_empty && self.has_flag("required") {
            return Some("missing");
        }
        self.form.as_ref().and_then(|f| f.problem(text))
    }

    /// Whether it looks like that. Nobody is told while they are typing, or before they have been there.
    pub fn looks_wrong(&self) -> bool {
        let is_done = self.seats.is_empty() && (self.touched || !self.editor.text().is_empty());
        self.has_flag("invalid") || is_done && self.problem().is_some()
    }

    /// What is shown while it is empty
    pub fn placeholder(&self) -> Option<String> {
        let own = prop(&self.props, "placeholder").map(str::to_owned);
        let hint = || self.form.as_ref().and_then(|f| f.hint());
        let is_free = self.tokens.is_empty();
        own.or_else(hint).filter(|_| is_free)
    }

    /// Which keys someone needs for it
    pub fn purpose(&self) -> Option<&str> {
        let own = prop(&self.props, "purpose");
        own.or_else(|| self.form.as_ref().map(|f| f.purpose()))
    }

    /// What is next to the text, such as the sign of a currency, and what says that something is wrong
    fn draw_signs<W: Write>(&mut self, em: &mut Emitter<W>, is_end: bool) -> io::Result<()> {
        let amount = self.form.as_ref().and_then(|f| f.amount());
        let has_sign = self.looks_wrong() && self.has_shapes;
        let own = match is_end {
            false => amount.map_or("", |a| &a.before),
            true => amount.map_or("", |a| &a.after),
        };
        let name = if is_end { "after" } else { "before" };
        let id = format!("{}-{name}", self.prefix);
        let had = |signs: &mut Vec<&str>, name: &str| {
            let old = signs.len();
            signs.retain(|s| *s != name);
            signs.len() < old
        };
        if !own.is_empty() {
            had(&mut self.signs, name);
            self.signs.push(name);
            let space = if is_end { "ms-1" } else { "me-1" };
            let class = format!(
                "text-sm text-fg-muted shrink-0 whitespace-nowrap select-none pointer-events-none {space}"
            );
            byo_write!(em, +text {id.as_str()} content={own} class={class})?;
        } else if had(&mut self.signs, name) {
            em.destroy("text", &id)?;
        }
        if !is_end {
            return Ok(());
        }
        let id = format!("{}-wrong", self.prefix);
        if has_sign {
            had(&mut self.signs, "wrong");
            self.signs.push("wrong");
            return wrong_sign(em, &id, "ms-1");
        }
        match had(&mut self.signs, "wrong") {
            true => em.destroy("view", &id),
            false => Ok(()),
        }
    }

    /// What a field was like before a crash, from its [`Self::unsaved`].
    pub fn restored(id: &str, saved: &[Prop]) -> Self {
        let mut field = Self::new(id, &[]);
        field.editor.is_multiline = flag(saved, "multiline");
        field.editor.is_rich = is_rich(saved);
        field.editor.set_rich_text(
            prop(saved, "text").unwrap_or_default(),
            prop(saved, "spans").unwrap_or_default(),
            prop(saved, "paragraphs").unwrap_or_default(),
        );
        field.committed = prop(saved, "committed").unwrap_or_default().to_owned();
        field.value = prop(saved, "value").map(str::to_owned);
        field.kind = Kind::new(prop(saved, "kind").unwrap_or_default());
        let values = prop(saved, "values").unwrap_or_default();
        field.tokens.restore(values, prop(saved, "said-values"));
        for seat in prop(saved, "seats").unwrap_or_default().split(", ") {
            let mut words = seat.split(' ');
            let name = words.next().unwrap_or_default();
            let mut position = || words.next()?.parse().ok();
            if let (Some(anchor), Some(head)) = (position(), position()) {
                field.editor.put_caret(name, anchor, false);
                field.editor.put_caret(name, head, true);
                field.returning.push(name.to_owned());
            }
        }
        field.touched = true;
        // There is an object for it.
        field.saved = vec![Prop::val("for", id)];
        field
    }

    /// The ID of the object that [`Self::unsaved`] is for.
    pub fn state_id(&self) -> String {
        format!("{}-state", self.prefix)
    }

    /// Props with all that the app doesn't know, if they have changed. Passwords aren't
    /// saved. What was saved has to go if there are none, such as if the text is too long by now.
    pub fn unsaved(&mut self, id: &str) -> Option<Unsaved> {
        if !self.touched {
            return None;
        }
        // It can become a password later.
        if self.is_secret() || self.editor.text().len() > MAX_SAVED {
            let had_some = !std::mem::take(&mut self.saved).is_empty();
            return had_some.then_some(Unsaved::Gone);
        }
        let seats = self.seats.iter().filter_map(|name| {
            let seat = self.editor.seats.get(name)?;
            Some(format!("{name} {} {}", seat.anchor, seat.head))
        });
        let mut props = vec![
            Prop::val("for", id),
            Prop::val("text", self.editor.text()),
            Prop::val("committed", self.committed.as_str()),
            Prop::val("seats", seats.collect::<Vec<_>>().join(", ")),
        ];
        props.extend(self.value.as_deref().map(|v| Prop::val("value", v)));
        if self.kind != Kind::Field {
            props.push(Prop::val("kind", self.kind.name()));
            props.push(Prop::val("values", self.tokens.values()));
            let said = self.tokens.said();
            props.extend(said.map(|s| Prop::val("said-values", s)));
        }
        props.extend(self.editor.is_multiline.then(|| Prop::flag("multiline")));
        if self.editor.is_rich {
            let (spans, paragraphs) = self.editor.styles();
            props.push(Prop::flag("rich"));
            props.push(Prop::val("spans", spans));
            props.push(Prop::val("paragraphs", paragraphs));
        }
        if props == self.saved {
            return None;
        }
        // Texts can be long, and often only the caret is somewhere else.
        let has_same_keys = props.len() == self.saved.len()
            && props
                .iter()
                .zip(&self.saved)
                .all(|(a, b)| a.key() == b.key());
        let new = match has_same_keys {
            true => {
                let pairs = props.iter().zip(&self.saved).filter(|(a, b)| a != b);
                Unsaved::Some(pairs.map(|(a, _)| a.clone()).collect())
            }
            false => Unsaved::All(props.clone()),
        };
        self.saved = props;
        Some(new)
    }

    /// The seats that get the focus when the field is new to the compositor, because
    /// that or this process has crashed. Until someone was there, the app decides.
    pub fn autofocus(&self) -> Option<Prop> {
        if !self.touched {
            return flag(&self.props, "autofocus").then(|| Prop::flag("autofocus"));
        }
        let seats: Vec<_> = self.seats.iter().chain(&self.returning).cloned().collect();
        (!seats.is_empty()).then(|| Prop::val("autofocus", seats.join(" ")))
    }

    /// Whether it is on a phone, as the orchestrator says with `?expand`
    pub fn is_on_phone(&self) -> bool {
        byo_kit::device::says_phone(&self.props)
    }

    /// One line to search for something
    pub fn is_search(&self) -> bool {
        prop(&self.props, "purpose") == Some("search") && !self.editor.is_multiline
    }

    /// The magnifying glass, if the theme has one
    fn draw_search_sign<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        let id = format!("{}-sign", self.prefix);
        let Some(sign) = self.search.filter(|_| self.is_search()) else {
            return match std::mem::take(&mut self.has_sign) {
                true => em.destroy("icon", &id),
                false => Ok(()),
            };
        };
        self.has_sign = true;
        let side = match sign {
            SearchSign::Left => "start-1.5",
            SearchSign::Right => "end-1.5",
        };
        let props = [
            Prop::val("name", "sf:magnifyingglass fd:system-search"),
            Prop::val("size", "14"),
            Prop::val(
                "class",
                format!("absolute {side} top-0 bottom-0 my-auto w-3.5 h-3.5 pointer-events-none"),
            ),
        ];
        em.upsert("icon", &id, &props)
    }

    pub fn set_props(&mut self, props: &[Prop]) {
        self.props = props.to_vec();
        self.editor.is_multiline = flag(props, "multiline");
        self.events = EventSubscriptionSet::parse(prop(props, "events").unwrap_or("input, change"));
        self.editor.is_rich = is_rich(props);
        self.editor.is_read_only = flag(props, "read-only");
        self.set_form();
        self.set_choices();
        let of = |name| prop(props, name).unwrap_or_default();
        let (spans, paragraphs) = (of("spans"), of("paragraphs"));
        // The same as [`Editor::snapshot`]
        let value = prop(props, "value").map(|v| match self.editor.is_rich {
            true => format!("{v}\0{spans}\0{paragraphs}"),
            false => v.to_owned(),
        });
        if value == self.value {
            return;
        }
        self.value.clone_from(&value);
        let Some(value) = value else { return };
        // Apps often set what they were just told, which may be old by now. That
        // mustn't undo what was typed since.
        if let Some(index) = self.echoes.iter().position(|e| *e == value) {
            self.echoes.drain(..=index);
            return;
        }
        if self.has_form() {
            let (shown, text) = (self.shown_for(&value), self.editor.text());
            // It may be the same number, as it looks while someone types it.
            if shown != text && self.said_for(&shown) != self.said_for(text) {
                self.editor.set_text(&shown);
                self.committed = shown;
            }
            return;
        }
        if value != self.editor.snapshot() {
            let text = value.split('\0').next().unwrap_or_default();
            self.editor.set_rich_text(text, spans, paragraphs);
            self.committed = self.editor.snapshot();
        }
    }

    pub fn expect_echo(&mut self, text: &str) {
        self.echoes.push_back(text.to_owned());
        let mut size: usize = self.echoes.iter().map(String::len).sum();
        while self.echoes.len() > 1 && (self.echoes.len() > MAX_ECHOES || size > MAX_ECHOED) {
            size -= self.echoes.pop_front().map_or(0, |e| e.len());
        }
    }

    pub fn wants(&self, kind: &EventKind) -> bool {
        self.events.contains(kind)
    }

    /// What the app has said about something that only others need, such as `enter`
    pub fn said(&self, name: &str) -> Option<&str> {
        prop(&self.props, name)
    }

    pub fn is_secret(&self) -> bool {
        prop(&self.props, "purpose") == Some("password")
    }

    pub fn has_flag(&self, name: &str) -> bool {
        flag(&self.props, name)
    }

    /// Lines go on to the right, instead of wrapping.
    pub fn is_unwrapped(&self) -> bool {
        self.editor.is_multiline && prop(&self.props, "wrap") == Some("off")
    }

    /// The app shows one itself.
    pub fn has_no_menu(&self) -> bool {
        prop(&self.props, "menu") == Some("none")
    }

    pub fn set_keys(&mut self, keys: Keys) {
        if keys != self.keys {
            for (seat, person) in &mut self.people {
                person.vim.reset(&mut self.editor, seat);
            }
            self.keys = keys;
        }
    }

    pub fn has_vim(&self) -> bool {
        self.keys.habit == Habit::Vim && !self.is_secret()
    }

    pub fn person(&mut self, seat: &str) -> &mut Person {
        let is_multiline = self.editor.is_multiline;
        let person = || Person {
            vim: Vim::new(is_multiline),
            ..Person::default()
        };
        self.people.entry(seat.to_owned()).or_insert_with(person)
    }

    /// The pointer or a message has moved the caret of a seat.
    /// Whether the caret of someone is at the character before it
    pub fn is_upstream(&self, seat: &str, at: usize) -> bool {
        self.people
            .get(seat)
            .is_some_and(|p| p.upstream == Some(at))
    }

    /// Where the text changes its direction, the caret stays at what was typed.
    pub fn stay_at_typed(&mut self, seat: &str) {
        let head = self.editor.seat(seat).head;
        let paragraph = self.editor.paragraph(head);
        let side = Side::of(&self.editor.text()[paragraph]);
        let is_mixed = matches!(side, Side::Mixed { .. }) && !self.is_secret();
        self.person(seat).upstream = is_mixed.then_some(head);
    }

    pub fn moved(&mut self, seat: &str) {
        let has_vim = self.has_vim();
        let person = self.person(seat);
        person.goal = None;
        person.upstream = None;
        person.is_typing = false;
        person.is_marking = false;
        person.yanked = None;
        person.is_killing = false;
        let mut vim = std::mem::take(&mut person.vim);
        if has_vim {
            vim.sync(&mut self.editor, seat);
        }
        self.person(seat).vim = vim;
    }

    pub fn focus(&mut self, seat: &str) {
        self.person(seat);
        self.touched = true;
        self.editor.seat(seat);
        if !self.has(seat) {
            self.seats.push(seat.to_owned());
        }
    }

    pub fn has(&self, seat: &str) -> bool {
        self.seats.iter().any(|s| s == seat)
    }

    /// It is among the buttons of a toolbar, where one can also drag the window. So a press may be
    /// for that, as long as nobody types there.
    pub fn waits_for_click(&self) -> bool {
        prop(&self.props, "variant") == Some("bubble")
    }

    pub fn seats(&self) -> &[String] {
        &self.seats
    }

    pub fn only_seat(&self) -> Option<&str> {
        match &self.seats[..] {
            [seat] => Some(seat),
            _ => None,
        }
    }

    pub fn blur(&mut self, seat: &str) {
        if let Some(mut person) = self.people.remove(seat) {
            person.vim.reset(&mut self.editor, seat);
        }
        self.editor.seats.remove(seat);
        self.dragging.remove(seat);
        self.seats.retain(|s| s != seat);
    }

    fn text_id(&self, number: u64) -> String {
        format!("{}-t{number}", self.prefix)
    }

    /// The `text` that a position is in, and the character in that
    pub fn place_of(&self, position: usize) -> Option<(String, usize)> {
        let is_before = |p: &&Paragraph| p.start <= position;
        let paragraph = self.paragraphs.iter().rev().find(is_before)?;
        let end = position.min(paragraph.start + paragraph.len);
        let text = self.editor.text().get(paragraph.start..end)?;
        let index = text.chars().count();
        let before = paragraph.composed.iter().filter(|(at, _)| *at < index);
        let composed: usize = before.map(|(_, len)| len).sum();
        Some((self.text_id(paragraph.number), index + composed))
    }

    /// Where the caret of a seat is, in the same way. It can be in unfinished text.
    pub fn caret_of(&self, seat: &str) -> Option<(String, usize)> {
        let selection = self.editor.seats.get(seat)?;
        let (id, index) = self.place_of(selection.head)?;
        let inside = selection.composition.as_ref().map_or(0, |c| c.cursor);
        Some((id, index + inside))
    }

    /// Where in the content the character `index` of a part is.
    pub fn position(&self, part: &str, index: usize) -> Option<usize> {
        let (_, name) = part.rsplit_once('-')?;
        let number = name.strip_prefix('t')?.parse::<u64>().ok()?;
        let paragraph = self.paragraphs.iter().find(|p| p.number == number)?;
        let mut before = 0;
        for (at, len) in &paragraph.composed {
            if index > at + before {
                before += (index - at - before).min(*len);
            }
        }
        let end = paragraph.start + paragraph.len;
        let end = end.min(self.editor.text().len());
        let start = paragraph.start.min(end);
        Some(self.editor.after(start, index - before).min(end))
    }

    /// What is shown for a piece of text.
    fn shown_text(&self, text: &str) -> String {
        if self.is_secret() {
            return "•".repeat(text.chars().count());
        }
        // There is no font with tabs. This is about as wide.
        if self.editor.is_multiline && !self.is_unwrapped() {
            return text.replace('\t', "\u{2003}");
        }
        if self.editor.is_multiline {
            return text.replace('\t', "\u{2003}").replace(' ', "\u{a0}");
        }
        // Lines don't end at these.
        text.replace(' ', "\u{a0}")
    }

    /// The `lang` prop, or else Japanese or Korean if there are characters that only
    /// they have. The compositor guesses the same for each text by itself.
    fn lang(&self) -> String {
        let seats = self.editor.seats.values();
        let composing = seats.filter_map(|s| Some(s.composition.as_ref()?.text.as_str()));
        let guess = std::iter::once(self.editor.text())
            .chain(composing)
            .flat_map(str::chars)
            .find_map(|c| match c {
                '\u{3041}'..='\u{30ff}' => Some("ja"),
                '\u{ac00}'..='\u{d7a3}' => Some("ko"),
                _ => None,
            });
        prop(&self.props, "lang")
            .or(guess)
            .unwrap_or_default()
            .into()
    }

    /// Whether someone may want to know what is spelled wrong
    fn has_spelling(&self) -> bool {
        let purpose = prop(&self.props, "purpose").unwrap_or("text");
        self.touched
            && !self.is_secret()
            && !self.has_form()
            && purpose == "text"
            && prop(&self.props, "variant") != Some("inline")
            && !matches!(prop(&self.props, "spelling"), Some("off" | "false"))
    }

    /// The word at a position, if it is wrong
    pub fn wrong_at(&self, position: usize) -> Option<Range<usize>> {
        let line = self.editor.paragraph(position);
        let wrong = match self.has_spelling() {
            true => self.spelling.wrong(&self.editor.text()[line.clone()]),
            false => Vec::new(),
        };
        let mut wrong = wrong.into_iter();
        let here = |r: Range<usize>| line.start + r.start..line.start + r.end;
        wrong.find_map(|r| Some(here(r)).filter(|r| (r.start..=r.end).contains(&position)))
    }

    /// Everything as it should be shown, without numbers
    fn wanted(&self) -> Vec<Paragraph> {
        let text = self.editor.text();
        let seats: Vec<_> = self
            .seats
            .iter()
            .filter_map(|s| Some((s, self.editor.seats.get(s)?)))
            .zip(COLORS.iter().cycle())
            .collect();
        let mut all = Vec::new();
        let mut start = 0;
        let mut number = 0;
        let mut walk = self.editor.looks();
        for line in text.split('\n') {
            let end = start + line.len();
            let count = |to: usize| text[start..to].chars().count();
            let mut content = self.shown_text(line);
            let mut marks: Vec<String> = Vec::new();
            let mut spans: Vec<String> = Vec::new();
            let mut looks: Vec<(Range<usize>, String)> = Vec::new();
            for (part, look) in walk.within(start..end) {
                let class = look_class(&look);
                if !class.is_empty() {
                    looks.push((count(part.start)..count(part.end), class));
                }
            }
            // Unfinished text, from left to right
            let mut composing: Vec<_> = seats
                .iter()
                .filter(|((_, s), _)| (start..=end).contains(&s.head))
                .filter_map(|((_, s), _)| Some((count(s.head), s.composition.as_ref()?)))
                .collect();
            composing.sort_by_key(|(at, _)| *at);
            let mut composed: Vec<(usize, usize)> = Vec::new();
            for (at, composition) in composing {
                let before: usize = composed.iter().map(|(_, len)| len).sum();
                let at_byte = content.char_indices().nth(at + before);
                let at_byte = at_byte.map_or(content.len(), |(i, _)| i);
                let new = composition.text.replace(' ', "\u{a0}");
                content.insert_str(at_byte, &new);
                let len = new.chars().count();
                compose(composition, at + before, len, &mut marks, &mut spans);
                composed.push((at, len));
            }
            // Where a character of the content is shown, after what is composed there or not
            let shift = |index: usize, is_after: bool| {
                let is_there = |at: usize| at < index || (is_after && at == index);
                let before = composed.iter().filter(|(at, _)| is_there(*at));
                index + before.map(|(_, len)| len).sum::<usize>()
            };
            for (range, class) in looks {
                let (from, to) = (shift(range.start, true), shift(range.end, false));
                spans.push(format!("{from}-{to} {class}"));
                if class.contains("font-mono") {
                    marks.push(format!("{from}-{to} bg-control rounded-sm"));
                }
            }
            // They are in order, and may be from before the last change.
            let first = self.marked.partition_point(|m| m.end <= start);
            for mark in self.marked[first..].iter().take_while(|m| m.start < end) {
                let part = mark.start.max(start)..mark.end.min(end);
                if text.get(start..part.start).is_some() && text.get(start..part.end).is_some() {
                    let from = shift(count(part.start), true);
                    let to = shift(count(part.end), false);
                    marks.push(format!("{from}-{to} bg-warning/40 rounded-sm"));
                }
            }
            let spoken = self
                .spoken
                .iter()
                .filter(|w| w.start < end && w.end > start);
            for word in spoken {
                let part = word.start.max(start)..word.end.min(end);
                if text.get(start..part.start).is_some() && text.get(start..part.end).is_some() {
                    let from = shift(count(part.start), true);
                    let to = shift(count(part.end), false);
                    marks.push(format!("{from}-{to} bg-accent/25 rounded-sm"));
                }
            }
            let block = walk.at(end).block;
            number = if block == Block::Number {
                number + 1
            } else {
                0
            };
            if self.has_spelling() && block != Block::Code {
                // What someone is typing isn't finished yet.
                let is_new = |end: usize| {
                    seats.iter().any(|((seat, selection), _)| {
                        let person = self.people.get(*seat);
                        selection.head == end && person.is_some_and(|p| p.is_typing)
                    })
                };
                let wrong = self.spelling.wrong(line).into_iter();
                let wrong = wrong.map(|r| start + r.start..start + r.end);
                for word in wrong.filter(|r| !is_new(r.end)) {
                    let from = shift(count(word.start), true);
                    let to = shift(count(word.end), false);
                    marks.push(format!(
                        "{from}-{to} border-b-2 border-dotted border-danger"
                    ));
                }
            }
            for ((seat, selection), (caret, back)) in &seats {
                let range = selection.range();
                if range.start < range.end && range.start <= end && range.end > start {
                    let from = shift(count(range.start.max(start)), true);
                    let to = shift(count(range.end.min(end)), false);
                    // One sees that empty lines are selected as well.
                    let to = if line.is_empty() { from + 1 } else { to };
                    marks.push(format!("{from}-{to} {back}"));
                }
                let has_fingers = self.touched_by.as_ref() == Some(*seat);
                if has_fingers && !range.is_empty() {
                    // Both ends look the same, with a grip at each.
                    let ends = [(range.start, ""), (range.end, " upstream")];
                    let ends = ends.iter().filter(|(at, _)| (start..=end).contains(at));
                    marks.extend(
                        ends.map(|(at, side)| {
                            format!("{} bg-accent{side}", shift(count(*at), false))
                        }),
                    );
                    continue;
                }
                let caret = if has_fingers { "bg-accent" } else { caret };
                let person = self.people.get(*seat).filter(|_| self.has_vim());
                let block = person.and_then(|p| p.vim.block(&self.editor, seat));
                let at = block.unwrap_or(selection.head);
                if !(start..=end).contains(&at) {
                    continue;
                }
                let inside = selection.composition.as_ref().map_or(0, |c| c.cursor);
                let index = shift(count(at), false) + inside;
                marks.push(match block {
                    Some(_) if line.is_empty() || at < end => {
                        format!("{index}-{} {caret}/50 rounded-sm", index + 1)
                    }
                    Some(_) => format!("{index} w-[8px] {caret}/50"),
                    None if inside == 0 && self.is_upstream(seat, at) => {
                        format!("{index} {caret} upstream")
                    }
                    None => format!("{index} {caret}"),
                });
            }
            all.push(Paragraph {
                number: 0,
                start,
                len: line.len(),
                composed,
                content,
                marks: marks.join(", "),
                spans: spans.join(", "),
                class: block_class(block).0,
                around: block_class(block).1,
                marker: match block {
                    Block::Bullet => "•".into(),
                    Block::Number => format!("{number}."),
                    _ => String::new(),
                },
            });
            start = end + 1;
        }
        if let [only] = &mut all[..]
            && only.content.is_empty()
            && only.marker.is_empty()
        {
            only.content = self.placeholder().unwrap_or_default();
            only.class = PLACEHOLDER;
        }
        for paragraph in &mut all {
            // It would have no height otherwise.
            if paragraph.content.is_empty() {
                paragraph.content.push(' ');
            }
        }
        all
    }

    /// What the `text` of a paragraph is like
    fn text_props(&self, paragraph: &Paragraph, lang: &str) -> Vec<Prop> {
        let shape = match self.editor.is_multiline {
            true if self.is_unwrapped() => "whitespace-nowrap shrink-0",
            // Arabic and Hebrew begin at the right, whatever the language of everything else is.
            true => "break-words inline-full text-auto",
            false if self.is_at_end() => "whitespace-nowrap shrink-0 ms-auto",
            false => "whitespace-nowrap shrink-0",
        };
        let more = prop(&self.props, "text-class").unwrap_or_default();
        let class = format!("{shape} {TEXT} {more} {}", paragraph.class);
        let mut props = vec![
            Prop::val("content", paragraph.content.as_str()),
            Prop::val("class", class),
        ];
        // Code stays in the font for that.
        let is_code = paragraph.class.contains("font-mono");
        let family = prop(&self.props, "font-family").filter(|_| !is_code);
        let family = family.unwrap_or_default();
        let more = [
            ("font-family", family),
            ("lang", lang),
            ("marks", paragraph.marks.as_str()),
            ("spans", paragraph.spans.as_str()),
        ];
        let more = more.into_iter().filter(|(_, v)| !v.is_empty());
        props.extend(more.map(|(k, v)| Prop::val(k, v)));
        // Screen readers say it as the name of the field, not as what someone has written.
        if paragraph.class == PLACEHOLDER {
            props.push(Prop::val("aria-hidden", "true"));
        }
        props
    }

    /// The same for a copy of it
    pub fn copy_of(&self, id: &str) -> Option<Vec<Prop>> {
        let mut all = self.paragraphs.iter();
        let paragraph = all.find(|p| self.text_id(p.number) == id)?;
        Some(self.text_props(paragraph, &self.lang()))
    }

    /// Show the paragraphs, those that are new, or have changed. With `is_new`, that is all of them.
    fn lines<W: Write>(&mut self, em: &mut Emitter<W>, is_new: bool) -> io::Result<()> {
        let mut wanted = self.wanted();
        let old = std::mem::take(&mut self.paragraphs);
        // What is the same at the start and at the end stays what it is.
        let is_same = |(a, b): &(&Paragraph, &Paragraph)| a.content == b.content;
        let least = old.len().min(wanted.len());
        let first = old.iter().zip(&wanted).take_while(is_same).count();
        let last = old.iter().rev().zip(wanted.iter().rev());
        let last = last.take(least - first).take_while(is_same).count();
        let (old_end, new_end) = (old.len() - last, wanted.len() - last);
        for (i, paragraph) in wanted.iter_mut().enumerate() {
            let known = match i {
                i if i >= new_end => old.get(old_end + i - new_end),
                i if i < old_end => old.get(i),
                _ => None,
            };
            paragraph.number = known.map_or(u64::MAX, |p| p.number);
            if known.is_none() {
                paragraph.number = self.next;
                self.next += 1;
            }
        }
        // Views around them have what kind of paragraph it is, and what is before it in a list.
        let is_rich = self.editor.is_rich;
        let kind = if is_rich { "view" } else { "text" };
        let outer = |number: u64| match is_rich {
            true => format!("{}-p{number}", self.prefix),
            false => self.text_id(number),
        };
        let by_number: HashMap<u64, &Paragraph> = old.iter().map(|p| (p.number, p)).collect();
        let is_known = |number: u64| !is_new && by_number.contains_key(&number);
        let kept: HashSet<u64> = wanted.iter().map(|p| p.number).collect();
        for paragraph in &old {
            if !kept.contains(&paragraph.number) {
                em.destroy(kind, &outer(paragraph.number))?;
            }
        }
        // Parts don't know what is around them, which can tell the language.
        let lang = self.lang();
        for (i, paragraph) in wanted.iter().enumerate() {
            let id = self.text_id(paragraph.number);
            let known = by_number.get(&paragraph.number).copied();
            let known = known.filter(|_| !is_new);
            if known.is_some_and(|k| k.looks_like(paragraph)) {
                // Something new goes next to it.
                let next = wanted.get(i + 1).is_some_and(|n| !is_known(n.number));
                let before = i > 0 && !is_known(wanted[i - 1].number);
                if next || before {
                    em.patch(kind, &outer(paragraph.number), &[] as &[Prop])?;
                }
                continue;
            }
            let props = self.text_props(paragraph, &lang);
            if !is_rich {
                em.upsert("text", &id, &props)?;
                continue;
            }
            let class = format!(
                "relative shrink-0 inline-full flex-col {}",
                paragraph.around
            );
            let class = [Prop::val("class", class)];
            em.upsert_with("view", &outer(paragraph.number), &class, |em| {
                em.upsert("text", &id, &props)?;
                let marker = format!("{}-m{}", self.prefix, paragraph.number);
                let text = format!("{marker}-text");
                match (paragraph.marker.as_str(), known.map(|k| k.marker.as_str())) {
                    ("", None | Some("")) => Ok(()),
                    ("", _) => em.destroy("view", &marker),
                    (content, _) => byo_write!(em,
                        +view {marker.as_str()} class="absolute start-0 top-0 w-5 flex-row justify-end" {
                            +text {text.as_str()} content={content}
                                class={format!("select-none whitespace-nowrap {TEXT}")}
                        }
                    ),
                }
            })?;
        }
        self.paragraphs = wanted;
        Ok(())
    }

    /// Whether it is for searching in a toolbar, which is horizontal also if the interface goes down. There, nobody could read a line of
    /// Mongolian while they type it, so it hangs down from the toolbar as long as it has the focus.
    fn can_hang(&self) -> bool {
        let is_bubble = prop(&self.props, "variant") == Some("bubble");
        mirror::is_vertical()
            && is_bubble
            && self.is_search()
            && !self.is_framed()
            && !self.is_native()
    }

    /// What one sees of a field that can hang down
    fn pill_class(&self) -> String {
        let place = match self.seats.is_empty() {
            true => "w-full h-full",
            false => "w-tool-field h-[280px] flow-vertical shadow-lg",
        };
        let look = self.bubble_look();
        format!("relative flex items-center shrink-0 {place} {look}")
    }

    fn bubble_look(&self) -> String {
        let has_focus = !self.seats.is_empty();
        let focus = match has_focus {
            true => "skin-field-bubble-focus",
            false => "",
        };
        // A theme where these aren't round has another space at the sides.
        format!(
            "px-3.5 skin-field-bubble {focus} {} {} {}",
            self.search_class(),
            self.faint_class(),
            self.space()
        )
    }

    /// Themes can have others for searching, on top of the usual ones.
    fn search_class(&self) -> &'static str {
        match (self.is_search(), self.seats.is_empty()) {
            (false, _) => "",
            (true, true) => "skin-field-search",
            (true, false) => "skin-field-search skin-field-search-focus",
        }
    }

    fn faint_class(&self) -> &'static str {
        match self.is_disabled() {
            true => "skin-field-disabled",
            false => "",
        }
    }

    fn root_class(&self) -> String {
        let has_focus = !self.seats.is_empty();
        let class = prop(&self.props, "class").unwrap_or_default();
        let variant = prop(&self.props, "variant");
        if self.hangs {
            return format!(
                "relative flex-row justify-end items-start w-full h-tool-field {class}"
            );
        }
        if self.is_framed() {
            return self.framed_class(class);
        }
        let focus = match (self.looks_wrong(), has_focus) {
            (true, true) => "skin-field-focus skin-field-wrong",
            (true, false) => "skin-field-wrong",
            (false, true) => "skin-field-focus",
            (false, false) => "",
        };
        let (search, faint) = (self.search_class(), self.faint_class());
        if self.editor.is_multiline {
            // For one that is all that there is in a window, or a part of it
            return match variant {
                Some("plain") => {
                    format!(
                        "relative flex-col w-full h-full min-h-0 overflow-clip flow-auto {faint} {class}"
                    )
                }
                _ => format!(
                    "relative flex-col shrink-0 w-full overflow-clip flow-auto skin-field {focus} {faint} \
                     {class}"
                ),
            };
        }
        if self.kind == Kind::Tokens {
            return format!(
                "relative flex-row flex-wrap items-center content-center w-full min-h-control px-1 py-0.5 gap-1 \
                 skin-field {focus} {faint} {class}"
            );
        }
        // One that takes the place of a name while someone changes it
        if variant == Some("inline") {
            return format!("flex items-center w-full h-6 px-1 skin-field-inline {faint} {class}");
        }
        // Among other bubbles, such as in a toolbar
        if variant == Some("bubble") {
            let look = self.bubble_look();
            return format!("relative flex items-center w-full h-tool-field {look} {class}");
        }
        let space = self.space();
        format!(
            "relative flex items-center w-full h-control px-field {space} skin-field {focus} {search} {faint} {class}"
        )
    }

    /// The space for the sign, if there is one
    pub fn space(&self) -> &'static str {
        match self.search.filter(|_| self.is_search()) {
            Some(SearchSign::Left) => "ps-6.5",
            Some(SearchSign::Right) => "pe-6.5",
            None => "",
        }
    }

    /// How high it is, unless its class says so
    fn height(&self) -> Option<Prop> {
        let is_plain = prop(&self.props, "variant") == Some("plain");
        if !self.editor.is_multiline || is_plain {
            return None;
        }
        let rows = prop(&self.props, "rows").and_then(|r| r.parse::<usize>().ok());
        let height = (rows.unwrap_or(4).clamp(1, 200) * LINE + 14).to_string();
        // It grows with what is in it.
        let name = if self.has_flag("grow") {
            "min-height"
        } else {
            "height"
        };
        Some(Prop::val(name, height))
    }

    fn line_class(&self) -> String {
        // The frame has its own way to say that.
        let faint = match self.is_framed() && self.is_disabled() {
            true => "skin-field-disabled",
            false => "",
        };
        if self.kind == Kind::Tokens {
            return format!(
                "flex items-center flex-1 min-w-15 h-token px-1 overflow-x-scroll {faint}"
            );
        }
        if let Some(amount) = self.form.as_ref().and_then(|f| f.amount()) {
            // What is after a number is right next to it, unless the number is at the end.
            let width = match self.is_at_end() || amount.after.is_empty() {
                true => "flex-1",
                false => "shrink",
            };
            return format!("flex items-center {width} min-w-1 h-full overflow-x-scroll {faint}");
        }
        if !self.editor.is_multiline {
            return format!("flex items-center w-full h-full overflow-x-scroll {faint}");
        }
        let around = match prop(&self.props, "variant") {
            // One that grows with what is in it is in a box with other things. Others fill a window.
            Some("plain") if self.has_flag("grow") => "px-1 py-1.5",
            Some("plain") => "px-4 py-3",
            _ => "px-field py-1.5",
        };
        // At least as large as what one sees of it
        let shape = match self.is_unwrapped() {
            true => "items-start min-inline-full",
            false => "inline-full",
        };
        format!("flex-col self-start shrink-0 min-block-full {shape} {around} {faint}")
    }

    /// Whether its text is at the end, as numbers that are below each other
    pub fn is_at_end(&self) -> bool {
        let is_apart = self.form.as_ref().and_then(|f| f.amount());
        match prop(&self.props, "align") {
            Some(align) => align == "end",
            None => is_apart.is_some_and(|a| a.is_apart()),
        }
    }

    /// What several lines are in, which scrolls them, with the scroll bars that people have
    fn scroll(&self) -> Vec<Prop> {
        let is_plain = prop(&self.props, "variant") == Some("plain");
        let class = match self.has_flag("grow") && !is_plain {
            // As high as what is in it
            true => "shrink min-block-0 inline-full",
            false => "flex-1 min-block-0 inline-full",
        };
        // Lines that go down are next to each other, also if only the text is turned. An interface that is turned has that by itself.
        let direction = match (self.is_unwrapped(), self.is_written()) {
            (true, _) => Some("both"),
            (_, true) => Some("horizontal"),
            _ => None,
        };
        let both = direction.map(|d| Prop::val("direction", d));
        // It doesn't matter here where it is: the caret is shown with `.reveal`.
        let props = [Prop::val("class", class), Prop::val("events", "none")];
        props.into_iter().chain(both).collect()
    }

    /// Whether its class has a `writing-mode` from top to bottom
    fn is_written(&self) -> bool {
        let class = prop(&self.props, "class").unwrap_or_default();
        class
            .split_whitespace()
            .any(|c| c.starts_with("writing-vertical-"))
    }

    /// What Vim waits for, in a corner
    fn status<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        let id = format!("{}-status", self.prefix);
        let person = self.seats.first().and_then(|s| self.people.get(s));
        // One line has no space for it.
        let has_status = self.has_vim() && self.editor.is_multiline;
        let status = person.filter(|_| has_status).map(|p| p.vim.status());
        let Some(status) = status else {
            if std::mem::take(&mut self.has_status) {
                em.destroy("view", &id)?;
            }
            return Ok(());
        };
        self.has_status = true;
        let text = format!("{id}-text");
        byo_write!(em,
            +view {id.as_str()} class="absolute end-2 bottom-1.5 px-1.5 py-0.5 rounded-md bg-raised border border-line-faint pointer-events-none" {
                +text {text.as_str()} content={status.as_str()} class="text-xs text-fg-muted select-none"
            }
        )
    }

    pub fn is_disabled(&self) -> bool {
        flag(&self.props, "disabled")
    }

    pub fn expand<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        let root = format!("{}-root", self.prefix);
        self.hangs = self.can_hang();
        let class = self.root_class();
        let purpose = self.purpose().map(str::to_owned);
        let role = match self.kind {
            Kind::Combo => "combobox",
            _ => "textbox",
        };
        let label = prop(&self.props, "aria-label").map(str::to_owned);
        let label = label.or_else(|| self.placeholder());
        let enabled = !self.is_disabled();
        let is_native = self.is_native();
        em.upsert_with(
            "view",
            &root,
            &[
                Some(Prop::val("class", class)),
                self.height(),
                (enabled && !is_native).then(|| match self.waits_for_click() {
                    true => Prop::val("focusable", "tab"),
                    false => Prop::flag("focusable"),
                }),
                // With a controller, one goes past it until one wants to type.
                (enabled && !is_native).then(|| Prop::flag("focus-enter")),
                self.autofocus().filter(|_| !is_native),
                (enabled && is_native).then(|| Prop::val("events", self.native_events())),
                (enabled && !is_native).then(|| {
                    let events = "focus,blur,keydown,textinput,composition,\
                                  pointerdown verbose,pointermove verbose,pointerup verbose,\
                                  pointercancel verbose,lostpointercapture verbose,dblclick,dragover";
                    let click = if self.waits_for_click() { ",click" } else { "" };
                    Prop::val("events", format!("{events}{click}"))
                }),
                purpose.map(|p| Prop::val("input-purpose", p)),
                // A native one says all of that itself.
                (!is_native).then(|| Prop::val("role", role)),
                (self.kind == Kind::Combo && !is_native).then(|| {
                    Prop::val(
                        "aria-expanded",
                        if self.list.is_open { "true" } else { "false" },
                    )
                }),
                (self.looks_wrong() && !is_native).then(|| Prop::val("aria-invalid", "true")),
                label
                    .filter(|_| !is_native)
                    .map(|name| Prop::val("aria-label", name)),
                (!is_native && !enabled).then(|| Prop::val("aria-disabled", "true")),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
            |em| match self.hangs {
                true => self.pill(em),
                false => self.inside(em),
            },
        )
    }

    fn pill<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        let class = [Prop::val("class", self.pill_class())];
        em.upsert_with("view", &format!("{}-pill", self.prefix), &class, |em| {
            self.inside(em)
        })
    }

    /// What is in it, all of which is new
    fn inside<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        self.has_sign = false;
        self.signs.clear();
        let line = format!("{}-line", self.prefix);
        self.draw_frame(em)?;
        self.draw_signs(em, false)?;
        self.draw_tokens(em, true)?;
        let class = [Prop::val("class", self.line_class())];
        if self.is_native() {
            self.draw_native(em, true)?;
        } else if self.editor.is_multiline {
            let scroll = format!("{}-scroll", self.prefix);
            let props = self.scroll();
            em.upsert_with("scroll-view", &scroll, &props, |em| {
                em.upsert_with("view", &line, &class, |em| self.lines(em, true))
            })?;
        } else {
            em.upsert_with("view", &line, &class, |em| self.lines(em, true))?;
        }
        self.draw_signs(em, true)?;
        self.draw_opener(em)?;
        self.draw_search_sign(em)?;
        self.status(em)
    }

    /// The interface goes in another direction now, so it may hang down or not any more.
    pub fn turn<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        let hangs = self.can_hang();
        if std::mem::replace(&mut self.hangs, hangs) == hangs {
            return Ok(());
        }
        let root = format!("{}-root", self.prefix);
        let class = [Prop::val("class", self.root_class())];
        let has_sign = self.has_sign;
        em.patch_with("view", &root, &class, |em| {
            if !hangs {
                em.destroy("view", &format!("{}-pill", self.prefix))?;
                return self.inside(em);
            }
            em.destroy("view", &format!("{}-line", self.prefix))?;
            if has_sign {
                em.destroy("icon", &format!("{}-sign", self.prefix))?;
            }
            self.pill(em)
        })
    }

    /// Change what is shown to what it should be.
    pub fn update<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        let (root, line) = (
            format!("{}-root", self.prefix),
            format!("{}-line", self.prefix),
        );
        self.returning.clear();
        let class = Prop::val("class", self.root_class());
        if self.is_native() {
            return em.patch_with("view", &root, &[class], |em| {
                self.draw_frame(em)?;
                self.draw_tokens(em, false)?;
                self.draw_native(em, false)?;
                self.draw_signs(em, true)?;
                self.draw_opener(em)?;
                self.draw_search_sign(em)
            });
        }
        let autofocus = self.autofocus().unwrap_or(Prop::remove("autofocus"));
        if self.hangs {
            em.patch("view", &root, &[class, autofocus])?;
            let class = [Prop::val("class", self.pill_class())];
            em.patch_with("view", &format!("{}-pill", self.prefix), &class, |em| {
                self.draw_search_sign(em)
            })?;
            return em.patch_with("view", &line, &[] as &[Prop], |em| self.lines(em, false));
        }
        let mut props = vec![class, autofocus];
        if self.form.is_some() || self.has_flag("required") {
            props.push(match self.looks_wrong() {
                true => Prop::val("aria-invalid", "true"),
                false => Prop::remove("aria-invalid"),
            });
        }
        em.patch_with("view", &root, &props, |em| {
            self.draw_frame(em)?;
            self.draw_tokens(em, false)?;
            if self.has_form() || self.has_flag("required") {
                // They have to stay in this order.
                em.patch("view", &line, &[] as &[Prop])?;
                self.draw_signs(em, true)?;
                self.draw_opener(em)?;
            }
            self.draw_search_sign(em)?;
            self.status(em)
        })?;
        em.patch_with("view", &line, &[] as &[Prop], |em| self.lines(em, false))
    }
}

/// The color of what is in a field before someone writes something. Nothing else in one has it.
const PLACEHOLDER: &str = "text-fg-faint";

/// Styles need several lines, as there are kinds of paragraphs. A password has none.
fn is_rich(props: &[Prop]) -> bool {
    flag(props, "rich") && prop(props, "purpose") != Some("password")
}

fn look_class(look: &Look) -> String {
    let mut classes = Vec::new();
    let all = [
        (BOLD, "font-bold"),
        (ITALIC, "italic"),
        (UNDERLINE, "underline"),
        (STRIKE, "line-through"),
        (CODE, "font-mono"),
    ];
    let all = all.iter().filter(|(style, _)| look.styles & style != 0);
    classes.extend(all.map(|(_, class)| *class));
    if look.link.is_some() {
        classes.push("text-accent underline");
    }
    classes.join(" ")
}

/// The classes of the text, and of the view around it
fn block_class(block: Block) -> (&'static str, &'static str) {
    match block {
        Block::Plain => ("", ""),
        Block::Heading(1) => ("text-2xl font-bold", "pt-2 pb-1"),
        Block::Heading(2) => ("text-xl font-bold", "pt-2 pb-1"),
        Block::Heading(_) => ("text-base font-bold", "pt-1.5 pb-0.5"),
        Block::Bullet | Block::Number => ("", "ps-7"),
        Block::Quote => ("text-fg-muted", "ms-1 ps-3 border-s-[3px] border-line"),
        Block::Code => ("font-mono", "px-3 bg-control"),
    }
}

fn mark_class(kind: SpanKind) -> &'static str {
    match kind {
        SpanKind::Raw => "border-b border-fg-muted",
        SpanKind::Converted => "border-b border-fg",
        SpanKind::Active => "border-b-2 border-accent bg-accent/30",
        SpanKind::Dead => "border-b border-amber-400 bg-amber-500/40",
        SpanKind::Suggestion => "",
    }
}

/// Unfinished text that starts at a character, in the styles of its parts
fn compose(
    composition: &crate::edit::Composition,
    at: usize,
    len: usize,
    marks: &mut Vec<String>,
    spans: &mut Vec<String>,
) {
    let mut from = 0;
    while from < len {
        let mut all = composition.spans.iter();
        let here = all.find(|(range, _)| range.contains(&from));
        let kind = here.map_or(SpanKind::Raw, |(_, kind)| *kind);
        // Up to where something else starts
        let ends = composition.spans.iter().flat_map(|(r, _)| [r.start, r.end]);
        let end = ends.filter(|e| *e > from).min().unwrap_or(len).min(len);
        let range = format!("{}-{}", at + from, at + end);
        if kind == SpanKind::Suggestion {
            spans.push(format!("{range} text-fg-faint"));
        } else {
            marks.push(format!("{range} {}", mark_class(kind)));
        }
        from = end;
    }
}

/// A red “!”, for whoever can't see that something is red. It isn't an icon, as those of a theme may have no colors.
pub fn wrong_sign<W: Write>(em: &mut Emitter<W>, id: &str, class: &str) -> io::Result<()> {
    let class = format!(
        "w-3.5 h-3.5 shrink-0 flex items-center justify-center rounded-full rounded-always bg-danger pointer-events-none {class}"
    );
    byo_write!(em, +view {id} class={class} {
        +text {format!("{id}-letter")} content="!" class="text-[10px] leading-none font-bold text-on-danger"
    })
}
