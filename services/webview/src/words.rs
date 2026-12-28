//! What people can do with the text of a page: look it up, share it, and have it read aloud, rewritten or corrected.
//!
//! What a page says is only data here: nothing of it is sent to anyone before someone has chosen that in a menu of ours.
//! The [`Do`]s are for whoever has the pages, which are these views or the browser.

use std::collections::{HashMap, HashSet};

use byo::Prop;
use byo_kit::alert::{Alert, Answer};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::share;
use byo_kit::spelling::Spelling;
use byo_kit::text_tools::{self, Can, Item, TextTools};

use crate::record;
use crate::wire::Value;

/// How much is read aloud or told at once, in characters
const MOST: usize = 100_000;
/// More than this isn't looked through for mistakes at once, in bytes.
const MOST_CHECKED: usize = 200_000;

/// The settings of the text daemon, which count for pages, too
const SPELLING: &str = "words-spelling";
const LEARNED: &str = "words-learned";

/// What a page is like now
pub struct Here {
    /// The number of the page in IDs, such as `page-3`
    pub t: u64,
    /// Who does something
    pub seat: String,
    /// What questions are about
    pub window: Option<String>,
    /// Someone can type where the caret is.
    pub can_change: bool,
    pub is_private: bool,
    /// `InputMethodState`
    pub ime: Value,
}

impl Here {
    fn is_secret(&self) -> bool {
        self.ime.get("is_sensitive").flag()
    }

    /// Whether something is selected in a field
    pub fn has_selected(&self) -> bool {
        let at = |name| self.ime.get(name).number() as i64;
        self.can_change && at("cursor_position") != at("anchor_position")
    }

    fn can(&self, has_selected: bool) -> Can {
        Can {
            speak: !self.is_secret(),
            has_selected,
            dictate: self.can_change && !self.is_secret(),
        }
    }
}

