//! What helps with text in fields and websites: Writing Tools, dictionaries, reading aloud and dictation. Each is an
//! object of the service that does it. What there is of these, their part of a menu, and what they are asked are the same
//! everywhere.
//!
//! See `ASSISTANT.md`, `DICTIONARY.md`, `SPEECH.md` and `DICTATION.md`.

use std::collections::HashMap;
use std::io::{self, Write};
use std::ops::Range;

use byo::Prop;
use byo::emitter::Emitter;

use crate::out::{flag, val};
use crate::page::{Page, cut};
use crate::props::{get, has};
use crate::{tr, tr_later, trc};

/// The objects to observe. Only these services can make them.
pub const OBSERVED: [&str; 4] = ["writing-tools", "dictionary", "speech", "dictation"];

/// Names and labels of what is only for text that can be changed
const CHANGES: [(&str, &str); 5] = [
    // Translators: The verb: has mistakes in a text corrected
    ("proofread", tr_later!("Proofread")),
    ("rewrite", tr_later!("Rewrite")),
    ("shorten", tr_later!("Make Concise")),
    ("friendly", tr_later!("Make Friendly")),
    ("professional", tr_later!("Make Professional")),
];

/// The names of what is about speech in the standard Edit menu
const SPEECH: [&str; 3] = ["speak", "stop-speaking", "dictate"];

/// The app for translations, and the item that opens a text in it, without `write-`
const TRANSLATE_APP: &str = "apps:byo-translate";
const IN_APP: &str = "in-app";

/// More than this isn't something to look up.
const LONGEST_WORD: usize = 80;
/// How much of a text is in the menu
const SHOWN_WORD: usize = 24;

/// The title and the text of the alert if the text isn't what it was any more
pub fn changed() -> (&'static str, &'static str) {
    (
        tr!("The text has changed"),
        tr!("The original text has changed since, so it wasn’t replaced."),
    )
}

/// The same for an `error` in the answer to `?write`, unless nobody has to be told
pub fn problem(error: &str) -> Option<(&'static str, &'static str)> {
    match error {
        "cancelled" | "empty" => None,
        "too-long" => Some((
            tr!("The text is too long"),
            tr!("Select a shorter part of it."),
        )),
        _ => Some((
            tr!("Writing Tools aren’t available"),
            tr!("Check the Writing Tools settings."),
        )),
    }
}

/// What “Look Up” is for: the words that are selected, or else the one at the caret
pub fn words_at(text: &str, range: Range<usize>) -> Range<usize> {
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

/// Something in a menu. The ID is made from its name by whoever draws it.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Line(&'static str),
    One {
        name: String,
        label: String,
        keys: &'static str,
        is_off: bool,
    },
    Menu {
        name: &'static str,
        label: &'static str,
        items: Vec<Item>,
    },
}

impl Item {
    pub fn new(name: impl Into<String>, label: impl Into<String>) -> Self {
        Self::One {
            name: name.into(),
            label: label.into(),
            keys: "",
            is_off: false,
        }
    }

    /// One that is only there to say something
    pub fn off(name: &str, label: &str) -> Self {
        Self::One {
            name: name.into(),
            label: label.into(),
            keys: "",
            is_off: true,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Line(name) | Self::Menu { name, .. } => name,
            Self::One { name, .. } => name,
        }
    }

    fn props(&self) -> Vec<Prop> {
        match self {
            Self::Line(_) => vec![val("type", "separator")],
            Self::Menu { label, .. } => vec![val("label", *label)],
            Self::One {
                label,
                keys,
                is_off,
                ..
            } => {
                let mut props = vec![val("label", label.as_str())];
                props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                props.extend(is_off.then(|| flag("disabled")));
                props
            }
        }
    }
}

/// Write items into a menu. `id` makes IDs from their names.
pub fn write<W: Write>(
    em: &mut Emitter<W>,
    items: &[Item],
    id: &dyn Fn(&str) -> String,
) -> io::Result<()> {
    for item in items {
        let (id_of, props) = (id(item.name()), item.props());
        match item {
            Item::Menu { items, .. } => {
                em.upsert_with("menu-item", &id_of, &props, |em| write(em, items, id))?;
            }
            _ => em.upsert("menu-item", &id_of, &props)?,
        }
    }
    Ok(())
}

