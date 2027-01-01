//! What others do for someone who types: writing what they say, changing text, and pictures instead of words.

use byo_kit::{tr, tr_later};

use super::*;

const DICTATION: &str = "dictation:main";
const WRITING: &str = "assistant:writing";

/// What can be done with a text, as Writing Tools call it
pub(super) const TOOLS: [(&str, &str); 5] = [
    // Translators: The verb: has mistakes in a text corrected
    ("proofread", tr_later!("Proofread")),
    ("rewrite", tr_later!("Rewrite")),
    ("shorten", tr_later!("Make Concise")),
    ("friendly", tr_later!("Make Friendly")),
    ("professional", tr_later!("Make Professional")),
];

/// A text that someone wants to have changed
#[derive(Debug, Clone)]
pub(super) struct Change {
    action: &'static str,
    /// The last request
    seq: u64,
    target: String,
    seat: String,
    step: Step,
}

#[derive(Debug, Clone)]
enum Step {
    /// What the text is
    Asking,
    /// It is being changed.
    Waiting { text: String, is_selected: bool },
    /// Whether it is still the same
    Checking {
        text: String,
        is_selected: bool,
        new: String,
    },
}

/// The selected text, or all of it
fn text_of(props: &[Prop]) -> (String, bool) {
    let of = |name| get(props, name).unwrap_or_default();
    match of("selected") {
        "" => (format!("{}{}", of("before"), of("after")), false),
        selected => (selected.to_owned(), true),
    }
}

impl Service {
    pub(super) fn dictate(&mut self) {
        let seat = self.field_seat();
        self.finish_composing();
        let kind = if self.is_dictating { "stop" } else { "start" };
        let props = [val("seat", seat)];
        self.out.batch(|em| em.message(kind, DICTATION, &props));
    }

    /// Have the text of the field changed.
    pub(super) fn change_text(&mut self, action: &'static str) {
        self.finish_composing();
        let Some(field) = self.field().filter(|f| !f.is_secret()) else {
            return;
        };
        let (target, seat) = (field.target.clone(), field.seat.clone());
        self.change = Some(Change {
            action,
            seq: 0,
            target,
            seat,
            step: Step::Asking,
        });
        self.ask_for_change();
    }

    fn ask_for_change(&mut self) {
        self.seq += 1;
        let Some(change) = &mut self.change else {
            return;
        };
        change.seq = self.seq;
        let props = [val("seat", &*change.seat)];
        self.out
            .batch(|em| em.request("text-context", change.seq, &change.target, &props));
    }

    /// Returns whether the answer was about this.
    pub(super) fn hear_change(&mut self, kind: &str, seq: u64, props: &[Prop]) -> bool {
        let Some(mut change) = self.change.take_if(|c| c.seq == seq) else {
            return false;
        };
        if has(props, "error") {
            return true;
        }
        match (change.step.clone(), kind) {
            (Step::Asking, "text-context") => {
                let (text, is_selected) = text_of(props);
                self.seq += 1;
                change.seq = self.seq;
                let mut request = vec![
                    val("action", change.action),
                    val("text", &*text),
                    val("seat", &*change.seat),
                    flag("can-replace"),
                ];
                if let Some(caret) = get(props, "caret") {
                    request.push(val("at", caret));
                    request.extend(get(props, "caret-index").map(|i| val("index", i)));
                }
                self.out
                    .batch(|em| em.request("write", change.seq, WRITING, &request));
                change.step = Step::Waiting { text, is_selected };
                self.change = Some(change);
            }
            (Step::Waiting { text, is_selected }, "write") => {
                // Someone can have typed something meanwhile.
                change.step = Step::Checking {
                    text,
                    is_selected,
                    new: get(props, "text").unwrap_or_default().to_owned(),
                };
                self.change = Some(change);
                self.ask_for_change();
            }
            (
                Step::Checking {
                    text,
                    is_selected,
                    new,
                },
                "text-context",
            ) if text_of(props) == (text.clone(), is_selected) => {
                let seat = val("seat", &*change.seat);
                let target = &change.target;
                self.out.batch(|em| {
                    if !is_selected {
                        em.message("select", target, &[val("by", "all"), seat.clone()])?;
                    }
                    em.message("text", target, &[val("text", &*new), seat])
                });
                self.look_later();
            }
            _ => {}
        }
        true
    }

    /// Put an image where someone writes. Apps that take images when something is pasted get it like that.
    pub(super) fn stick(&mut self, id: &str) {
        let index = id.strip_prefix("sticker-").and_then(|i| i.parse().ok());
        let path = index.and_then(|i: usize| self.stickers.get(i)).cloned();
        let (Some(path), Some(field)) = (path, self.field()) else {
            return;
        };
        let (target, seat) = (field.target.clone(), val("seat", &*field.seat));
        let clip = [
            seat.clone(),
            val("types", stickers::type_of(&path)),
            val("name", tr!("Sticker")),
            flag("sticker"),
        ];
        self.stuck = Some(path);
        self.out.batch(|em| {
            em.upsert("clipboard", STICKER, &clip)?;
            em.message("paste", &target, &[seat])
        });
    }

    /// Something that someone feels or hears when a key is pressed
    pub(super) fn feel(&mut self) {
        if !self.options.vibrates && !self.options.clicks {
            return;
        }
        let Some(who) = &self.feedback else {
            return;
        };
        let mut props = Vec::new();
        flag_if(&mut props, "haptics", self.options.vibrates);
        flag_if(&mut props, "sound", self.options.clicks);
        self.out.batch(|em| em.message("tap", who, &props));
    }
}