/// What is left to do
#[derive(Debug)]
pub enum Do {
    /// Something for the page. The number of its view is missing.
    Page(&'static str, Value),
    /// Ask `?write` of someone, and call [`Words::written`] with the first number and the answer.
    Write(u64, String, Vec<Prop>),
    /// Send `?share` with a text to an app. The answer doesn't matter.
    Share(&'static str, Vec<Prop>),
    Copy(String),
}

/// What the selected text is for
enum Asked {
    /// The answer to a `?text-context`
    Context(u64),
    /// `is_all` is after everything was selected for it.
    Speak {
        seat: String,
        is_all: bool,
    },
    Write {
        name: String,
        seat: String,
        is_all: bool,
    },
    Share(String),
    /// Whether it is still what was rewritten
    Replace {
        old: String,
        new: String,
    },
    LookUp(String),
}

/// A text that someone else works on
struct Written {
    t: u64,
    seat: String,
    text: String,
}

/// What the open menu of a page is about
#[derive(Default)]
struct Menu {
    word: String,
    wrong: String,
    guesses: Vec<String>,
    /// Nobody has selected something before, so it is about all of the field.
    is_guess: bool,
}

pub struct Words {
    out: SharedOut,
    client: String,
    tools: TextTools,
    spelling: Spelling,
    /// Words that aren't wrong in a page: which engine, and what it calls the page
    ignored: HashSet<(u64, i64, String)>,
    next: u64,
    asked: HashMap<u64, (u64, Asked)>,
    written: HashMap<u64, Written>,
    menus: HashMap<u64, Menu>,
    /// Pages where something was selected when the right button was pressed
    selected: HashSet<u64>,
    /// Answers that could still be copied, by the page
    left: HashMap<u64, String>,
    /// Pages with an alert, and those with a `share`
    alerts: HashSet<u64>,
    shares: HashSet<u64>,
}

/// The place in a text that the engine means, which counts UTF-16
fn units(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

/// No more than that many bytes of a text
fn start(text: &str, most: usize) -> &str {
    let mut ends = (0..=most.min(text.len())).rev();
    let end = ends.find(|i| text.is_char_boundary(*i));
    &text[..end.unwrap_or(0)]
}

fn limited(text: &str) -> String {
    text.chars().take(MOST).collect()
}

impl Words {
    /// `client` is what we are called.
    pub fn new(out: SharedOut, client: String) -> Self {
        out.batch(|em| {
            em.observe_many(&text_tools::OBSERVED)?;
            let setting = |key, default| {
                [
                    val("domain", "text"),
                    val("key", key),
                    val("default", default),
                ]
            };
            em.upsert("setting", SPELLING, &setting("spelling", "auto"))?;
            em.upsert("setting", LEARNED, &setting("learned", ""))
        });
        Self {
            out,
            client,
            tools: TextTools::default(),
            spelling: Spelling::default(),
            ignored: HashSet::new(),
            next: 0,
            asked: HashMap::new(),
            written: HashMap::new(),
            menus: HashMap::new(),
            selected: HashSet::new(),
            left: HashMap::new(),
            alerts: HashSet::new(),
            shares: HashSet::new(),
        }
    }

    #[cfg(test)]
    fn with(mut self, spelling: Spelling) -> Self {
        self.spelling = spelling;
        self
    }

    /// Something about the services that do all this. Returns whether it was.
    pub fn learn(&mut self, kind: &str, id: &str, props: &[Prop], is_new: bool) -> bool {
        self.tools.learn(kind, id, props, is_new)
    }

    pub fn forget_tool(&mut self, kind: &str, id: &str) -> bool {
        self.tools.forget(kind, id)
    }

    pub fn tools(&self) -> &TextTools {
        &self.tools
    }

    /// Whether `!change` was about one of our settings
    pub fn setting(&self, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        match id {
            SPELLING => self.spelling.set_languages(value),
            LEARNED => self.spelling.set_learned(value),
            _ => return false,
        }
        true
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    // -- Menus ------------------------------------------------------------------------

    /// The right button is pressed in a page, which may select a word.
    pub fn pressed(&mut self, here: &Here) {
        match here.has_selected() {
            true => self.selected.insert(here.t),
            false => self.selected.remove(&here.t),
        };
    }

    /// What is before all else in the menu of the right button, and what comes at the end. `request` is a
    /// `ContextMenuRequest`.
    pub fn menu(&mut self, here: &Here, request: &Value) -> [Vec<Item>; 2] {
        let is_text = matches!(request.get("kind").text().as_str(), "Page" | "");
        let selected = request.get("selected_text").text();
        let selected = selected.trim();
        let is_secret = here.is_secret();
        let wrong = request.get("misspelled_word").text();
        let guesses = request.get("spelling_guesses").list();
        let guesses: Vec<String> = guesses.iter().map(Value::text).collect();
        // The engine may not have said yet what kind of field it is.
        let is_known = here.can_change || !request.get("is_editable").flag();
        let word = match (selected, is_secret) {
            (_, true) => "",
            ("", _) => wrong.as_str(),
            (selected, _) => &selected[text_tools::words_at(selected, 0..selected.len())],
        };
        let word = word.to_owned();
        let mut first = Vec::new();
        if !wrong.is_empty() && !is_secret {
            let all = guesses.iter().enumerate();
            first.extend(all.map(|(i, guess)| Item::new(format!("fix{i}"), guess.as_str())));
            if guesses.is_empty() {
                first.push(Item::off("none", "No Guesses Found"));
            }
            first.push(Item::Line("spelling-line"));
            first.push(Item::new("learn", "Learn Spelling"));
            first.push(Item::new("ignore", "Ignore Spelling"));
            first.push(Item::Line("spelling-line2"));
        }
        if let Some(look_up) = self.tools.look_up(&word) {
            first.extend([look_up, Item::Line("word-line")]);
        }
        let is_guess = here.can_change && !self.selected.contains(&here.t);
        let has_selected = !selected.is_empty() && !is_guess;
        let mut last = Vec::new();
        if is_text && is_known && !is_secret {
            if !selected.is_empty() {
                let share = Item::new("share-text", share::LABEL);
                last.extend([Item::Line("share-line"), share]);
            }
            if self.can_write(here) && (here.can_change || !selected.is_empty()) {
                last.extend(self.tools.writing(here.can_change));
            }
            last.extend(self.tools.speech(here.can(has_selected)));
        }
        let menu = Menu {
            word,
            wrong,
            guesses,
            is_guess,
        };
        self.menus.insert(here.t, menu);
        [first, last]
    }

    /// Whether texts of a page may be given to the writing tools
    pub fn can_write(&self, here: &Here) -> bool {
        self.tools.writer().is_some() && !here.is_private && !here.is_secret()
    }

    /// Which names in the standard Edit menu are possible now, and which aren't
    pub fn standards(&self, here: &Here) -> [Vec<&'static str>; 2] {
        self.tools.standards(here.can(here.has_selected()))
    }

    /// Someone has chosen something in a menu. Returns nothing if it isn't one of these.
    pub fn chosen(&mut self, here: &Here, name: &str, is_context: bool) -> Option<Vec<Do>> {
        // What the menu of the right button was about has nothing to do with the others.
        let menu = self.menus.get(&here.t).filter(|_| is_context);
        let is_guess = menu.is_some_and(|m| m.is_guess);
        let seat = here.seat.clone();
        if let Some(i) = name.strip_prefix("fix") {
            let guess = menu.and_then(|m| m.guesses.get(i.parse::<usize>().ok()?))?;
            let values = record! { replacement: guess.as_str() };
            return Some(vec![Do::Page(
                "view_replace_context_menu_misspelling",
                values,
            )]);
        }
        if let Some(tool) = name.strip_prefix("write-") {
            if !self.can_write(here) {
                return Some(Vec::new());
            }
            let is_all = is_guess && here.can_change;
            let asked = Asked::Write {
                name: tool.to_owned(),
                seat,
                is_all,
            };
            return Some(self.ask(here.t, asked, is_all));
        }
        Some(match name {
            "learn" | "ignore" => {
                let word = menu.map(|m| m.wrong.as_str())?;
                let message = match name {
                    "learn" => "view_learn_misspelling",
                    _ => "view_ignore_misspelling",
                };
                vec![Do::Page(message, record! { word: word })]
            }
            "look-up" => match menu.map(|m| m.word.clone()) {
                Some(word) => {
                    self.look_up(here, &word, &seat);
                    Vec::new()
                }
                None => self.ask(here.t, Asked::LookUp(seat), false),
            },
            "share-text" => self.ask(here.t, Asked::Share(seat), false),
            // Not for everyone in the room.
            "speak" if here.is_secret() => Vec::new(),
            "speak" => {
                let is_all = is_guess && here.can_change;
                self.ask(here.t, Asked::Speak { seat, is_all }, is_all)
            }
            "stop-speaking" | "dictate" => {
                let is_fine = name != "dictate" || here.can(false).dictate;
                if let Some((message, place)) = self.tools.message(name).filter(|_| is_fine) {
                    self.page(|page| page.message(message, &place, &[val("seat", seat)]));
                }
                Vec::new()
            }
            _ => return None,
        })
    }

    /// `byo-dictionary` shows what a word means, next to it.
    fn look_up(&self, here: &Here, word: &str, seat: &str) {
        let place = self.tools.dictionary();
        if let Some(place) = place.filter(|_| !word.is_empty() && !here.is_secret()) {
            let at = format!("{}:spot-{}", self.client, here.t);
            let props = [val("text", word), val("seat", seat), val("at", at)];
            self.page(|page| page.message("look-up", place, &props));
        }
    }

    /// Have the page say what is selected, or select everything first.
    fn ask(&mut self, t: u64, asked: Asked, is_all: bool) -> Vec<Do> {
        let number = self.number();
        self.asked.insert(number, (t, asked));
        let all = is_all.then(|| Do::Page("view_select_all", record! {}));
        let text = Do::Page("view_request_selected_text", record! { request_id: number });
        all.into_iter().chain([text]).collect()
    }

    // -- Answers ----------------------------------------------------------------------

    /// What to answer to `?text-context` of someone else, such as input methods and dictionaries. If the page
    /// has to be asked first, it is what for, and [`selected`](Self::selected) answers later.
    pub fn context(&mut self, here: &Here, seq: u64) -> Result<Vec<Prop>, Vec<Do>> {
        if here.is_secret() {
            return Ok(vec![val("error", "unhandled")]);
        }
        if here.can_change && !here.has_selected() {
            return Ok(self.around(here, ""));
        }
        Err(self.ask(here.t, Asked::Context(seq), false))
    }

    fn around(&self, here: &Here, selected: &str) -> Vec<Prop> {
        let caret = val("caret", format!("{}:spot-{}", self.client, here.t));
        if !here.can_change {
            // Nothing can be typed there, but what is selected can be looked up.
            return vec![
                val("error", "read-only"),
                val("selected", limited(selected)),
                caret,
            ];
        }
        // The caret is at one end of what is selected.
        let [before, after] =
            ["text_before_cursor", "text_after_cursor"].map(|name| here.ime.get(name).text());
        let at = |name| here.ime.get(name).number();
        let (before, after) = match at("cursor_position") > at("anchor_position") {
            true => (before.strip_suffix(selected).unwrap_or(&before), &*after),
            false => (&*before, after.strip_prefix(selected).unwrap_or(&after)),
        };
        vec![
            val("before", before),
            val("selected", limited(selected)),
            val("after", after),
            caret,
        ]
    }

    /// The page says what is selected, in a `view_selected_text`.
    pub fn selected(&mut self, here: &Here, value: &Value) -> Vec<Do> {
        let number = value.get("request_id").id();
        let Some((_, asked)) = self.asked.remove(&number).filter(|(t, _)| *t == here.t) else {
            return Vec::new();
        };
        let text = value.get("text").text();
        let is_empty = text.trim().is_empty();
        // It may be another field now.
        let is_secret = here.is_secret();
        match asked {
            Asked::Context(seq) => {
                let props = match is_secret || (is_empty && !here.can_change) {
                    true => vec![val("error", "unhandled")],
                    false => self.around(here, &text),
                };
                self.out
                    .batch(|em| em.response("text-context", seq, &props));
            }
            _ if is_secret => {}
            Asked::Speak {
                seat,
                is_all: false,
            } if is_empty => {
                return self.ask(here.t, Asked::Speak { seat, is_all: true }, true);
            }
            Asked::Speak { seat, .. } => {
                if let Some(reader) = self.tools.reader().filter(|_| !is_empty) {
                    let props = [val("text", limited(&text)), val("seat", seat)];
                    self.page(|page| page.message("speak", reader, &props));
                }
            }
            Asked::Write {
                name,
                seat,
                is_all: false,
            } if is_empty && here.can_change => {
                let is_all = true;
                return self.ask(here.t, Asked::Write { name, seat, is_all }, true);
            }
            Asked::Write { is_all: false, .. } if is_empty => {
                let text = "Select the text that you want to use Writing Tools for.";
                self.warn(here, ("No text is selected", text), None);
            }
            Asked::Write { name, seat, .. } => return self.write(here, &name, &seat, text),
            Asked::Share(seat) if !is_empty => self.share(here, &seat, &text),
            Asked::Share(_) => {}
            Asked::LookUp(seat) => {
                let [before, after] = ["text_before_cursor", "text_after_cursor"]
                    .map(|name| here.ime.get(name).text());
                let (text, range) = match is_empty {
                    true => (before.clone() + &after, before.len()..before.len()),
                    false => (text.clone(), 0..text.len()),
                };
                let word = text_tools::words_at(&text, range);
                self.look_up(here, &text[word], &seat);
            }
            Asked::Replace { old, new } => {
                if text != old || !here.can_change {
                    self.warn(here, text_tools::CHANGED, Some(new));
                    return Vec::new();
                }
                // As if someone had typed it, so the page hears about it, and it can be undone.
                let values = record! { text: new, replacement_start: 0, replacement_length: 0 };
                return vec![Do::Page("view_commit_text_from_input_method", values)];
            }
        }
        Vec::new()
    }

    fn write(&mut self, here: &Here, name: &str, seat: &str, text: String) -> Vec<Do> {
        if text.trim().is_empty() || !self.can_write(here) {
            return Vec::new();
        }
        if text.chars().count() > MOST {
            let problem = text_tools::problem("too-long").unwrap_or_default();
            self.warn(here, problem, None);
            return Vec::new();
        }
        if let Some((app, props)) = self.tools.in_app(name, &text, seat) {
            return vec![Do::Share(app, props)];
        }
        let Some((place, mut props)) = self.tools.write(name, &text, seat) else {
            return Vec::new();
        };
        props.extend(here.can_change.then(|| flag("can-replace")));
        props.push(val("at", format!("{}:spot-{}", self.client, here.t)));
        let number = self.number();
        let written = Written {
            t: here.t,
            seat: seat.to_owned(),
            text,
        };
        self.written.insert(number, written);
        vec![Do::Write(number, place, props)]
    }

    /// Which page an answer to `?write` is for, if it is still there, and who wanted it
    pub fn page_of(&self, number: u64) -> Option<(u64, String)> {
        let written = self.written.get(&number)?;
        Some((written.t, written.seat.clone()))
    }

    /// Someone has accepted an answer, or there is none.
    pub fn written(&mut self, here: &Here, number: u64, props: &[Prop]) -> Vec<Do> {
        let Some(written) = self.written.remove(&number) else {
            return Vec::new();
        };
        if let Some(error) = get(props, "error") {
            if let Some(problem) = text_tools::problem(error) {
                self.warn(here, problem, None);
            }
            return Vec::new();
        }
        let new = get(props, "text").unwrap_or_default().to_owned();
        if !here.can_change || here.is_secret() {
            self.warn(here, text_tools::CHANGED, Some(new));
            return Vec::new();
        }
        let asked = Asked::Replace {
            old: written.text,
            new,
        };
        self.ask(here.t, asked, false)
    }

    /// Say why something didn't work. `left` is an answer that would be lost otherwise.
    fn warn(&mut self, here: &Here, (title, text): (&str, &str), left: Option<String>) {
        let mut alert = Alert::new(title).text(text);
        if left.is_some() {
            alert = alert.button("copy", "Copy New Text").cancel();
        }
        if let Some(window) = &here.window {
            alert = alert.parent(window);
        }
        if !here.seat.is_empty() {
            alert = alert.with("seat", &here.seat);
        }
        match left {
            Some(text) => self.left.insert(here.t, text),
            None => self.left.remove(&here.t),
        };
        self.alerts.insert(here.t);
        self.page(|page| alert.put(&format!("words-alert-{}", here.t), page));
    }

    fn share(&mut self, here: &Here, seat: &str, text: &str) {
        let id = format!("words-share-{}", here.t);
        let what = vec![val("text", limited(text))];
        self.shares.insert(here.t);
        self.page(|page| match &here.window {
            Some(window) => share::ask(&id, window, what, seat, page),
            None => {
                let mut props = what;
                props.extend((!seat.is_empty()).then(|| val("seat", seat)));
                page.put("share", &id, &props);
            }
        });
    }

    /// Something about an alert or a `share` of ours: `name` is the ID without the number. Returns nothing if it is about
    /// something else.
    pub fn event(&mut self, name: &str, t: u64, kind: &str, props: &[Prop]) -> Option<Vec<Do>> {
        match (name, kind) {
            ("words-alert", "press" | "close") => {
                self.alerts.remove(&t);
                self.page(|page| page.remove("alert", &format!("words-alert-{t}")));
                let left = self.left.remove(&t);
                let is_copy = kind == "press" && Answer::of(props).button == "copy";
                Some(left.filter(|_| is_copy).map(Do::Copy).into_iter().collect())
            }
            ("words-share", "done" | "close") => {
                self.shares.remove(&t);
                self.page(|page| page.remove("share", &format!("words-share-{t}")));
                Some(Vec::new())
            }
            _ => None,
        }
    }

    /// What was in a page is gone.
    pub fn forget(&mut self, t: u64) {
        self.menus.remove(&t);
        self.selected.remove(&t);
        let gone = self.asked.extract_if(|_, (of, _)| *of == t);
        let gone: Vec<Asked> = gone.map(|(_, (_, asked))| asked).collect();
        for asked in gone {
            if let Asked::Context(seq) = asked {
                let props = [val("error", "unhandled")];
                self.out
                    .batch(|em| em.response("text-context", seq, &props));
            }
        }
        let gone = self.written.extract_if(|_, w| w.t == t);
        let seats: Vec<String> = gone.map(|(_, w)| w.seat).collect();
        if let Some(place) = self.tools.writer() {
            for seat in seats {
                self.page(|page| page.message("stop", place, &[val("seat", seat)]));
            }
        }
    }

    /// The page and its view are gone.
    pub fn close(&mut self, t: u64) {
        self.forget(t);
        self.left.remove(&t);
        let (alert, share) = (self.alerts.remove(&t), self.shares.remove(&t));
        self.page(|page| {
            if alert {
                page.remove("alert", &format!("words-alert-{t}"));
            }
            if share {
                page.remove("share", &format!("words-share-{t}"));
            }
        });
    }

    // -- Spelling ---------------------------------------------------------------------

    /// What the engine wants to know about the words in fields. The outer one is whether it was about that, and the inner
    /// one is what to tell it. `hub` is which engine it is, if there are several.
    pub fn spell(
        &mut self,
        hub: u64,
        name: &str,
        value: &Value,
    ) -> Option<Option<(&'static str, Value)>> {
        let request = value.get("request_id").id();
        let page = value.get("document_tag").number() as i64;
        let word = || value.get("word").text();
        Some(match name {
            "spell_checker_check" => {
                let text = value.get("text").text();
                let text = start(&text, MOST_CHECKED);
                let (mut errors, mut at, mut offset) = (Vec::<Value>::new(), 0, 0);
                for wrong in self.spelling.wrong(text) {
                    let word = &text[wrong.clone()];
                    if self.ignored.contains(&(hub, page, word.to_owned())) {
                        continue;
                    }
                    offset += units(&text[at..wrong.start]);
                    errors.push(record! { offset: offset, length: units(word) });
                    offset += units(word);
                    at = wrong.end;
                }
                Some((
                    "spell_checker_checked",
                    record! { request_id: request, errors: errors },
                ))
            }
            "spell_checker_guesses" => {
                let guesses = self.spelling.suggest(&word()).into_iter();
                let guesses: Vec<Value> = guesses.map(Value::from).collect();
                Some((
                    "spell_checker_guessed",
                    record! { request_id: request, guesses: guesses },
                ))
            }
            "spell_checker_ignore" => {
                self.ignored.insert((hub, page, word()));
                None
            }
            "spell_checker_learn" => {
                self.spelling.learn(&word());
                let all: Vec<String> = self.spelling.learned().iter().cloned().collect();
                let props = [val("value", all.join("\n")), val("type", "list")];
                self.page(|page| page.message("set", LEARNED, &props));
                None
            }
            "spell_checker_close_document" => {
                self.ignored.retain(|(h, p, _)| (*h, *p) != (hub, page));
                None
            }
            // It isn't told that we could do these.
            "spell_checker_suggest" => {
                Some(("spell_checker_suggested", record! { request_id: request }))
            }
            "spell_checker_find_text_replacement" => Some((
                "spell_checker_found_text_replacement",
                record! { request_id: request },
            )),
            _ => return None,
        })
    }

    /// An engine has ended.
    pub fn forget_hub(&mut self, hub: u64) {
        self.ignored.retain(|(h, ..)| *h != hub);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{Schema, Writer};
    use byo_kit::out::test_out;

    struct Test {
        words: Words,
        take: Box<dyn Fn() -> String>,
        schema: Schema,
        here: Here,
    }

    impl Test {
        fn new() -> Self {
            let (out, take) = test_out();
            let mut words = Words::new(out, "app".into());
            let props = [flag("available"), val("languages", "German")];
            words.learn("writing-tools", "a:writing", &props, true);
            words.learn("dictionary", "d:all", &[], true);
            words.learn("speech", "s:main", &[], true);
            words.learn("dictation", "l:main", &[], true);
            take();
            Self {
                words,
                take: Box::new(take),
                schema: crate::hub::schema(),
                here: Here {
                    t: 2,
                    seat: "c:s".into(),
                    window: Some("w-1".into()),
                    can_change: false,
                    is_private: false,
                    ime: Value::Empty,
                },
            }
        }

        fn field(mut self) -> Self {
            self.here.can_change = true;
            self.here.ime = record! {
                is_enabled: true, cursor_position: 7, anchor_position: 4,
                text_before_cursor: "one two", text_after_cursor: " three",
            };
            self
        }

        fn menu(&mut self, request: Value) -> String {
            self.words.pressed(&self.here);
            let items = self.words.menu(&self.here, &request).concat();
            let mut page = Page::new(());
            text_tools::draw(&mut page, &items, &|name| format!("ctx-{name}-2"));
            String::from_utf8(page.commands).unwrap()
        }

        fn choose(&mut self, name: &str) -> Vec<Do> {
            self.words.chosen(&self.here, name, true).expect(name)
        }

        /// The number in what the page is asked. All has to be what the engine takes.
        fn asked(&self, all: &[Do]) -> u64 {
            for one in all {
                self.check(one);
            }
            match all.last() {
                Some(Do::Page("view_request_selected_text", values)) => {
                    values.get("request_id").id()
                }
                other => panic!("{other:?}"),
            }
        }

        fn check(&self, one: &Do) {
            let Do::Page(name, Value::Record(values)) = one else {
                return;
            };
            let mut values = values.clone();
            values.push(("view_id".into(), 1_u64.into()));
            let message = self.schema.server.message(name).expect(name);
            let server = &self.schema.server;
            Writer::message(&self.schema, server, message, &Value::Record(values)).unwrap();
        }

        fn selects(&mut self, request: u64, text: &str) -> Vec<Do> {
            let text = Some(text.as_bytes().to_vec());
            let value = record! { request_id: request, text: text };
            self.words.selected(&self.here, &value)
        }
    }

    #[test]
    fn a_text_that_cant_be_changed() {
        let mut t = Test::new();
        let shown = t.menu(record! { kind: "Page", selected_text: Some("two dogs") });
        for part in [
            "ctx-look-up-2 label=\"Look Up “two dogs”\"",
            "ctx-share-text-2",
            "ctx-writing-2",
            "ctx-write-summarize-2",
            "label=\"Speak Selection\"",
        ] {
            assert!(shown.contains(part), "{part}: {shown}");
        }
        assert!(
            !shown.contains("proofread") && !shown.contains("dictate"),
            "{shown}"
        );
        // Nothing was sent to anyone yet.
        assert_eq!((t.take)(), "");
        t.choose("look-up");
        let out = (t.take)();
        assert!(
            out.contains(".look-up d:all text=\"two dogs\" seat=c:s at=app:spot-2"),
            "{out}"
        );
        let asked = t.choose("write-to0");
        assert_eq!((t.take)(), "");
        let asked = t.asked(&asked);
        let all = t.selects(asked, "two\ndogs");
        let [Do::Write(_, place, props)] = &all[..] else {
            panic!("{all:?}");
        };
        assert_eq!(place, "a:writing");
        assert_eq!(get(props, "text"), Some("two\ndogs"));
        assert_eq!(get(props, "language"), Some("German"));
        assert!(!byo_kit::props::has(props, "can-replace"));

        let asked = t.choose("speak");
        let asked = t.asked(&asked);
        t.selects(asked, "two dogs");
        let out = (t.take)();
        assert!(
            out.contains(".speak s:main text=\"two dogs\" seat=c:s"),
            "{out}"
        );
        // Answers that nobody waits for do nothing.
        assert!(t.selects(asked, "more").is_empty() && t.selects(99, "more").is_empty());
        assert_eq!((t.take)(), "");

        let asked = t.choose("share-text");
        let asked = t.asked(&asked);
        t.selects(asked, "two dogs");
        let out = (t.take)();
        assert!(
            out.contains("+share words-share-2 parent=w-1 text=\"two dogs\""),
            "{out}"
        );
        assert!(t.words.event("words-share", 2, "done", &[]).is_some());
        assert!((t.take)().contains("-share words-share-2"));
    }

    #[test]
    fn rewriting_a_field() {
        let mut t = Test::new().field();
        let request = || record! { kind: "Page", is_editable: true, selected_text: Some("two") };
        let shown = t.menu(request());
        assert!(
            shown.contains("proofread") && shown.contains("Start Dictation"),
            "{shown}"
        );
        let write = |t: &mut Test| {
            t.menu(request());
            let asked = t.choose("write-rewrite");
            let asked = t.asked(&asked);
            let all = t.selects(asked, "two");
            let [Do::Write(number, _, props)] = &all[..] else {
                panic!("{all:?}");
            };
            assert!(byo_kit::props::has(props, "can-replace"));
            assert_eq!(t.words.page_of(*number), Some((2, "c:s".into())));
            let answer = [val("how", "replace"), val("text", "zwei")];
            let all = t.words.written(&t.here, *number, &answer);
            t.asked(&all)
        };
        let asked = write(&mut t);
        let all = t.selects(asked, "two");
        t.check(&all[0]);
        let [Do::Page("view_commit_text_from_input_method", values)] = &all[..] else {
            panic!("{all:?}");
        };
        assert_eq!(values.get("text").text(), "zwei");

        // Someone has changed it, or is somewhere else. Then it can still be copied.
        let asked = write(&mut t);
        assert!(t.selects(asked, "tw").is_empty());
        let out = (t.take)();
        assert!(
            out.contains("+alert words-alert-2") && out.contains("Copy New Text"),
            "{out}"
        );
        let answer = [val("button", "copy")];
        let all = t.words.event("words-alert", 2, "press", &answer).unwrap();
        assert!(
            matches!(&all[..], [Do::Copy(text)] if text == "zwei"),
            "{all:?}"
        );

        // Only the right button has selected something, so it is about everything.
        t.here.ime = record! { is_enabled: true, cursor_position: 3, anchor_position: 3 };
        t.menu(request());
        let all = t.choose("write-proofread");
        assert!(matches!(&all[0], Do::Page("view_select_all", _)), "{all:?}");
        t.asked(&all);

        // The page is gone, so nobody waits any more.
        t.here = Test::new().field().here;
        write(&mut t);
        t.menu(request());
        let asked = t.choose("write-rewrite");
        let asked = t.asked(&asked);
        let all = t.selects(asked, "two");
        assert!(matches!(&all[..], [Do::Write(..)]), "{all:?}");
        t.words.forget(2);
        assert!((t.take)().contains(".stop a:writing seat=c:s"));
    }

    #[test]
    fn what_is_nobodys_business() {
        let mut t = Test::new().field();
        t.here.is_private = true;
        let request = || record! { kind: "Page", is_editable: true, selected_text: Some("two") };
        let shown = t.menu(request());
        assert!(
            !shown.contains("Writing Tools") && shown.contains("ctx-speak-2"),
            "{shown}"
        );
        assert!(t.choose("write-rewrite").is_empty());

        let mut t = Test::new().field();
        t.here.ime = record! { is_enabled: true, is_sensitive: true };
        let shown = t.menu(request());
        assert_eq!(shown, "");
        assert!(t.choose("write-rewrite").is_empty() && t.choose("speak").is_empty());
        assert!(t.choose("dictate").is_empty());
        let answer = t.words.context(&t.here, 5).unwrap();
        assert_eq!(answer, [val("error", "unhandled")]);
        assert_eq!((t.take)(), "");

        // Someone has gone on to a password before the page has answered.
        let mut t = Test::new().field();
        t.menu(request());
        let asked = t.choose("write-rewrite");
        let asked = t.asked(&asked);
        t.here.ime = record! { is_enabled: true, is_sensitive: true };
        assert!(t.selects(asked, "two").is_empty());

        // The engine hasn't said yet what is typed there.
        t.here.can_change = false;
        t.here.ime = Value::Empty;
        let shown = t.menu(request());
        assert!(!shown.contains("Writing Tools"), "{shown}");
    }

    #[test]
    fn what_others_want_to_know() {
        let mut t = Test::new().field();
        let asked = t.words.context(&t.here, 5).unwrap_err();
        let asked = t.asked(&asked);
        t.selects(asked, "two");
        let out = (t.take)();
        assert!(
            out.contains(
                ".text-context 5 before=\"one \" selected=two after=\" three\" caret=app:spot-2"
            ),
            "{out}"
        );
        let mut t = Test::new();
        let asked = t.words.context(&t.here, 6).unwrap_err();
        let asked = t.asked(&asked);
        t.selects(asked, "dog");
        let out = (t.take)();
        assert!(
            out.contains(".text-context 6 error=read-only selected=dog"),
            "{out}"
        );
        // Nobody has to wait for a page that is gone.
        let asked = t.words.context(&t.here, 7).unwrap_err();
        t.asked(&asked);
        t.words.close(2);
        assert!((t.take)().contains(".text-context 7 error=unhandled"));
    }

    #[test]
    fn spelling() {
        let mut t = Test::new().field();
        let (out, take) = test_out();
        let spelling = Spelling::with("SET UTF-8\nTRY word\n", "2\nword\nok\n");
        t.words = Words::new(out, "app".into()).with(spelling);
        take();
        let mut spell = |name: &str, value: Value| {
            let answer = t.words.spell(1, name, &value).unwrap();
            if let Some((name, values)) = &answer {
                let message = t.schema.server.message(name).expect(name);
                Writer::message(&t.schema, &t.schema.server, message, values).unwrap();
            }
            answer.map(|(_, values)| values)
        };
        let check = || record! { request_id: 4_u64, document_tag: 9, text: "😀 ok wrod" };
        let errors = spell("spell_checker_check", check()).unwrap();
        let [error] = errors.get("errors").list() else {
            panic!("{errors:?}");
        };
        // An emoji is two there.
        assert_eq!(error.get("offset").id(), 6);
        assert_eq!(error.get("length").id(), 4);
        let word = || record! { request_id: 5_u64, document_tag: 9, word: "wrod" };
        let guesses = spell("spell_checker_guesses", word()).unwrap();
        assert_eq!(guesses.get("guesses").list()[0].text(), "word");
        assert!(spell("spell_checker_ignore", word()).is_none());
        let errors = spell("spell_checker_check", check()).unwrap();
        assert!(errors.get("errors").list().is_empty());
        spell("spell_checker_close_document", word());
        let errors = spell("spell_checker_check", check()).unwrap();
        assert_eq!(errors.get("errors").list().len(), 1);
        spell("spell_checker_suggest", word());
        spell("spell_checker_find_text_replacement", word());
        spell("spell_checker_learn", word());
        assert!(take().contains(".set words-learned value=wrod type=list"));

        let request = record! {
            kind: "Page", is_editable: true, misspelled_word: Some("wrod"),
            spelling_guesses: vec![Value::from("word")],
        };
        let shown = t.menu(request);
        assert!(
            shown.contains("ctx-fix0-2 label=word") && shown.contains("Learn Spelling"),
            "{shown}"
        );
        let all = t.choose("fix0");
        t.check(&all[0]);
        let all = t.choose("learn");
        t.check(&all[0]);
        let other = t.words.spell(1, "app_open_window", &record! {});
        assert!(other.is_none());
    }
}
