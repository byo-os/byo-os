//! Writing tools for the text in a field: what is in its menu, and what happens with the answers. `byo-assistant`
//! does the rest, see `ASSISTANT.md`.

use byo_kit::tr;
use std::collections::HashMap;
use std::io;
use std::ops::Range;

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::text_tools;

use crate::{Daemon, prop};

/// The alert that says why something didn't work
const PROBLEM: &str = "writing-problem";

#[derive(Default)]
pub struct Tools {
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

impl Daemon {
    /// Something in that part of the menu was chosen. `is_all` is for the whole text.
    pub fn choose_tool(
        &mut self,
        name: &str,
        id: &str,
        seat: &str,
        is_all: bool,
    ) -> io::Result<()> {
        let field = self.fields.get_mut(id);
        let Some(field) = field.filter(|_| self.helpers.writer().is_some()) else {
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
        if let Some((app, props)) = self.helpers.in_app(name, &text, seat) {
            // Nobody has to wait for the answer.
            let seq = self.next_hit;
            self.next_hit += 1;
            return Emitter::new(&mut self.out).frame(|em| em.request("share", seq, app, &props));
        }
        let can_change = !field.editor.is_read_only && !field.has_flag("disabled");
        let Some((place, mut props)) = self.helpers.write(name, &text, seat) else {
            return Ok(());
        };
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
        if let Some(error) = prop(props, "error") {
            return match text_tools::problem(error) {
                Some((title, text)) => self.say_problem(&wanted.seat, title, text, None),
                None => Ok(()),
            };
        }
        let new = prop(props, "text").unwrap_or_default();
        let (id, seat) = (&wanted.field, &wanted.seat);
        let field = self.fields.get_mut(id);
        let field = field.filter(|f| !f.editor.is_read_only && !f.has_flag("disabled"));
        let place = field.and_then(|field| Some((find(field.editor.text(), &wanted)?, field)));
        let Some((range, field)) = place else {
            let (title, text) = text_tools::changed();
            return self.say_problem(seat, title, text, Some(new));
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
            let (copy, cancel) = (tr!("Copy New Text"), tr!("Cancel"));
            props.push(Prop::val(
                "buttons",
                format!("copy={copy}\ncancel={cancel}"),
            ));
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
        let Some(place) = self.helpers.writer() else {
            return Ok(());
        };
        for seat in seats {
            let props = [Prop::val("seat", seat)];
            Emitter::new(&mut self.out).frame(|em| em.message("stop", place, &props))?;
        }
        Ok(())
    }
}
