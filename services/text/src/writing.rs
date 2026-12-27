//! Writing tools for the text in a field: what is in its menu, and what happens with the answers. `byo-assistant`
//! does the rest, see `ASSISTANT.md`.

use std::collections::HashMap;
use std::io::{self, Write};
use std::ops::Range;

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::{Daemon, prop};

/// Names and labels. The first ones are only for what can be changed.
const CHANGES: [(&str, &str); 5] = [
    ("proofread", "Proofread"),
    ("rewrite", "Rewrite"),
    ("shorten", "Make Concise"),
    ("friendly", "Make Friendly"),
    ("professional", "Make Professional"),
];

/// The alert that says why something didn't work
const PROBLEM: &str = "writing-problem";

#[derive(Default)]
pub struct Tools {
    /// The object that takes requests, if someone has chosen who does it
    place: Option<String>,
    languages: Vec<String>,
    /// What was asked for, by the numbers of the requests
    waiting: HashMap<u64, Wanted>,
    /// Someone has only clicked into the text, and that has selected a word.
    pub is_guess: bool,
    /// A seat, and an answer that it could still copy
    left: Option<(String, String)>,
}

/// A text that someone else works on
struct Wanted {
    field: String,
    seat: String,
    range: Range<usize>,
    text: String,
}

/// Where the text is now, if it is still there, and only once
fn find(text: &str, wanted: &Wanted) -> Option<Range<usize>> {
    if text.get(wanted.range.clone()) == Some(&*wanted.text) {
        return Some(wanted.range.clone());
    }
    let mut all = text.match_indices(&*wanted.text);
    let (at, _) = all.next().filter(|_| !wanted.text.is_empty())?;
    all.next().is_none().then(|| at..at + wanted.text.len())
}

/// The part of the menu for it. `popup` is what its IDs start with.
pub fn write_menu<W: Write>(
    em: &mut Emitter<W>,
    popup: &str,
    tools: &Tools,
    can_change: bool,
) -> io::Result<()> {
    if tools.place.is_none() {
        return Ok(());
    }
    let item = |em: &mut Emitter<W>, name: &str, label: &str| {
        em.upsert(
            "menu-item",
            &format!("{popup}-write-{name}"),
            &[Prop::val("label", label)],
        )
    };
    let line = |em: &mut Emitter<W>, name: &str| {
        let line = [Prop::val("type", "separator")];
        em.upsert("menu-item", &format!("{popup}-write-{name}"), &line)
    };
    line(em, "line")?;
    let label = [Prop::val("label", "Writing Tools")];
    em.upsert_with("menu-item", &format!("{popup}-writing"), &label, |em| {
        if can_change {
            for (name, label) in CHANGES {
                item(em, name, label)?;
            }
            item(em, "change", "Describe Your Change…")?;
            line(em, "line2")?;
        }
        item(em, "summarize", "Summarize")?;
        if tools.languages.is_empty() {
            return Ok(());
        }
        let label = [Prop::val("label", "Translate")];
        em.upsert_with("menu-item", &format!("{popup}-languages"), &label, |em| {
            for (i, language) in tools.languages.iter().enumerate() {
                item(em, &format!("to{i}"), language)?;
            }
            Ok(())
        })
    })
}

impl Daemon {
    /// Whether there are writing tools, which they say themselves. Only `byo-assistant` can make that object.
    pub fn set_tools(&mut self, id: &str, props: &[Prop]) {
        let is_there = props.iter().any(|p| p.key() == "available");
        self.tools.place = is_there.then(|| id.to_owned());
        let languages = prop(props, "languages").unwrap_or_default().lines();
        self.tools.languages = languages.map(str::to_owned).collect();
    }

