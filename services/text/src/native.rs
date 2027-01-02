//! Fields whose text is edited by whoever shows it. In a browser, that is an element of its own, with what people expect
//! there: the caret, selecting, input methods, undo, spelling and what screen readers say. If `text-edit` is in the `types`
//! of `native-widgets`, this daemon still draws all that is around the text, but not the text itself. That is a `text-edit`, which nobody claims:
//!
//! ```text
//! +text-edit app_-name-edit class="…" value=Ana revision=1 placeholder=Name focusable autofocus
//! ```
//!
//! - `!input` says what is in it now, with `value`.
//! - It has another content if `revision` has changed. `value` by itself says nothing, as it may be older than what
//!   someone has typed since.
//! - Messages for the field, such as `.focus` and `.select`, go on to it.
//!
//! Fields with `rich` text are always drawn here.
//!
//! Without that, there can still be a `text-frame` in `types`: what the platform has around its fields, as the first child of the
//! field, behind the text. All else is as in our look.

use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::choices::Kind;
use crate::field::Field;
use crate::{flag, prop};

/// The type of the element, and what it is called in `types` of `native-widgets`
pub const PART: &str = "text-edit";

/// The widget that is what a field of the platform looks like without its text
pub const FRAME: &str = "text-frame";

/// What the element was last told, or has told us
#[derive(Default)]
pub struct Shown {
    text: String,
    revision: u64,
    /// All of its other props
    props: Vec<Prop>,
}

impl Field {
    /// The part that gets the focus
    pub fn focus_part(&self) -> String {
        let name = if self.is_native() { "edit" } else { "root" };
        format!("{}-{name}", self.prefix)
    }

    /// Draw it in the other way, if it isn't drawn like that yet.
    pub fn set_native<W: Write>(&mut self, em: &mut Emitter<W>, is_native: bool) -> io::Result<()> {
        if self.native.is_some() == is_native {
            return Ok(());
        }
        let was_native = self.is_native();
        self.native = is_native.then(Shown::default);
        if was_native == self.is_native() {
            return Ok(());
        }
        let part = |name: &str| format!("{}-{name}", self.prefix);
        match (was_native, self.editor.is_multiline) {
            (true, _) => em.destroy(PART, &part("edit"))?,
            (_, true) => em.destroy("scroll-view", &part("scroll"))?,
            _ => em.destroy("view", &part("line"))?,
        }
        self.expand(em)
    }

    /// Whether what is around the text is from the platform. A document that fills a window has nothing around it.
    pub fn is_framed(&self) -> bool {
        self.has_frame && prop(&self.props, "variant") != Some("plain")
    }

    /// The classes of a field with such a frame, which has all colors and edges
    pub fn framed_class(&self, class: &str) -> String {
        let space = self.space();
        let own = match prop(&self.props, "variant") {
            _ if self.kind == Kind::Tokens => {
                "flex-row flex-wrap items-center w-full min-h-control px-1 py-0.5 gap-1".to_owned()
            }
            _ if self.editor.is_multiline => {
                "flex-col shrink-0 w-full overflow-clip flow-auto".to_owned()
            }
            Some("inline") => "flex items-center w-full h-6 px-1".to_owned(),
            Some("bubble") => format!("flex items-center w-full h-tool-field px-field {space}"),
            _ => format!("flex items-center w-full h-control px-field {space}"),
        };
        format!("relative {own} inside-fg-normal {class}")
    }

