//! The menu of a field, with corrections for a word that is wrong.

use std::io;
use std::ops::Range;

use byo::byo_write;
use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};

use crate::field::id_prefix;
use crate::speech::Can;
use crate::verb::Verb;
use crate::{Daemon, flag, prop, speech, writing};

/// An open menu
pub struct Menu {
    field: String,
    seat: String,
    /// The word that is wrong, and what could be meant
    word: Range<usize>,
    suggestions: Vec<String>,
    /// Nobody has selected something before.
    is_guess: bool,
    /// What “Look Up” is about, and where that is
    looked_up: Range<usize>,
}

/// More than this isn't something to look up.
const LONGEST_WORD: usize = 80;

/// How much of it is in the menu
const SHOWN_WORD: usize = 24;

/// Name, label, shortcut and verb of what is always there
const ITEMS: [(&str, &str, &str, Verb); 4] = [
    ("cut", "Cut", "Ctrl+X", Verb::Cut),
    ("copy", "Copy", "Ctrl+C", Verb::Copy),
    ("paste", "Paste", "Ctrl+V", Verb::Paste),
    (
        "all",
        "Select All",
        "Ctrl+A",
        Verb::Select(crate::edit::Step::All),
    ),
];

/// The start of the IDs of a menu, and what follows
fn split(id: &str) -> Option<(&str, &str)> {
    let id = id.split_once(':').map_or(id, |(_, id)| id);
    let (start, name) = id.rsplit_once("-menu")?;
    Some((start, name.trim_start_matches('-')))
}

/// What “Look Up” is for: the words that are selected, or else the one at the caret
fn looked_up(text: &str, range: Range<usize>) -> Range<usize> {
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '\'' | '’');
    let range = match range.is_empty() {
        false => range,
        true => {
            let (before, after) = text.split_at(range.start);
            let end = after.len() - after.trim_start_matches(is_word).len();
            before.trim_end_matches(is_word).len()..range.start + end
        }
    };
    let is_around = |c: char| !c.is_alphanumeric();
    let word = &text[range.clone()];
    let start = range.start + word.len() - word.trim_start_matches(is_around).len();
    let word = word.trim_matches(is_around);
    let is_one = !word.contains('\n') && word.chars().count() <= LONGEST_WORD;
    match is_one {
        true => start..start + word.len(),
        false => range.start..range.start,
    }
}

impl Daemon {
    pub fn is_menu(&self, id: &str) -> bool {
        split(id).is_some_and(|(start, _)| self.menus.contains_key(start))
    }