/// The same for a [`Page`]
pub fn draw<I>(page: &mut Page<I>, items: &[Item], id: &dyn Fn(&str) -> String) {
    for item in items {
        let (id_of, props) = (id(item.name()), item.props());
        match item {
            Item::Menu { items, .. } => {
                page.put_with("menu-item", &id_of, &props, |page| draw(page, items, id));
            }
            _ => page.put("menu-item", &id_of, &props),
        }
    }
}

/// What is possible with a text
#[derive(Debug, Clone, Copy, Default)]
pub struct Can {
    /// There is something that others may hear.
    pub speak: bool,
    pub has_selected: bool,
    pub dictate: bool,
}

/// What there is
#[derive(Debug, Default)]
pub struct TextTools {
    /// The ID and props, by the type
    objects: HashMap<String, (String, Vec<Prop>)>,
}

impl TextTools {
    /// Something about one of the [`OBSERVED`] objects. `is_new` is for `+`, instead of `@`. Returns whether it is one.
    pub fn learn(&mut self, kind: &str, id: &str, props: &[Prop], is_new: bool) -> bool {
        if !OBSERVED.contains(&kind) {
            return false;
        }
        let known = self.objects.entry(kind.to_owned()).or_default();
        if is_new || known.0 != id {
            *known = (id.to_owned(), Vec::new());
        }
        for prop in props {
            known.1.retain(|p| p.key() != prop.key());
            if !matches!(prop, Prop::Remove { .. }) {
                known.1.push(prop.clone());
            }
        }
        true
    }

    /// One of them is gone. Returns whether it was one.
    pub fn forget(&mut self, kind: &str, id: &str) -> bool {
        if self.objects.get(kind).is_some_and(|(of, _)| of == id) {
            self.objects.remove(kind);
        }
        OBSERVED.contains(&kind)
    }

    fn place(&self, kind: &str) -> Option<&str> {
        self.objects.get(kind).map(|(id, _)| id.as_str())
    }

    fn props(&self, kind: &str) -> &[Prop] {
        self.objects
            .get(kind)
            .map_or(&[][..], |(_, props)| props.as_slice())
    }

    /// What rewrites texts, if someone has chosen who does it
    pub fn writer(&self) -> Option<&str> {
        let is_there = has(self.props("writing-tools"), "available");
        self.place("writing-tools").filter(|_| is_there)
    }

    /// What else it says about itself, such as `who` gets the texts
    pub fn about_writer(&self) -> &[Prop] {
        self.props("writing-tools")
    }

    pub fn dictionary(&self) -> Option<&str> {
        self.place("dictionary")
    }

    /// What reads texts aloud
    pub fn reader(&self) -> Option<&str> {
        self.place("speech")
    }

    /// What writes down what someone says
    pub fn listener(&self) -> Option<&str> {
        self.place("dictation")
    }

    pub fn is_speaking(&self) -> bool {
        let props = self.props("speech");
        has(props, "speaking") && get(props, "speaking") != Some("false")
    }

    /// The languages that texts can be translated to
    fn languages(&self) -> impl Iterator<Item = &str> {
        let all = get(self.props("writing-tools"), "languages");
        all.unwrap_or_default().lines()
    }

    // -- Menus ------------------------------------------------------------------------

    /// “Look Up”, if there is something to look up
    pub fn look_up(&self, words: &str) -> Option<Item> {
        let is_there = self.dictionary().is_some() && !words.trim().is_empty();
        // As much of it as fits
        let text = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let text = cut(&text, SHOWN_WORD);
        is_there.then(|| Item::One {
            name: "look-up".into(),
            label: tr!("Look Up “{text}”", text),
            keys: "Control+Meta+D",
            is_off: false,
        })
    }

