//! A text field, and what it looks like.
//!
//! The text is split wherever a selection or caret begins or ends, into parts that
//! are laid out in a row.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::io::{self, Write};

use byo::byo_write;
use byo::emitter::Emitter;
use byo::events::EventSubscriptionSet;
use byo::protocol::{EventKind, Prop};

use crate::edit::{Composition, Editor, SpanKind};
use crate::{flag, prop};

/// Carets and selections of the seats in a field. The first is the usual one.
const COLORS: [(&str, &str); 5] = [
    ("bg-fg", "bg-selected"),
    ("bg-pink-400", "bg-pink-500/50"),
    ("bg-emerald-400", "bg-emerald-500/50"),
    ("bg-amber-400", "bg-amber-500/50"),
    ("bg-violet-400", "bg-violet-500/50"),
];

/// How many values an app may be behind with echoing.
const MAX_ECHOES: usize = 256;

const TEXT: &str = "text-sm text-fg";

/// A part of the line, from left to right.
#[derive(Debug, PartialEq, Eq)]
enum Part {
    Text {
        /// Where it is in the content. `None` for what isn't part of it.
        start: Option<usize>,
        text: String,
        class: String,
    },
    Caret {
        id: String,
        color: &'static str,
    },
}

pub struct Field {
    prefix: String,
    pub editor: Editor,
    props: Vec<Prop>,
    events: EventSubscriptionSet,
    /// Seats that are selecting with the pointer.
    pub dragging: HashSet<String>,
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
    /// Positions of the texts that are shown, by index.
    starts: Vec<Option<usize>>,
    /// IDs of the parts that are shown.
    shown: Vec<(&'static str, String)>,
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
        let text = prop(props, "value").or(prop(props, "default-value"));
        let editor = Editor::new(text.unwrap_or_default());
        Self {
            prefix: id_prefix(id),
            committed: editor.text().to_owned(),
            value: prop(props, "value").map(str::to_owned),
            editor,
            props: Vec::new(),
            events: EventSubscriptionSet::default(),
            dragging: HashSet::new(),
            returning: Vec::new(),
            touched: false,
            saved: Vec::new(),
            echoes: VecDeque::new(),
            seats: Vec::new(),
            starts: Vec::new(),
            shown: Vec::new(),
        }
    }

    /// What a field was like before a crash, from its [`Self::unsaved`].
    pub fn restored(id: &str, saved: &[Prop]) -> Self {
        let mut field = Self::new(id, &[]);
        field
            .editor
            .set_text(prop(saved, "text").unwrap_or_default());
        field.committed = prop(saved, "committed").unwrap_or_default().to_owned();
        field.value = prop(saved, "value").map(str::to_owned);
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
        field
    }

    /// The ID of the object that [`Self::unsaved`] is for.
    pub fn state_id(&self) -> String {
        format!("{}-state", self.prefix)
    }

