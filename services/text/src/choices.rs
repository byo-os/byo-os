//! What fields offer while someone types: a `combo-box` has a list of values, and a `token-field` turns what is typed into tokens,
//! such as people that a mail goes to. See `FIELDS.md`.

use std::collections::VecDeque;
use std::io::{self, Write};

use byo::byo_write;
use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::{find, tr};

use crate::edit::Step;
use crate::field::{Field, id_prefix};
use crate::form::Form;
use crate::{Daemon, Handled, flag, prop};

/// More than these aren't shown, as nobody reads them.
const MOST: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Field,
    Combo,
    Tokens,
}

impl Kind {
    pub const ALL: [&str; 3] = ["text-field", "combo-box", "token-field"];

    pub fn new(name: &str) -> Self {
        match name {
            "combo-box" => Self::Combo,
            "token-field" => Self::Tokens,
            _ => Self::Field,
        }
    }

    pub fn name(self) -> &'static str {
        Self::ALL[match self {
            Self::Field => 0,
            Self::Combo => 1,
            Self::Tokens => 2,
        }]
    }
}

/// A value, and what people read
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

impl Choice {
    fn new(text: &str) -> Self {
        Self {
            value: text.to_owned(),
            label: text.to_owned(),
        }
    }

    /// A line such as `us=United States`, or only a text. With `=` in front, all that follows is a text.
    fn read(line: &str) -> Self {
        match line.split_once('=') {
            Some(("", text)) => Self::new(text),
            Some((value, label)) => Self {
                value: value.to_owned(),
                label: label.to_owned(),
            },
            None => Self::new(line),
        }
    }

    pub fn read_all(text: &str) -> Vec<Self> {
        let lines = text.lines().filter(|l| !l.is_empty());
        lines.map(Self::read).collect()
    }

    fn write(&self) -> String {
        // A value with a `=` in it can't have another text next to it, so only the value is said then.
        match self.value == self.label || self.value.contains('=') {
            true if self.value.contains('=') => format!("={}", self.value),
            true => self.value.clone(),
            false => format!("{}={}", self.value, self.label),
        }
    }
}

/// The list below a field
#[derive(Debug, Default)]
pub struct List {
    options: Vec<Choice>,
    icons: Vec<String>,
    /// A second text for each, which tells apart those with the same name
    details: Vec<String>,
    /// Which of them are in it now, if it is open
    shown: Vec<usize>,
    /// Which of these would be chosen with Enter
    current: Option<usize>,
    pub is_open: bool,
    /// How many items the popup has
    drawn: usize,
    /// Someone is typing, so it opens once there is something to choose.
    is_wanted: bool,
}

#[derive(Debug, Clone)]
pub struct Token {
    number: u64,
    choice: Choice,
    /// It doesn't have the form that it should have.
    is_wrong: bool,
}

#[derive(Debug, Default)]
pub struct Tokens {
    all: Vec<Token>,
    next: u64,
    /// Those that are selected: from one to the other, which is where one is
    picked: Option<(usize, usize)>,
    /// What the app has said last
    said: Option<String>,
    /// What it was told, and may say again
    echoes: VecDeque<String>,
    told: String,
    /// The form that each must have
    form: Option<Form>,
    /// What was drawn, so that what is gone can be removed
    drawn: Vec<u64>,
}

impl Tokens {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn values(&self) -> String {
        let all: Vec<String> = self.all.iter().map(|t| t.choice.write()).collect();
        all.join("\n")
    }

    /// Those from before a crash. What the app says later only counts if it is something else.
    pub fn restore(&mut self, text: &str, said: Option<&str>) {
        self.set(text);
        self.said = said.map(str::to_owned);
    }

    /// What the app has said about them last
    pub fn said(&self) -> Option<&str> {
        self.said.as_deref()
    }

    fn set(&mut self, text: &str) {
        let old = std::mem::take(&mut self.all);
        for choice in Choice::read_all(text) {
            let known = old.iter().find(|t| t.choice == choice);
            self.add(choice, known.map(|t| t.number));
        }
        self.picked = None;
        self.told = self.values();
    }