    /// The submenu, with a line before it. The names in it are for [`write`](Self::write).
    pub fn writing(&self, can_change: bool) -> Vec<Item> {
        if self.writer().is_none() {
            return Vec::new();
        }
        let mut items = Vec::new();
        if can_change {
            let changes = CHANGES.iter();
            items.extend(changes.map(|(name, label)| Item::new(format!("write-{name}"), *label)));
            items.push(Item::new("write-change", tr!("Describe Your Change…")));
            items.push(Item::Line("write-line2"));
        }
        items.push(Item::new("write-summarize", tr!("Summarize")));
        let languages = self.languages().enumerate();
        let mut languages: Vec<_> = languages
            .map(|(i, language)| Item::new(format!("write-to{i}"), language))
            .collect();
        if !languages.is_empty() {
            languages.push(Item::Line("write-line3"));
        }
        languages.push(Item::new(
            format!("write-{IN_APP}"),
            tr!("Open in Translate"),
        ));
        items.push(Item::Menu {
            name: "languages",
            // Translators: A submenu with languages, which translates the text
            label: trc!("button", "Translate"),
            items: languages,
        });
        let menu = Item::Menu {
            name: "writing",
            label: tr!("Writing Tools"),
            items,
        };
        vec![Item::Line("write-line"), menu]
    }

    /// What is about speech, with a line before it
    pub fn speech(&self, can: Can) -> Vec<Item> {
        let mut items = Vec::new();
        if self.reader().is_some() && can.speak {
            items.push(match (self.is_speaking(), can.has_selected) {
                (true, _) => Item::new("stop-speaking", tr!("Stop Speaking")),
                (_, true) => Item::new("speak", tr!("Speak Selection")),
                (_, false) => Item::new("speak", tr!("Speak Text")),
            });
        }
        if self.listener().is_some() && can.dictate {
            items.push(Item::new("dictate", tr!("Start Dictation")));
        }
        if !items.is_empty() {
            items.insert(0, Item::Line("speech-line"));
        }
        items
    }

    /// Which names about speech in the standard Edit menu are possible now, and which others there are, for `app-actions`
    pub fn standards(&self, can: Can) -> [Vec<&'static str>; 2] {
        let is_speaking = self.is_speaking();
        let states = [
            (self.reader().is_some(), can.speak && !is_speaking),
            (self.reader().is_some(), is_speaking),
            (self.listener().is_some(), can.dictate),
        ];
        let all = SPEECH.into_iter().zip(states);
        let all = all.filter(|(_, (is_there, _))| *is_there);
        let (on, off): (Vec<_>, Vec<_>) = all.partition(|(_, (_, is_on))| *is_on);
        [on, off].map(|part| part.into_iter().map(|(name, _)| name).collect())
    }

    // -- What they are asked ----------------------------------------------------------------

    /// Whom to send `?write` to, and the start of its props, for an item of the submenu. `name` is without `write-`.
    pub fn write(&self, name: &str, text: &str, seat: &str) -> Option<(String, Vec<Prop>)> {
        let place = self.writer()?;
        let number = name.strip_prefix("to").and_then(|i| i.parse().ok());
        let language = number.and_then(|i| self.languages().nth(i));
        let is_known =
            matches!(name, "change" | "summarize") || CHANGES.iter().any(|(n, _)| *n == name);
        let action = match language {
            Some(_) => "translate",
            None if is_known => name,
            None => return None,
        };
        let mut props = vec![val("action", action), val("text", text), val("seat", seat)];
        props.extend(language.map(|l| val("language", l)));
        Some((place.to_owned(), props))
    }

    /// Whom to send `?share` to, and its props, if that is the item to see the text in the app for translations. `name` is
    /// without `write-`, too.
    pub fn in_app(&self, name: &str, text: &str, seat: &str) -> Option<(&'static str, Vec<Prop>)> {
        let is_wanted = name == IN_APP && self.writer().is_some();
        is_wanted.then(|| (TRANSLATE_APP, vec![val("text", text), val("seat", seat)]))
    }