    /// Props with all that the app doesn't know, if they have changed. Passwords aren't
    /// saved.
    pub fn unsaved(&mut self, id: &str) -> Option<&[Prop]> {
        if !self.touched || self.is_secret() {
            return None;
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
        (props != self.saved).then(|| {
            self.saved = props;
            &self.saved[..]
        })
    }

    /// The seats that get the focus when the field is new to the compositor, because
    /// that or this process has crashed. Until someone was there, the app decides.
    fn autofocus(&self) -> Option<Prop> {
        if !self.touched {
            return flag(&self.props, "autofocus").then(|| Prop::flag("autofocus"));
        }
        let seats: Vec<_> = self.seats.iter().chain(&self.returning).cloned().collect();
        (!seats.is_empty()).then(|| Prop::val("autofocus", seats.join(" ")))
    }

    pub fn set_props(&mut self, props: &[Prop]) {
        self.props = props.to_vec();
        self.events = EventSubscriptionSet::parse(prop(props, "events").unwrap_or("input, change"));
        let value = prop(props, "value").map(str::to_owned);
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
        if value != self.editor.text() {
            self.editor.set_text(&value);
            self.committed = self.editor.text().to_owned();
        }
    }

    pub fn expect_echo(&mut self, text: &str) {
        if self.echoes.len() == MAX_ECHOES {
            self.echoes.pop_front();
        }
        self.echoes.push_back(text.to_owned());
    }

    pub fn wants(&self, kind: &EventKind) -> bool {
        self.events.contains(kind)
    }

    pub fn is_secret(&self) -> bool {
        prop(&self.props, "purpose") == Some("password")
    }

    pub fn focus(&mut self, seat: &str) {
        self.touched = true;
        self.editor.seat(seat);
        if !self.has(seat) {
            self.seats.push(seat.to_owned());
        }
    }

    pub fn has(&self, seat: &str) -> bool {
        self.seats.iter().any(|s| s == seat)
    }

    pub fn only_seat(&self) -> Option<&str> {
        match &self.seats[..] {
            [seat] => Some(seat),
            _ => None,
        }
    }

    pub fn blur(&mut self, seat: &str) {
        self.editor.seats.remove(seat);
        self.dragging.remove(seat);
        self.seats.retain(|s| s != seat);
    }

    pub fn caret_id(&self, seat: &str) -> String {
        // Not split at the last dash like those of other parts, but nobody asks.
        format!("{}-caret_{}", self.prefix, seat.replace(':', "_"))
    }

    /// Where in the content the character `index` of a part is.
    pub fn position(&self, part: &str, index: usize) -> Option<usize> {
        let (_, name) = part.rsplit_once('-')?;
        let start = (*self
            .starts
            .get(name.strip_prefix('t')?.parse::<usize>().ok()?)?)?;
        Some(
            self.editor
                .after(start.min(self.editor.text().len()), index),
        )
    }

    /// What is shown for a piece of text.
    fn shown_text(&self, text: &str) -> String {
        if self.is_secret() {
            return "•".repeat(text.chars().count());
        }
        // Spaces at the end of a part would have no width.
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

    fn parts(&self) -> Vec<Part> {
        let text = self.editor.text();
        let seats: Vec<_> = self
            .seats
            .iter()
            .filter_map(|s| Some((s, self.editor.seats.get(s)?)))
            .zip(COLORS.iter().cycle())
            .collect();
        let mut splits = BTreeSet::from([0, text.len()]);
        splits.extend(seats.iter().flat_map(|((_, s), _)| [s.anchor, s.head]));

        let mut parts = Vec::new();
        let mut composing = false;
        let splits: Vec<usize> = splits.into_iter().collect();
        for (i, split) in splits.iter().enumerate() {
            for ((seat, selection), (color, _)) in &seats {
                if selection.head != *split {
                    continue;
                }
                let caret = Part::Caret {
                    id: self.caret_id(seat),
                    color,
                };
                match &selection.composition {
                    Some(composition) => {
                        composing = true;
                        compose(composition, caret, &mut parts);
                    }
                    None => parts.push(caret),
                }
            }
            let Some(end) = splits.get(i + 1) else { break };
            let selected = seats.iter().find(|((_, s), _)| {
                let range = s.range();
                range.start <= *split && *end <= range.end
            });
            parts.push(Part::Text {
                start: Some(*split),
                text: self.shown_text(&text[*split..*end]),
                class: selected.map_or(String::new(), |(_, (_, color))| (*color).to_owned()),
            });
        }
        if text.is_empty() && !composing {
            parts.push(Part::Text {
                start: Some(0),
                text: prop(&self.props, "placeholder").unwrap_or_default().into(),
                class: "opacity-50".into(),
            });
        }
        parts
    }

    fn line<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        let parts = self.parts();
        // Parts don't know what is around them, which can tell the language.
        let lang = self.lang();
        self.starts.clear();
        self.shown.clear();
        for part in parts {
            match part {
                Part::Text { start, text, class } => {
                    let i = self.starts.len();
                    self.starts.push(start);
                    let around = format!("{}-s{i}", self.prefix);
                    let id = format!("{}-t{i}", self.prefix);
                    let class = format!("shrink-0 {class}");
                    byo_write!(em,
                        +view {around.as_str()} class={class} {
                            +text {id.as_str()} content={text} lang={lang.as_str()} class={TEXT}
                        }
                    )?;
                    self.shown.push(("view", around));
                }
                // It takes no space, so that the text doesn't move with it.
                Part::Caret { id, color } => {
                    let bar = format!("{id}-bar");
                    let class = format!("absolute top-0 left-[-1px] w-[2px] h-5 {color}");
                    byo_write!(em,
                        +view {id.as_str()} class="relative shrink-0 w-0 h-5" {
                            +view {bar.as_str()} class={class}
                        }
                    )?;
                    self.shown.push(("view", id));
                }
            }
        }
        Ok(())
    }

    fn root_class(&self) -> String {
        let border = match self.seats.is_empty() {
            true => "border-line",
            false => "border-accent",
        };
        let opacity = if self.is_disabled() { "opacity-50" } else { "" };
        // One that takes the place of a name while someone changes it
        if prop(&self.props, "variant") == Some("inline") {
            return format!(
                "flex items-center w-full h-6 px-1 rounded-check border-2 border-accent bg-raised {opacity}"
            );
        }
        format!(
            "flex items-center w-full h-control px-field rounded-control border bg-field {border} {opacity}"
        )
    }

    fn is_disabled(&self) -> bool {
        flag(&self.props, "disabled")
    }

    pub fn expand<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        let (root, line) = (
            format!("{}-root", self.prefix),
            format!("{}-line", self.prefix),
        );
        let class = self.root_class();
        let purpose = prop(&self.props, "purpose").map(str::to_owned);
        let enabled = !self.is_disabled();
        em.upsert_with(
            "view",
            &root,
            &[
                Some(Prop::val("class", class)),
                enabled.then(|| Prop::flag("focusable")),
                self.autofocus(),
                enabled.then(|| {
                    Prop::val(
                        "events",
                        "focus,blur,keydown,textinput,composition,pointerdown,pointermove,\
                         pointerup,lostpointercapture,dblclick,dragover",
                    )
                }),
                purpose.map(|p| Prop::val("input-purpose", p)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
            |em| {
                em.upsert_with(
                    "view",
                    &line,
                    &[Prop::val(
                        "class",
                        "flex items-center w-full h-full overflow-x-scroll",
                    )],
                    |em| self.line(em),
                )
            },
        )
    }

    /// Change what is shown to what it should be.
    pub fn update<W: Write>(&mut self, em: &mut Emitter<W>) -> io::Result<()> {
        let (root, line) = (
            format!("{}-root", self.prefix),
            format!("{}-line", self.prefix),
        );
        let old = std::mem::take(&mut self.shown);
        self.returning.clear();
        let autofocus = self.autofocus().unwrap_or(Prop::remove("autofocus"));
        let class = Prop::val("class", self.root_class());
        em.patch("view", &root, &[class, autofocus])?;
        em.patch_with("view", &line, &[] as &[Prop], |em| self.line(em))?;
        for (kind, id) in old {
            if !self.shown.iter().any(|(_, i)| *i == id) {
                em.destroy(kind, &id)?;
            }
        }
        Ok(())
    }
}

fn span_class(kind: SpanKind) -> &'static str {
    match kind {
        SpanKind::Raw => "border-b border-fg-muted",
        SpanKind::Converted => "border-b border-fg",
        SpanKind::Active => "border-b-2 border-accent bg-accent/30",
        SpanKind::Dead => "border-b border-amber-400 bg-amber-500/40",
        SpanKind::Suggestion => "opacity-50",
    }
}

/// Show unfinished text in the styles of its parts, with the caret in it.
fn compose(composition: &Composition, caret: Part, parts: &mut Vec<Part>) {
    let chars: Vec<char> = composition.text.chars().collect();
    let ends = composition.spans.iter().flat_map(|(r, _)| [r.start, r.end]);
    let mut splits = BTreeSet::from([0, chars.len(), composition.cursor]);
    splits.extend(ends.map(|end| end.min(chars.len())));
    let splits: Vec<usize> = splits.into_iter().collect();
    let mut caret = Some(caret);
    for (i, split) in splits.iter().enumerate() {
        if *split == composition.cursor {
            parts.extend(caret.take());
        }
        if let Some(end) = splits.get(i + 1) {
            let text: String = chars[*split..*end].iter().collect();
            let mut spans = composition.spans.iter();
            let kind = spans.find(|(range, _)| range.contains(split));
            parts.push(Part::Text {
                start: None,
                text: text.replace(' ', "\u{a0}"),
                class: span_class(kind.map_or(SpanKind::Raw, |(_, kind)| *kind)).into(),
            });
        }
    }
}
