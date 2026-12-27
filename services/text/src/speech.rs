//! Having the text of a field read aloud, and writing into one by speaking. `byo-speech` and `byo-dictation` do the
//! rest, if they are there, see `SPEECH.md` and `DICTATION.md`.

use std::io::{self, Write};
use std::ops::Range;

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::field::id_prefix;
use crate::{Daemon, flag, number};

/// The names of these in the standard Edit menu
const NAMES: [&str; 3] = ["speak", "stop-speaking", "dictate"];

#[derive(Default)]
pub struct Speech {
    /// The object that reads something, and whether it does that now
    reader: Option<String>,
    is_speaking: bool,
    /// The object that listens
    listener: Option<String>,
    /// What is being read
    spoken: Option<Spoken>,
}

struct Spoken {
    field: String,
    range: Range<usize>,
    text: String,
}

/// The part of the menu for it. `popup` is what its IDs start with.
pub fn write_menu<W: Write>(
    em: &mut Emitter<W>,
    popup: &str,
    speech: &Speech,
    can: Can,
) -> io::Result<()> {
    let mut items = Vec::new();
    if speech.reader.is_some() && can.speak {
        items.push(match (speech.is_speaking, can.has_selected) {
            (true, _) => ("stop-speaking", "Stop Speaking"),
            (_, true) => ("speak", "Speak Selection"),
            (_, false) => ("speak", "Speak Text"),
        });
    }
    if speech.listener.is_some() && can.dictate {
        items.push(("dictate", "Start Dictation"));
    }
    if items.is_empty() {
        return Ok(());
    }
    let line = [Prop::val("type", "separator")];
    em.upsert("menu-item", &format!("{popup}-speech-line"), &line)?;
    for (name, label) in items {
        let id = format!("{popup}-{name}");
        em.upsert("menu-item", &id, &[Prop::val("label", label)])?;
    }
    Ok(())
}

/// What is possible in a field
#[derive(Debug, Clone, Copy)]
pub struct Can {
    /// There is something that others may hear.
    pub speak: bool,
    pub has_selected: bool,
    pub dictate: bool,
}

impl Speech {
    /// Which of these are possible now, and which others there are
    pub fn standards(&self, can: Can) -> [Vec<&'static str>; 2] {
        let states = [
            (self.reader.is_some(), can.speak && !self.is_speaking),
            (self.reader.is_some(), self.is_speaking),
            (self.listener.is_some(), can.dictate),
        ];
        let all = NAMES.into_iter().zip(states);
        let all = all.filter(|(_, (is_there, _))| *is_there);
        let (on, off): (Vec<_>, Vec<_>) = all.partition(|(_, (_, is_on))| *is_on);
        [on, off].map(|part| part.into_iter().map(|(name, _)| name).collect())
    }
}

impl Daemon {
    /// They say themselves whether they are there. Only those two can make such objects.
    pub fn set_speech(&mut self, kind: &str, id: &str, props: Option<&[Prop]>) -> io::Result<()> {
        let place = props.is_some().then(|| id.to_owned());
        if kind == "dictation" {
            self.speech.listener = place;
            return Ok(());
        }
        self.speech.reader = place;
        self.speech.is_speaking = props.is_some_and(|p| flag(p, "speaking"));
        match self.speech.reader {
            Some(_) => Ok(()),
            // It won't say any more where it is.
            None => self.end_speaking(),
        }
    }

    /// Something of [`NAMES`] was chosen. `is_all` is for the whole text. Returns whether it is one of them.
    pub fn choose_speech(
        &mut self,
        name: &str,
        id: &str,
        seat: &str,
        is_all: bool,
    ) -> io::Result<bool> {
        match name {
            "speak" => self.speak(id, seat, is_all)?,
            "stop-speaking" => {
                if let Some(reader) = &self.speech.reader {
                    let props = [Prop::val("seat", seat)];
                    Emitter::new(&mut self.out).frame(|em| em.message("stop", reader, &props))?;
                }
            }
            "dictate" => {
                if let Some(listener) = &self.speech.listener {
                    let props = [Prop::val("seat", seat)];
                    Emitter::new(&mut self.out)
                        .frame(|em| em.message("start", listener, &props))?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn speak(&mut self, id: &str, seat: &str, is_all: bool) -> io::Result<()> {
        let (Some(field), Some(reader)) = (self.fields.get_mut(id), self.speech.reader.clone())
        else {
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