    /// The message for `stop-speaking` or `dictate`, and whom it is for. All that it needs is a `seat`.
    pub fn message(&self, name: &str) -> Option<(&'static str, String)> {
        let (message, place) = match name {
            "stop-speaking" => ("stop", self.reader()),
            "dictate" => ("start", self.listener()),
            _ => return None,
        };
        Some((message, place?.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(items: &[Item]) -> String {
        let mut page = Page::new(());
        draw(&mut page, items, &|name| format!("m-{name}"));
        let mut other = Vec::new();
        write(&mut Emitter::new(&mut other), items, &|name| {
            format!("m-{name}")
        })
        .unwrap();
        assert_eq!(page.commands, other);
        String::from_utf8(other).unwrap()
    }

    #[test]
    fn only_what_there_is() {
        let mut tools = TextTools::default();
        let can = Can {
            speak: true,
            has_selected: true,
            dictate: true,
        };
        assert!(tools.look_up("dog").is_none());
        assert!(tools.writing(true).is_empty() && tools.speech(can).is_empty());
        assert!(!tools.learn("view", "a:v", &[], true));
        // It is there, but nobody has chosen who does it.
        assert!(tools.learn("writing-tools", "a:w", &[val("languages", "German")], true));
        assert!(tools.writing(true).is_empty());
        tools.learn("writing-tools", "a:w", &[flag("available")], false);
        let out = shown(&tools.writing(true));
        assert!(
            out.contains("+menu-item m-writing label=\"Writing Tools\" {"),
            "{out}"
        );
        assert!(
            out.contains("m-write-proofread") && out.contains("m-write-to0 label=German"),
            "{out}"
        );
        assert!(
            out.contains("m-write-in-app label=\"Open in Translate\""),
            "{out}"
        );
        let out = shown(&tools.writing(false));
        assert!(
            out.contains("Summarize") && !out.contains("Rewrite"),
            "{out}"
        );
        tools.learn("dictionary", "d:all", &[], true);
        let look_up = tools.look_up("a\n very long text about dogs").unwrap();
        let out = shown(&[look_up]);
        assert!(
            out.contains("label=\"Look Up “a very long text about…”\""),
            "{out}"
        );
        assert!(tools.forget("dictionary", "d:all") && tools.look_up("dog").is_none());
    }

    #[test]
    fn what_is_asked() {
        let mut tools = TextTools::default();
        let props = [flag("available"), val("languages", "German\nFrench")];
        assert_eq!(tools.write("rewrite", "a", "c:s"), None);
        tools.learn("writing-tools", "a:w", &props, true);
        let (place, props) = tools.write("to1", "a", "c:s").unwrap();
        assert_eq!(place, "a:w");
        assert_eq!(get(&props, "action"), Some("translate"));
        assert_eq!(get(&props, "language"), Some("French"));
        assert_eq!(tools.write("to2", "a", "c:s"), None);
        assert_eq!(tools.write("in-app", "a", "c:s"), None);
        let (place, props) = tools.in_app("in-app", "a", "c:s").unwrap();
        assert_eq!((place, get(&props, "text")), (TRANSLATE_APP, Some("a")));
        assert_eq!(tools.in_app("to1", "a", "c:s"), None);
        assert_eq!(tools.write("x", "a", "c:s"), None);

        tools.learn("speech", "s:main", &[], true);
        let can = Can {
            speak: true,
            ..Can::default()
        };
        assert_eq!(tools.standards(can), [vec!["speak"], vec!["stop-speaking"]]);
        tools.learn("speech", "s:main", &[flag("speaking")], false);
        assert_eq!(tools.standards(can), [vec!["stop-speaking"], vec!["speak"]]);
        assert_eq!(
            tools.message("stop-speaking"),
            Some(("stop", "s:main".into()))
        );
        assert_eq!(tools.message("dictate"), None);
        tools.learn("speech", "s:main", &[Prop::remove("speaking")], false);
        assert!(!tools.is_speaking());
    }

    #[test]
    fn words() {
        let text = "The dog, barks";
        let at = |range: Range<usize>| &text[words_at(text, range)];
        assert_eq!(at(5..5), "dog");
        assert_eq!(at(3..14), "dog, barks");
        assert_eq!(at(8..8), "");
        assert_eq!(problem("cancelled"), None);
        assert!(problem("off").is_some());
    }
}