    /// Nothing is there twice.
    fn add(&mut self, choice: Choice, number: Option<u64>) {
        if self.all.iter().any(|t| t.choice.value == choice.value) {
            return;
        }
        let number = number.unwrap_or_else(|| {
            self.next += 1;
            self.next
        });
        let problem = self.form.as_ref().and_then(|f| f.problem(&choice.value));
        self.all.push(Token {
            number,
            is_wrong: problem.is_some(),
            choice,
        });
    }

    fn range(&self) -> Option<std::ops::Range<usize>> {
        let (a, b) = self.picked?;
        let end = (a.max(b) + 1).min(self.all.len());
        (a.min(b) < end).then(|| a.min(b)..end)
    }

    /// None of them is selected any more.
    pub fn leave(&mut self) {
        self.picked = None;
    }

    pub fn has_picked(&self) -> bool {
        self.range().is_some()
    }

    /// Remove those that are selected.
    fn remove_picked(&mut self) -> bool {
        let Some(range) = self.range() else {
            return false;
        };
        self.all.drain(range);
        self.picked = None;
        true
    }

    /// Those that are selected, as text. It becomes the same tokens again.
    fn text(&self) -> String {
        let all = self.range().map_or(&[][..], |r| &self.all[r]);
        let of = |t: &Token| match t.choice.value == t.choice.label {
            false if t.choice.value.contains('@') => {
                let label = t.choice.label.replace('"', "");
                match label.contains([',', ';', '<', '>']) {
                    true => format!("\"{label}\" <{}>", t.choice.value),
                    false => format!("{label} <{}>", t.choice.value),
                }
            }
            _ => t.choice.label.clone(),
        };
        let all: Vec<String> = all.iter().map(of).collect();
        all.join(", ")
    }
}

/// `Ana Silva <ana@example.com>` is a name and an address.
fn read_token(text: &str) -> Choice {
    let text = text.trim();
    let address = text.strip_suffix('>').and_then(|t| t.rsplit_once('<'));
    match address {
        Some((name, value)) if value.contains('@') => {
            let (name, value) = (name.trim().trim_matches('"'), value.trim());
            let label = if name.is_empty() { value } else { name };
            Choice {
                value: value.to_owned(),
                label: label.to_owned(),
            }
        }
        _ => Choice::new(text),
    }
}