    /// Show the menu of a field. `at` is where.
    pub fn open_menu(&mut self, id: &str, seat: &str, at: &[Prop]) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let range = field.editor.seat(seat).range();
        let word = field.wrong_at(range.start);
        let word = word.filter(|w| range.is_empty() || *w == range);
        let suggestions = match &word {
            Some(word) => field.spelling.suggest(&field.editor.text()[word.clone()]),
            None => Vec::new(),
        };
        let (is_secret, is_empty) = (field.is_secret(), field.editor.text().is_empty());
        let can_change = !field.has_flag("disabled");
        let can_rewrite = can_change && !field.editor.is_read_only;
        let is_guess = std::mem::take(&mut self.tools.is_guess);
        let can_paste = self.clipboards.contains_key(&(seat.to_owned(), false));
        let about = match self.dictionary.is_some() && !is_secret {
            true => looked_up(field.editor.text(), range.clone()),
            false => 0..0,
        };
        let can = Can {
            speak: !is_secret && !is_empty,
            has_selected: !range.is_empty() && !is_guess,
            dictate: !is_secret && can_rewrite,
        };
        let look_up = field.editor.text()[about.clone()].to_owned();
        let prefix = id_prefix(id);
        let popup = format!("{prefix}-menu");
        let mut props = at.to_vec();
        props.push(Prop::val("seat", seat));
        Emitter::new(&mut self.out).frame(|em| {
            em.upsert_with("popup", &popup, &props, |em| {
                if word.is_some() {
                    for (i, suggestion) in suggestions.iter().enumerate() {
                        let id = format!("{popup}-fix{i}");
                        byo_write!(em, +menu-item {id.as_str()} label={suggestion.as_str()})?;
                    }
                    let (none, learn) = (format!("{popup}-none"), format!("{popup}-learn"));
                    if suggestions.is_empty() {
                        byo_write!(em, +menu-item {none.as_str()} label="No Guesses Found" disabled)?;
                    }
                    let lines = [1, 2].map(|i| format!("{popup}-line{i}"));
                    byo_write!(em,
                        +menu-item {lines[0].as_str()} type=separator
                        +menu-item {learn.as_str()} label="Learn Spelling"
                        +menu-item {lines[1].as_str()} type=separator
                    )?;
                }
                if !look_up.is_empty() {
                    let (id, line) = (format!("{popup}-look-up"), format!("{popup}-line3"));
                    let label = format!("Look Up “{}”", byo_kit::page::cut(&look_up, SHOWN_WORD));
                    byo_write!(em,
                        +menu-item {id.as_str()} label={label.as_str()} shortcut="Control+Meta+D"
                        +menu-item {line.as_str()} type=separator
                    )?;
                }
                for (name, label, shortcut, _) in ITEMS {
                    let is_on = match name {
                        "cut" => can_change && !range.is_empty() && !is_secret,
                        "copy" => !range.is_empty() && !is_secret,
                        "paste" => can_change && can_paste,
                        _ => !is_empty,
                    };
                    let id = format!("{popup}-{name}");
                    byo_write!(em,
                        +menu-item {id.as_str()} label={label} shortcut={shortcut}
                            if !is_on { disabled }
                    )?;
                }
                if !is_secret && !is_empty {
                    writing::write_menu(em, &popup, &self.tools, can_rewrite)?;
                }
                speech::write_menu(em, &popup, &self.speech, can)
            })
        })?;
        let menu = Menu {
            field: id.to_owned(),
            seat: seat.to_owned(),
            word: word.unwrap_or_default(),
            suggestions,
            is_guess,
            looked_up: about,
        };
        self.menus.insert(prefix, menu);
        Ok(())
    }

    /// Something has happened to a menu. Returns whether it was handled.
    pub fn menu_event(&mut self, kind: &EventKind, id: &str, props: &[Prop]) -> io::Result<bool> {
        let Some((start, name)) = split(id) else {
            return Ok(false);
        };
        if kind.as_str() == "close" {
            self.menus.remove(start);
            let popup = format!("{start}-menu");
            Emitter::new(&mut self.out).frame(|em| em.destroy("popup", &popup))?;
            return Ok(true);
        }
        if kind.as_str() != "activate" {
            return Ok(false);
        }
        let Some(menu) = self.menus.get(start) else {
            return Ok(false);
        };
        let (id, seat, word) = (menu.field.clone(), menu.seat.clone(), menu.word.clone());
        if prop(props, "seat").is_some_and(|s| s != seat) || flag(props, "tap") {
            return Ok(false);
        }
        let (is_guess, about) = (menu.is_guess, menu.looked_up.clone());
        let fix = name.strip_prefix("fix").and_then(|i| i.parse().ok());
        let fix = fix.and_then(|i: usize| menu.suggestions.get(i).cloned());
        let Some(field) = self.fields.get_mut(&id) else {
            return Ok(false);
        };
        let old = field.editor.text().to_owned();
        let before = field.editor.snapshot();
        if let Some(fix) = fix {
            // Someone else may have changed the text since then.
            if old.get(word.clone()).is_none() || field.wrong_at(word.start) != Some(word.clone()) {
                return Ok(true);
            }
            field.editor.edit(&seat, word, &fix);
            field.moved(&seat);
        } else if name == "learn" {
            if let Some(word) = old.get(word).filter(|w| !w.is_empty()) {
                self.spelling.learn(word);
                let all: Vec<_> = self.spelling.learned().iter().cloned().collect();
                let value = [
                    Prop::val("value", all.join("\n")),
                    Prop::val("type", "list"),
                ];
                Emitter::new(&mut self.out).frame(|em| em.message("set", "learned", &value))?;
            }
        } else if name == "look-up" {
            return self.look_up(&id, &seat, about).map(|()| true);
        } else if let Some(tool) = name.strip_prefix("write-") {
            self.choose_tool(tool, &id, &seat, is_guess)?;
        } else if let Some((.., verb)) = ITEMS.iter().find(|(n, ..)| *n == name) {
            self.perform(*verb, &id, &seat, None)?;
        } else if !self.choose_speech(name, &id, &seat, is_guess)? {
            return Ok(false);
        }
        self.update(&id, &seat, false)?;
        self.report(&id, &seat, before, false)?;
        Ok(true)
    }

    /// `byo-dictionary` shows what a word means, next to it.
    fn look_up(&mut self, id: &str, seat: &str, about: Range<usize>) -> io::Result<()> {
        let (Some(field), Some(dictionary)) = (self.fields.get(id), &self.dictionary) else {
            return Ok(());
        };
        // Someone else may have changed the text since then.
        let word = field.editor.text().get(about.clone());
        let Some(word) = word.filter(|w| !w.is_empty() && !field.is_secret()) else {
            return Ok(());
        };
        let mut props = vec![Prop::val("text", word.to_owned()), Prop::val("seat", seat)];
        if let Some((part, index)) = field.place_of(about.start) {
            props.push(Prop::val("at", format!("{}:{part}", self.client)));
            props.push(Prop::val("index", index.to_string()));
        }
        Emitter::new(&mut self.out).frame(|em| em.message("look-up", dictionary, &props))
    }
}