    /// Something in that part of the menu was chosen. `is_all` is for the whole text.
    pub fn choose_tool(
        &mut self,
        name: &str,
        id: &str,
        seat: &str,
        is_all: bool,
    ) -> io::Result<()> {
        let language = name
            .strip_prefix("to")
            .and_then(|i| i.parse::<usize>().ok());
        let language = language.and_then(|i| self.tools.languages.get(i).cloned());
        let action = if language.is_some() {
            "translate"
        } else {
            name
        };
        let (Some(field), Some(place)) = (self.fields.get_mut(id), self.tools.place.clone()) else {
            return Ok(());
        };
        // What is in there is nobody else's business.
        if field.is_secret() {
            return Ok(());
        }
        if is_all || field.editor.seat(seat).range().is_empty() {
            // So that everyone sees what it is about
            field.editor.select_all(seat);
        }
        let range = field.editor.seat(seat).range();
        let text = field.editor.text()[range.clone()].to_owned();
        if text.trim().is_empty() {
            return Ok(());
        }
        let can_change = !field.editor.is_read_only && !field.has_flag("disabled");
        let mut props = vec![
            Prop::val("action", action),
            Prop::val("text", text.clone()),
            Prop::val("seat", seat),
        ];
        props.extend(language.map(|l| Prop::val("language", l)));
        if can_change {
            props.push(Prop::flag("can-replace"));
        }
        if can_change && field.editor.is_multiline {
            props.push(Prop::flag("can-insert"));
        }
        if let Some((part, index)) = field.place_of(range.end) {
            props.push(Prop::val("at", format!("{}:{part}", self.client)));
            props.push(Prop::val("index", index.to_string()));
        }
        let seq = self.next_hit;
        self.next_hit += 1;
        let wanted = Wanted {
            field: id.to_owned(),
            seat: seat.to_owned(),
            range,
            text,
        };
        self.tools.waiting.insert(seq, wanted);
        Emitter::new(&mut self.out).frame(|em| em.request("write", seq, &place, &props))
    }

    /// Someone has accepted an answer, or there is none.
    pub fn take_answer(&mut self, seq: u64, props: &[Prop]) -> io::Result<()> {
        let Some(wanted) = self.tools.waiting.remove(&seq) else {
            return Ok(());
        };
        match prop(props, "error") {
            None => {}
            Some("cancelled" | "empty") => return Ok(()),
            Some("too-long") => {
                let text = "Select a shorter part of it.";
                return self.say_problem(&wanted.seat, "The text is too long", text, None);
            }
            Some(_) => {
                let text = "Check the Writing Tools settings.";
                return self.say_problem(
                    &wanted.seat,
                    "Writing Tools aren’t available",
                    text,
                    None,
                );
            }
        }
        let new = prop(props, "text").unwrap_or_default();
        let (id, seat) = (&wanted.field, &wanted.seat);
        let field = self.fields.get_mut(id);
        let field = field.filter(|f| !f.editor.is_read_only && !f.has_flag("disabled"));
        let place = field.and_then(|field| Some((find(field.editor.text(), &wanted)?, field)));
        let Some((range, field)) = place else {
            let text = "The original text has changed since, so it wasn’t replaced.";
            return self.say_problem(seat, "The text has changed", text, Some(new));
        };
        let old = field.editor.snapshot();
        match prop(props, "how") {
            Some("insert") => field.editor.insert_below(seat, range, new),
            _ => field.editor.rewrite(seat, range, new),
        }
        field.moved(seat);
        self.update(id, seat, false)?;
        self.report(id, seat, old, false)
    }

    /// `left` is an answer that would be lost otherwise.
    fn say_problem(
        &mut self,
        seat: &str,
        title: &str,
        text: &str,
        left: Option<&str>,
    ) -> io::Result<()> {
        let mut props = vec![
            Prop::val("title", title),
            Prop::val("text", text),
            Prop::val("seat", seat),
        ];
        if left.is_some() {
            props.push(Prop::val("buttons", "copy=Copy New Text\ncancel=Cancel"));
        }
        self.tools.left = left.map(|text| (seat.to_owned(), text.to_owned()));
        Emitter::new(&mut self.out).frame(|em| em.upsert("alert", PROBLEM, &props))
    }

    /// Whether an event is about the alert
    pub fn is_problem(id: &str) -> bool {
        id.rsplit(':').next() == Some(PROBLEM)
    }

    pub fn close_problem(&mut self, props: &[Prop]) -> io::Result<()> {
        Emitter::new(&mut self.out).frame(|em| em.destroy("alert", PROBLEM))?;
        match self.tools.left.take() {
            Some((seat, text)) if prop(props, "button") == Some("copy") => {
                self.copy(&seat, text, None)
            }
            _ => Ok(()),
        }
    }

    /// A field is gone, so nobody needs that any more.
    pub fn stop_tools(&mut self, id: &str) -> io::Result<()> {
        let gone = self.tools.waiting.extract_if(|_, w| w.field == id);
        let seats: Vec<_> = gone.map(|(_, w)| w.seat).collect();
        let Some(place) = &self.tools.place else {
            return Ok(());
        };
        for seat in seats {
            let props = [Prop::val("seat", seat)];
            Emitter::new(&mut self.out).frame(|em| em.message("stop", place, &props))?;
        }
        Ok(())
    }
}