/// The parts between separators that aren't in quotes, and what comes after the last of them
fn split<'a>(text: &'a str, separators: &str) -> (Vec<&'a str>, &'a str) {
    let (mut parts, mut start, mut is_quoted) = (Vec::new(), 0, false);
    for (i, c) in text.char_indices() {
        match c {
            '"' => is_quoted = !is_quoted,
            c if !is_quoted && separators.contains(c) => {
                parts.push(&text[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    (parts, &text[start..])
}

impl Field {
    /// The keys that are for tokens while the caret is before all text. Whoever edits it for us keeps all others.
    pub fn keys_at_start(&self) -> Option<&'static str> {
        match self.kind {
            Kind::Tokens if self.tokens.is_empty() => None,
            Kind::Tokens if self.tokens.picked.is_some() => {
                Some("Backspace,Delete,ArrowLeft,ArrowRight")
            }
            Kind::Tokens => Some("Backspace,ArrowLeft"),
            _ => None,
        }
    }

    /// Typing takes the place of tokens that are selected.
    pub fn replace_picked(&mut self) {
        if !self.editor.is_read_only {
            self.tokens.remove_picked();
        }
    }

    /// What the app has said about choices. Done whenever the props are others.
    pub fn set_choices(&mut self) {
        let of = |name| prop(&self.props, name).unwrap_or_default();
        self.list.options = Choice::read_all(of("options"));
        self.list.icons = of("icons").split('\n').map(str::to_owned).collect();
        self.list.details = of("details").split('\n').map(str::to_owned).collect();
        if self.kind != Kind::Tokens {
            return;
        }
        self.tokens.form = Form::new(&self.props);
        let form = self.tokens.form.as_ref();
        for token in &mut self.tokens.all {
            let problem = form.and_then(|f| f.problem(&token.choice.value));
            token.is_wrong = problem.is_some();
        }
        let values = prop(&self.props, "values").map(str::to_owned);
        let is_first = self.tokens.said.is_none() && self.tokens.all.is_empty();
        if let Some(values) = values {
            if self.tokens.said.as_ref() == Some(&values) {
                return;
            }
            self.tokens.said = Some(values.clone());
            // It may only be what the app was told a while ago.
            if let Some(at) = self.tokens.echoes.iter().position(|e| *e == values) {
                self.tokens.echoes.drain(..=at);
                return;
            }
            self.tokens.set(&values);
        } else if is_first && !self.is_touched() {
            let values = prop(&self.props, "default-values").unwrap_or_default();
            self.tokens.set(values);
        }
    }

    /// What is between tokens
    pub fn separators(&self) -> &str {
        prop(&self.props, "separators").unwrap_or(",;")
    }

    /// The option with this text, whether its letters are large or not
    fn option_of(&self, text: &str) -> Option<&Choice> {
        let all = || self.list.options.iter();
        let text = text.trim();
        let simple = find::simplify(text);
        all()
            .find(|c| c.label == text || c.value == text)
            .or_else(|| all().find(|c| find::simplify(&c.label) == simple))
    }

    /// The text of the option that someone has typed, whether its letters are large or not
    pub fn known_label(&self, text: &str) -> Option<String> {
        self.option_of(text).map(|c| c.label.clone())
    }

    /// What is shown for the value of an option
    pub fn label_of(&self, value: &str) -> Option<&str> {
        let option = self.list.options.iter().find(|c| c.value == value)?;
        Some(&option.label)
    }

    /// The value for what is in a combo box
    pub fn value_of(&self, text: &str) -> Option<&str> {
        let option = self.list.options.iter().find(|c| c.label == text)?;
        Some(&option.value)
    }

    /// Turn what comes before separators into tokens, or all of it.
    pub fn take_tokens(&mut self, seat: &str, all: bool) -> bool {
        if self.kind != Kind::Tokens || self.editor.is_read_only {
            return false;
        }
        let text = self.editor.text().to_owned();
        let (mut parts, rest) = split(&text, self.separators());
        let rest = match all {
            true => {
                parts.push(rest);
                ""
            }
            false => rest,
        };
        if parts.is_empty() {
            return false;
        }
        let mut left = Vec::new();
        for part in parts.into_iter().filter(|p| !p.trim().is_empty()) {
            let known = self.option_of(part).cloned();
            match known {
                Some(choice) => self.add_token(choice),
                // It stays, so that someone sees that it isn't taken.
                None if flag(&self.props, "strict") => left.push(part.trim().to_owned()),
                None => self.add_token(read_token(part)),
            }
        }
        left.extend(Some(rest.trim_start().to_owned()).filter(|r| !r.is_empty()));
        let left = left.join(" ");
        if left != text {
            self.editor.edit(seat, 0..text.len(), &left);
        }
        true
    }

    fn add_token(&mut self, choice: Choice) {
        let most = prop(&self.props, "max").and_then(|m| m.parse().ok());
        if self.tokens.all.len() < most.unwrap_or(usize::MAX) {
            self.tokens.add(choice, None);
        }
    }

    /// How something in the text daemon is called that is a part of it
    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    /// The tokens, before what is typed
    pub fn draw_tokens<W: Write>(&mut self, em: &mut Emitter<W>, is_new: bool) -> io::Result<()> {
        if self.kind != Kind::Tokens {
            return Ok(());
        }
        let drawn = std::mem::take(&mut self.tokens.drawn);
        let is_gone = |n: &&u64| !self.tokens.all.iter().any(|t| t.number == **n);
        if !is_new {
            for number in drawn.iter().filter(is_gone) {
                em.destroy("view", &self.part(&format!("k{number}")))?;
            }
        }
        let picked = self.tokens.range().unwrap_or_default();
        let can_change = !self.is_disabled() && !self.editor.is_read_only;
        for (i, token) in self.tokens.all.iter().enumerate() {
            let number = token.number;
            let is_picked = picked.contains(&i);
            let state = match (is_picked, token.is_wrong) {
                (true, _) => "skin-token-selected",
                (_, true) => "skin-token-wrong",
                _ => "",
            };
            let text_state = match (is_picked, token.is_wrong) {
                (true, _) => "skin-token-label-selected",
                (_, true) => "skin-token-label-wrong",
                _ => "",
            };
            let end = if can_change { "pe-0.5" } else { "pe-1.5" };
            let class = format!(
                "flex-row items-center shrink min-w-0 max-w-full h-token ps-1.5 {end} gap-0.5 skin-token {state}"
            );
            let label = token.choice.label.as_str();
            let mut props = vec![
                Prop::val("class", class),
                Prop::val("role", "option"),
                Prop::val("aria-label", label),
                Prop::val("aria-selected", if is_picked { "true" } else { "false" }),
            ];
            props
                .extend((!self.is_disabled()).then(|| Prop::val("events", "pointerdown,dblclick")));
            if token.choice.value != token.choice.label {
                props.push(Prop::val("tooltip", token.choice.value.as_str()));
            }
            em.upsert_with("view", &self.part(&format!("k{number}")), &props, |em| {
                if token.is_wrong && self.has_shapes {
                    crate::field::wrong_sign(em, &self.part(&format!("s{number}")), "")?;
                }
                let class = format!(
                    "text-sm truncate min-w-0 pointer-events-none select-none skin-token-label {text_state}"
                );
                byo_write!(em, +text {self.part(&format!("l{number}"))} content={label} class={class})?;
                let remove = self.part(&format!("x{number}"));
                if !can_change {
                    return Ok(());
                }
                let class = "w-4 h-4 shrink-0 flex items-center justify-center rounded-full";
                let name = tr!("Remove");
                byo_write!(em,
                    +view {remove.as_str()} class={class} events=pointerdown role=button aria-label={name} {
                        +icon {format!("{remove}i")} name="sf:xmark fd:window-close" size=12
                            class={format!("w-3 h-3 pointer-events-none skin-token-label {text_state}")}
                    }
                )
            })?;
        }
        self.tokens.drawn = self.tokens.all.iter().map(|t| t.number).collect();
        Ok(())
    }

    /// The button of a combo box
    pub fn draw_opener<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if self.kind != Kind::Combo {
            return Ok(());
        }
        let is_enabled = !self.is_disabled() && !self.editor.is_read_only;
        let mut props = vec![
            Prop::val(
                "class",
                "w-5 h-full -me-1.5 shrink-0 flex items-center justify-center",
            ),
            Prop::val("role", "button"),
            Prop::val("aria-label", tr!("Show Choices")),
        ];
        props.extend(is_enabled.then(|| Prop::val("events", "pointerdown")));
        let sign = match is_enabled {
            true => "skin-select-sign",
            false => "skin-select-sign skin-select-sign-disabled",
        };
        em.upsert_with("view", &self.part("open"), &props, |em| {
            byo_write!(em,
                +view {self.part("openbutton")} class="w-4 h-4 shrink-0 flex flex-col items-center justify-center pointer-events-none skin-select-button" {
                    +view {self.part("openup")} class="skin-select-sign-up"
                    +view {self.part("opensign")} class={sign}
                }
            )
        })
    }

    /// Which options there are for what is typed. With `all`, those that don't fit as well.
    fn look_up(&mut self, all: bool) {
        let typed = find::simplify(self.editor.text().trim());
        // The app finds them itself.
        let all = all || prop(&self.props, "filter") == Some("none");
        let fits = |choice: &Choice| {
            let texts = [choice.label.as_str(), choice.value.as_str()];
            all || texts.iter().any(|t| {
                let simple = find::simplify(t);
                let mut words = simple.match_indices(&*typed);
                // The start of any word
                words.any(|(i, _)| !simple[..i].ends_with(char::is_alphanumeric))
            })
        };
        let has = |c: &Choice| {
            let mut tokens = self.tokens.all.iter();
            tokens.any(|t| t.choice.value == c.value)
        };
        let options = self.list.options.iter().enumerate();
        let shown = options.filter(|(_, c)| !has(c) && fits(c)).map(|(i, _)| i);
        self.list.shown = shown.take(MOST).collect();
        let text = self.editor.text();
        let options = &self.list.options;
        let here = self
            .list
            .shown
            .iter()
            .position(|i| options[*i].label == text);
        self.list.current = match self.kind {
            // Enter takes the first one, as for addresses. In a combo box, what is typed counts.
            Kind::Tokens if !typed.is_empty() => Some(0),
            _ => here,
        };
        self.list.is_open = !self.list.shown.is_empty();
    }

    /// Go up or down in the list.
    fn step(&mut self, forwards: bool) {
        let count = self.list.shown.len();
        self.list.current = match (self.list.current, forwards) {
            (None, true) => Some(0),
            (None, false) => count.checked_sub(1),
            (Some(i), true) => Some((i + 1).min(count.saturating_sub(1))),
            (Some(i), false) => Some(i.saturating_sub(1)),
        };
    }

    fn draw_list<W: Write>(&mut self, em: &mut Emitter<W>, seat: &str) -> io::Result<()> {
        let id = self.part("list");
        if !self.list.is_open {
            return match std::mem::take(&mut self.list.drawn) {
                0 => Ok(()),
                _ => em.destroy("popup", &id),
            };
        }
        let item = |i: usize| self.part(&format!("o{i}"));
        let count = self.list.shown.len();
        let mut props = Vec::new();
        let is_new = self.list.drawn == 0;
        if is_new {
            props = vec![
                Prop::val("at", self.part("root")),
                Prop::flag("match-width"),
                Prop::flag("choice"),
                Prop::flag("passive"),
                Prop::val("seat", seat),
            ];
        }
        match self.list.current {
            Some(i) => props.push(Prop::val("current", item(i))),
            None if !is_new => props.push(Prop::remove("current")),
            None => {}
        }
        let draw = |em: &mut Emitter<W>| {
            for (i, option) in self.list.shown.iter().enumerate() {
                let choice = &self.list.options[*option];
                let is_chosen = self.kind == Kind::Combo && choice.label == self.editor.text();
                let mut props = vec![Prop::val("label", choice.label.as_str())];
                let icon = self.list.icons.get(*option).filter(|i| !i.is_empty());
                props.extend(icon.map(|i| Prop::val("icon", i.as_str())));
                let detail = self.list.details.get(*option).filter(|d| !d.is_empty());
                props.extend(detail.map(|d| Prop::val("detail", d.as_str())));
                props.extend(is_chosen.then(|| Prop::flag("checked")));
                em.upsert("menu-item", &item(i), &props)?;
            }
            for i in count..self.list.drawn {
                em.destroy("menu-item", &item(i))?;
            }
            Ok(())
        };
        match is_new {
            true => em.upsert_with("popup", &id, &props, draw)?,
            false => em.patch_with("popup", &id, &props, draw)?,
        }
        self.list.drawn = count;
        Ok(())
    }
}

impl Daemon {
    /// Show or hide the list of a field, and mark what is chosen in it.
    fn draw_list(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let was_open = field.list.drawn > 0;
        let is_native = field.is_native();
        Emitter::new(&mut self.out).frame(|em| {
            field.draw_list(em, seat)?;
            let is_open = field.list.is_open;
            if was_open == is_open {
                return Ok(());
            }
            if is_native {
                return Ok(());
            }
            let expanded = Prop::val("aria-expanded", if is_open { "true" } else { "false" });
            em.patch("view", &field.part("root"), &[expanded])
        })
    }

    pub fn close_list(&mut self, id: &str) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        field.list.is_wanted = false;
        if !std::mem::take(&mut field.list.is_open) {
            return Ok(());
        }
        self.draw_list(id, "")
    }

    /// Someone has typed something, so show what there is for that.
    pub fn suggest(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id).filter(|f| f.kind != Kind::Field) else {
            return Ok(());
        };
        field.list.is_wanted = true;
        match field.editor.text().trim().is_empty() {
            true => field.list.is_open = false,
            false => field.look_up(false),
        }
        self.draw_list(id, seat)
    }

    /// The app has other options now, maybe as it was told what someone has typed.
    pub fn suggest_again(&mut self, id: &str) -> io::Result<()> {
        let field = self.fields.get(id);
        let Some(field) = field.filter(|f| f.list.is_wanted || f.list.is_open) else {
            return Ok(());
        };
        match field.seats().first().cloned() {
            Some(seat) => self.suggest(id, &seat),
            None => Ok(()),
        }
    }

    fn open_list(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        field.look_up(true);
        self.draw_list(id, seat)
    }

    /// Put an option into the field.
    fn choose(&mut self, id: &str, seat: &str, index: usize) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let option = field.list.shown.get(index);
        let Some(choice) = option.and_then(|i| field.list.options.get(*i)).cloned() else {
            return Ok(());
        };
        let old = field.editor.snapshot();
        let end = field.editor.text().len();
        match field.kind {
            Kind::Tokens => {
                field.editor.edit(seat, 0..end, "");
                field.add_token(choice);
            }
            _ => {
                let form = field.editor.form.take();
                field.editor.edit(seat, 0..end, &choice.label);
                field.editor.form = form;
            }
        }
        field.moved(seat);
        self.close_list(id)?;
        self.update(id, seat, false)?;
        self.report(id, seat, old, true)
    }

    /// Something happened to a token, or to the button for the list. Nothing if it is about something else.
    pub fn part_event(
        &mut self,
        kind: &EventKind,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<Handled>> {
        let Some(id) = self.field_of(part) else {
            return Ok(None);
        };
        let name = part.rsplit('-').next().unwrap_or_default().to_owned();
        let numbered = |start: char| name.strip_prefix(start)?.parse::<u64>().ok();
        let Some(field) = self.fields.get_mut(&id) else {
            return Ok(None);
        };
        let seat = prop(props, "seat").or(field.only_seat());
        let seat = seat.unwrap_or_default().to_owned();
        if name == "list" {
            if kind.as_str() == "close" {
                self.close_list(&id)?;
            }
            return Ok(Some(Handled::Yes));
        }
        if let Some(index) = numbered('o') {
            if kind.as_str() == "activate" {
                self.choose(&id, &seat, index as usize)?;
            }
            return Ok(Some(Handled::Yes));
        }
        let number = numbered('k').or(numbered('x'));
        if name != "open" && number.is_none() {
            return Ok(None);
        }
        let is_press = kind == &EventKind::PointerDown;
        if is_press && prop(props, "button") == Some("2") && number.is_some() {
            return self.token_menu(&id, &seat, number, props).map(Some);
        }
        if is_press && !matches!(prop(props, "button"), None | Some("0")) {
            return Ok(Some(Handled::No));
        }
        // What fingers have selected in the text isn't meant any more.
        if is_press {
            self.end_touch(&id)?;
        }
        let Some(field) = self.fields.get_mut(&id) else {
            return Ok(None);
        };
        let had_focus = field.has(&seat);
        if name == "open" {
            if !is_press {
                return Ok(Some(Handled::No));
            }
            let was_open = field.list.is_open;
            self.take_focus(&id, &seat, !had_focus)?;
            match was_open {
                true => self.close_list(&id)?,
                false => self.open_list(&id, &seat)?,
            }
            return Ok(Some(Handled::Yes));
        }
        let at = field
            .tokens
            .all
            .iter()
            .position(|t| Some(t.number) == number);
        let Some(at) = at else {
            return Ok(Some(Handled::No));
        };
        let can_change = !field.editor.is_read_only && !field.is_disabled();
        let old = field.editor.snapshot();
        match kind {
            EventKind::PointerDown if name.starts_with('x') => {
                if can_change {
                    field.tokens.all.remove(at);
                    field.tokens.picked = None;
                }
            }
            EventKind::PointerDown => {
                let from = field.tokens.picked.filter(|_| flag(props, "mod-shift"));
                field.tokens.picked = Some((from.map_or(at, |(from, _)| from), at));
            }
            // It is text again, to change something in it.
            EventKind::DblClick if can_change => {
                field.take_tokens(&seat, true);
                field.tokens.picked = Some((at, at));
                let text = field.tokens.text();
                field.tokens.remove_picked();
                let end = field.editor.text().len();
                field.editor.edit(&seat, 0..end, &text);
            }
            _ => return Ok(Some(Handled::No)),
        }
        self.take_focus(&id, &seat, !had_focus)?;
        self.update(&id, &seat, false)?;
        self.report(&id, &seat, old, false)?;
        Ok(Some(Handled::Yes))
    }

    /// The right button, or a finger that is held, is for the menu. That is about all that are selected, if this is one of them.
    fn token_menu(
        &mut self,
        id: &str,
        seat: &str,
        number: Option<u64>,
        props: &[Prop],
    ) -> io::Result<Handled> {
        self.end_touch(id)?;
        let Some(field) = self.fields.get_mut(id).filter(|f| !f.has_no_menu()) else {
            return Ok(Handled::No);
        };
        let mut all = field.tokens.all.iter();
        let Some(at) = all.position(|t| Some(t.number) == number) else {
            return Ok(Handled::No);
        };
        if !field.tokens.range().is_some_and(|r| r.contains(&at)) {
            field.tokens.picked = Some((at, at));
        }
        let had_focus = field.has(seat);
        self.take_focus(id, seat, !had_focus)?;
        self.update(id, seat, false)?;
        let (x, y) = crate::place(props);
        let at = [Prop::val("x", x.to_string()), Prop::val("y", y.to_string())];
        self.open_menu(id, seat, &at)?;
        Ok(Handled::Yes)
    }

    /// Cut, copy or deselect tokens.
    pub fn take_picked(&mut self, id: &str, seat: &str, name: &str) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        if name == "deselect" {
            field.tokens.picked = None;
            return Ok(());
        }
        let text = field.tokens.text();
        if name == "cut" && !field.editor.is_read_only {
            field.tokens.remove_picked();
        }
        self.copy(seat, text, None)
    }

    /// A key that is for the list or the tokens, or that changes a number. Nothing if it is for the text.
    pub fn choice_key(
        &mut self,
        id: &str,
        seat: &str,
        props: &[Prop],
    ) -> io::Result<Option<Handled>> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(None);
        };
        let key = prop(props, "key").unwrap_or_default();
        let is_command = ["mod-ctrl", "mod-meta"].iter().any(|m| flag(props, m));
        let has_shift = flag(props, "mod-shift");
        let can_change = !field.editor.is_read_only;
        let is_down = key == "ArrowDown";
        if matches!(key, "ArrowUp" | "ArrowDown") && !is_command {
            let amount = field.form.as_ref().and_then(|f| f.amount());
            if field.list.is_open {
                field.step(is_down);
                self.draw_list(id, seat)?;
                return Ok(Some(Handled::Yes));
            }
            if field.kind == Kind::Combo && can_change {
                self.open_list(id, seat)?;
                return Ok(Some(Handled::Yes));
            }
            let steps = if is_down { -1 } else { 1 } * if has_shift { 10 } else { 1 };
            let new = amount.and_then(|a| a.next(field.editor.text(), steps));
            if let Some(new) = new.filter(|_| can_change) {
                field.editor.settle(seat, &new);
                field.editor.move_caret(seat, Step::All, true, false);
                return Ok(Some(Handled::Yes));
            }
            return Ok(None);
        }
        if field.list.is_open && !is_command {
            match key {
                "Escape" => {
                    self.close_list(id)?;
                    return Ok(Some(Handled::Yes));
                }
                "Enter" | "Tab" => {
                    let current = field.list.current;
                    let is_done = key == "Tab" && field.kind == Kind::Combo;
                    if let Some(current) = current {
                        self.choose(id, seat, current)?;
                        // Then, it goes to the next field.
                        let handled = if is_done { Handled::No } else { Handled::Yes };
                        return Ok(Some(handled));
                    }
                    self.close_list(id)?;
                    return Ok(None);
                }
                _ => {}
            }
        }
        let Some(field) = self.fields.get_mut(id).filter(|f| f.kind == Kind::Tokens) else {
            return Ok(None);
        };
        let is_empty = field.editor.text().is_empty();
        let count = field.tokens.all.len();
        let picked = field.tokens.picked;
        if is_command {
            let letter = key.to_lowercase();
            return match (&*letter, picked.is_some()) {
                ("a", _) if is_empty && count > 0 => {
                    field.tokens.picked = Some((0, count - 1));
                    Ok(Some(Handled::Yes))
                }
                ("c" | "x", true) => {
                    let name = if letter == "x" { "cut" } else { "copy" };
                    self.take_picked(id, seat, name)?;
                    Ok(Some(Handled::Yes))
                }
                _ => Ok(None),
            };
        }
        let selection = field.editor.seat(seat);
        let at_start = selection.head == 0 && selection.range().is_empty();
        let (back, forth) = match byo_kit::localized::is_mirrored() {
            true => ("ArrowRight", "ArrowLeft"),
            false => ("ArrowLeft", "ArrowRight"),
        };
        let pick = |from: usize, to: usize| match has_shift {
            true => Some((from, to)),
            false => Some((to, to)),
        };
        let handled = match (key, picked) {
            ("Enter", None) if !is_empty && can_change => field.take_tokens(seat, true),
            ("Backspace", None) if at_start && count > 0 && can_change => {
                field.tokens.picked = Some((count - 1, count - 1));
                true
            }
            ("Backspace" | "Delete", Some(_)) if can_change => field.tokens.remove_picked(),
            (key, None) if key == back && at_start && count > 0 => {
                field.tokens.picked = Some((count - 1, count - 1));
                true
            }
            (key, Some((from, at))) if key == back => {
                field.tokens.picked = pick(from, at.saturating_sub(1));
                true
            }
            (key, Some((from, at))) if key == forth => {
                field.tokens.picked = match at + 1 < count {
                    true => pick(from, at + 1),
                    false => None,
                };
                true
            }
            ("Escape", Some(_)) => {
                field.tokens.picked = None;
                true
            }
            _ => false,
        };
        Ok(handled.then_some(Handled::Yes))
    }

    /// Tell the app which tokens there are, if that has changed.
    pub fn report_tokens(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id).filter(|f| f.kind == Kind::Tokens) else {
            return Ok(());
        };
        let values = field.tokens.values();
        if values == field.tokens.told {
            return Ok(());
        }
        field.tokens.told.clone_from(&values);
        field.tokens.echoes.push_back(values.clone());
        if field.tokens.echoes.len() > 64 {
            field.tokens.echoes.pop_front();
        }
        if !field.wants(&EventKind::Change) {
            return Ok(());
        }
        let wrong = field.tokens.all.iter().filter(|t| t.is_wrong).count();
        let mut props = vec![Prop::val("values", values), Prop::val("seat", seat)];
        props.extend((wrong > 0).then(|| Prop::val("wrong", wrong.to_string())));
        let next = self.sequences.entry("change").or_default();
        let seq = *next;
        *next += 1;
        Emitter::new(&mut self.out).frame(|em| em.event("change", seq, id, &props))
    }

    /// The field is gone.
    pub fn forget_list(&mut self, id: &str, field: &Field) -> io::Result<()> {
        if field.list.drawn == 0 {
            return Ok(());
        }
        let list = format!("{}-list", id_prefix(id));
        Emitter::new(&mut self.out).frame(|em| em.destroy("popup", &list))
    }

    /// Say what is selected, for `.select` with tokens: none of them is any more.
    pub fn leave_tokens(&mut self, id: &str) {
        if let Some(field) = self.fields.get_mut(id) {
            field.tokens.leave();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        assert_eq!(Choice::read("us=United States").label, "United States");
        assert_eq!(Choice::read("=a=b"), Choice::new("a=b"));
        for text in ["a", "a=b", "=a=b"] {
            assert_eq!(Choice::read(text).write(), text);
        }
        let odd = read_token("Ana <a=b@c.d>");
        assert_eq!(odd.write(), "=a=b@c.d");
    }

    #[test]
    fn people() {
        let of = |text| {
            let choice = read_token(text);
            (choice.value, choice.label)
        };
        let some = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            of(" Ana Silva <ana@example.com>"),
            some("ana@example.com", "Ana Silva")
        );
        assert_eq!(
            of("<ana@example.com>"),
            some("ana@example.com", "ana@example.com")
        );
        assert_eq!(of("a < b >"), some("a < b >", "a < b >"));
        let (parts, rest) = split("\"Silva, Ana\" <a@b.c>; x, y", ",;");
        assert_eq!(parts, ["\"Silva, Ana\" <a@b.c>", " x"]);
        assert_eq!(rest, " y");
    }
}
