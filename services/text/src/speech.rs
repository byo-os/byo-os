//! Having the text of a field read aloud, and writing into one by speaking. `byo-speech` and `byo-dictation` do the
//! rest, if they are there, see `SPEECH.md` and `DICTATION.md`.

use std::io;
use std::ops::Range;

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::field::id_prefix;
use crate::{Daemon, number};

#[derive(Default)]
pub struct Speech {
    /// What is being read
    spoken: Option<Spoken>,
}

struct Spoken {
    field: String,
    range: Range<usize>,
    text: String,
}

impl Daemon {
    /// Something about speech was chosen. `is_all` is for the whole text. Returns whether it is one of them.
    pub fn choose_speech(
        &mut self,
        name: &str,
        id: &str,
        seat: &str,
        is_all: bool,
    ) -> io::Result<bool> {
        if name == "speak" {
            return self.speak(id, seat, is_all).map(|()| true);
        }
        if let Some((message, place)) = self.helpers.message(name) {
            let props = [Prop::val("seat", seat)];
            Emitter::new(&mut self.out).frame(|em| em.message(message, &place, &props))?;
            return Ok(true);
        }
        Ok(matches!(name, "stop-speaking" | "dictate"))
    }

    fn speak(&mut self, id: &str, seat: &str, is_all: bool) -> io::Result<()> {
        let reader = self.helpers.reader().map(str::to_owned);
        let (Some(field), Some(reader)) = (self.fields.get_mut(id), reader) else {
            return Ok(());
        };
        // It isn't for everyone in the room.
        if field.is_secret() {
            return Ok(());
        }
        let text = field.editor.text().to_owned();
        let range = field.editor.seat(seat).range();
        let range = match is_all || range.is_empty() {
            true => 0..text.len(),
            false => range,
        };
        let text = text[range.clone()].to_owned();
        let target = format!("{}:{}-root", self.client, id_prefix(id));
        let props = [
            Prop::val("text", text.clone()),
            Prop::val("for", target),
            Prop::val("seat", seat),
        ];
        self.end_speaking()?;
        self.speech.spoken = Some(Spoken {
            field: id.to_owned(),
            range,
            text,
        });
        Emitter::new(&mut self.out).frame(|em| em.message("speak", &reader, &props))
    }

    /// Mark the word that is heard now.
    pub fn show_spoken(&mut self, id: &str, props: &[Prop]) -> io::Result<()> {
        let Some(spoken) = self.speech.spoken.as_ref().filter(|s| s.field == id) else {
            return Ok(());
        };
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        // Someone may have changed the text since then.
        let is_there = field.editor.text().get(spoken.range.clone()) == Some(&*spoken.text);
        let byte = |index: usize| {
            let mut all = spoken.text.char_indices().map(|(i, _)| i);
            spoken.range.start + all.nth(index).unwrap_or(spoken.text.len())
        };
        let word = match (number(props, "from"), number(props, "to")) {
            (Some(from), Some(to)) if is_there && from < to => Some(byte(from)..byte(to)),
            _ => None,
        };
        if field.spoken == word {
            return Ok(());
        }
        field.spoken = word;
        Emitter::new(&mut self.out).frame(|em| field.update(em))
    }

    pub fn end_speaking(&mut self) -> io::Result<()> {
        let Some(spoken) = self.speech.spoken.take() else {
            return Ok(());
        };
        let field = self.fields.get_mut(&spoken.field);
        match field.filter(|f| f.spoken.is_some()) {
            Some(field) => {
                field.spoken = None;
                Emitter::new(&mut self.out).frame(|em| field.update(em))
            }
            None => Ok(()),
        }
    }
}