    pub fn draw_frame<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if !self.is_framed() {
            return Ok(());
        }
        let flags = [
            ("focused", !self.seats().is_empty()),
            ("invalid", self.looks_wrong()),
            ("disabled", self.is_disabled()),
            ("read-only", flag(&self.props, "read-only")),
            ("multiline", self.editor.is_multiline),
            ("search", self.is_search()),
        ];
        let mut props = vec![
            Prop::val("widget", FRAME),
            Prop::val("class", "absolute inset-0 pointer-events-none"),
        ];
        let variant = prop(&self.props, "variant");
        props.extend(variant.map(|v| Prop::val("variant", v)));
        props.extend(
            flags
                .iter()
                .filter(|(_, is)| *is)
                .map(|(name, _)| Prop::flag(*name)),
        );
        em.upsert("native", &format!("{}-frame", self.prefix), &props)
    }

    pub fn is_native(&self) -> bool {
        self.native.is_some() && !self.editor.is_rich
    }

    /// Someone has typed.
    ///
    /// Returns where the caret has to go if the text is another one than that.
    pub fn typed(&mut self, text: &str) -> Option<usize> {
        let old = self.editor.text().to_owned();
        let mut caret = None;
        let new = match &self.form {
            Some(form) if old != text => {
                // Only the element knows what was done. What is the same at both ends wasn't changed.
                let same = old.char_indices().zip(text.chars());
                let same = same.take_while(|((_, a), b)| a == b);
                let start = same.map(|((i, a), _)| i + a.len_utf8()).last().unwrap_or(0);
                let same = old[start..].chars().rev().zip(text[start..].chars().rev());
                let same = same.take_while(|(a, b)| a == b);
                let end: usize = same.map(|(a, _)| a.len_utf8()).sum();
                let inserted = &text[start..text.len() - end];
                let shaped = form.edit(&old, start..old.len() - end, inserted);
                let shaped = shaped.unwrap_or(byo_masks::Shaped {
                    caret: start,
                    text: old,
                });
                caret = Some(shaped.text[..shaped.caret].chars().count());
                shaped.text
            }
            _ => text.to_owned(),
        };
        self.editor.set_text(&new);
        if let Some(shown) = &mut self.native {
            // It may have something in it that a field can't have, such as line breaks in a single line. Then it gets the right
            // text when it is drawn.
            text.clone_into(&mut shown.text);
        }
        caret.filter(|_| self.editor.text() != text)
    }

    pub fn native_events(&self) -> &'static str {
        "pointerdown"
    }

    fn native_props(&self) -> Vec<Prop> {
        let said = |name: &str| prop(&self.props, name).unwrap_or_default().to_owned();
        let is_multiline = self.editor.is_multiline;
        let space = match (is_multiline, said("variant") == "plain") {
            (false, _) if self.is_at_end() => "text-end",
            (false, _) => "",
            (_, true) => "px-4 py-3",
            _ => "px-field py-1.5",
        };
        let look = format!(
            "w-full h-full min-w-0 {space} {} {}",
            crate::field::TEXT,
            said("text-class")
        );
        let mut props = vec![Prop::val("class", look)];
        let own = [
            ("placeholder", self.placeholder()),
            ("purpose", self.purpose().map(str::to_owned)),
        ];
        let own = own.into_iter().filter_map(|(k, v)| Some((k, v?)));
        props.extend(
            own.filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| Prop::val(k, v)),
        );
        props.extend(self.looks_wrong().then(|| Prop::flag("invalid")));
        for name in ["lang", "enter", "capitals", "font-family"] {
            let value = said(name);
            props.extend((!value.is_empty()).then(|| Prop::val(name, value)));
        }
        let label = ["aria-label", "label"].map(said).into_iter();
        let label = label.into_iter().find(|l| !l.is_empty());
        props.extend(label.map(|l| Prop::val("aria-label", l)));
        for name in ["disabled", "read-only", "multiline"] {
            props.extend(flag(&self.props, name).then(|| Prop::flag(name)));
        }
        props.extend((said("wrap") == "off").then(|| Prop::val("wrap", "off")));
        props.extend((said("spelling") == "none").then(|| Prop::val("spelling", "none")));
        if !flag(&self.props, "disabled") {
            props.push(Prop::flag("focusable"));
            props.push(Prop::val("events", "focus,blur,input,keydown"));
            props.extend(self.keys_at_start().map(|k| Prop::val("keys-at-start", k)));
        }
        props.extend(self.autofocus());
        props
    }

    /// The text, in place of the lines of others. Only what the element doesn't know is sent.
    pub fn draw_native<W: Write>(&mut self, em: &mut Emitter<W>, is_new: bool) -> io::Result<()> {
        let id = format!("{}-edit", self.prefix);
        let props = self.native_props();
        let text = self.editor.text().to_owned();
        let Some(shown) = &mut self.native else {
            return Ok(());
        };
        let is_changed = shown.text != text;
        if is_changed {
            shown.text = text;
            shown.revision += 1;
        } else if !is_new && shown.props == props {
            return Ok(());
        }
        shown.props.clone_from(&props);
        let content = [
            Prop::val("value", shown.text.as_str()),
            Prop::val("revision", shown.revision.to_string()),
        ];
        let props: Vec<Prop> = props.into_iter().chain(content).collect();
        em.upsert(PART, &id, &props)
    }
}
