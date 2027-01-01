//! Asking something with an `alert` of the controls daemon, see `services/controls/ALERTS.md`.
//!
//! ```ignore
//! Alert::new("Delete “Plan”?").text("This can’t be undone.").danger("delete", "Delete").cancel()
//!     .parent("w").put("ask", &mut page);
//! ```
//!
//! What was chosen comes as `!press`, with what is in [`Answer`]. The alert goes when the app destroys it.

use byo::Prop;

use crate::out::{flag, val};
use crate::page::Page;
use crate::plain::marked;
use crate::props::{get, has};
use crate::tr;

#[must_use]
pub struct Alert {
    props: Vec<Prop>,
    buttons: Vec<String>,
    dangers: Vec<String>,
    number: String,
}

/// What numbers look like that people compare with those on another device, or type there
pub const NUMBER: &str = "w-full py-2 text-[40px] font-semibold text-fg text-center";

impl Alert {
    pub fn new(title: &str) -> Self {
        Self {
            props: vec![val("title", clean(title, false))],
            buttons: Vec::new(),
            dangers: Vec::new(),
            number: String::new(),
        }
    }

    /// What it means, in a sentence or two
    pub fn text(self, text: &str) -> Self {
        match text {
            "" => self,
            text => self.with("text", &clean(text, true)),
        }
    }

    /// A number that people compare with that on another device, which is shown large below the text
    pub fn number(mut self, number: &str) -> Self {
        self.number = clean(number, false);
        self
    }

    /// The order doesn't matter, as they are always placed in the same way. Without any, there is “OK”.
    pub fn button(mut self, name: &str, label: &str) -> Self {
        self.buttons.push(format!("{name}={}", clean(label, false)));
        self
    }

    /// One that can't be taken back. Enter never means it.
    pub fn danger(mut self, name: &str, label: &str) -> Self {
        self.dangers.push(name.to_owned());
        self.button(name, label)
    }

    /// The answer is `cancel`, as with Escape.
    pub fn cancel(self) -> Self {
        self.button("cancel", tr!("Cancel"))
    }

    /// The window that it is about
    pub fn parent(self, window: &str) -> Self {
        self.with("parent", window)
    }

    /// A field with this in it, which has to have something in it for the default button
    pub fn field(mut self, value: &str, placeholder: &str) -> Self {
        self.props.push(flag("required"));
        self.with("field", value).with("placeholder", placeholder)
    }

    /// Something that can be checked
    pub fn check(self, label: &str) -> Self {
        self.with("check", label)
    }

    /// Any other prop
    pub fn with(mut self, name: &str, value: &str) -> Self {
        self.props.push(val(name, value));
        self
    }

    pub fn put<I>(self, id: &str, page: &mut Page<I>) {
        self.put_with(id, page, |_| {});
    }

    /// With something of one's own between the text and the buttons
    pub fn put_with<I>(mut self, id: &str, page: &mut Page<I>, more: impl FnOnce(&mut Page<I>)) {
        if !self.buttons.is_empty() {
            self.props.push(val("buttons", self.buttons.join("\n")));
        }
        if !self.dangers.is_empty() {
            self.props.push(val("danger", self.dangers.join(" ")));
        }
        page.put_with("alert", id, &self.props, |page| {
            if !self.number.is_empty() {
                page.text(&format!("{id}-number"), &self.number, NUMBER);
            }
            more(page);
        });
    }
}

/// Names of files can have anything in them.
fn clean(text: &str, has_lines: bool) -> String {
    match has_lines {
        true => text.split('\n').map(marked).collect::<Vec<_>>().join("\n"),
        false => marked(text),
    }
}

/// What someone chose, from the props of `!press`
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Answer<'a> {
    /// The name of the button
    pub button: &'a str,
    /// What is in the field
    pub text: &'a str,
    pub is_checked: bool,
}

impl<'a> Answer<'a> {
    pub fn of(props: &'a [Prop]) -> Self {
        Self {
            button: get(props, "button").unwrap_or("cancel"),
            text: get(props, "text").unwrap_or_default(),
            is_checked: has(props, "checked"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alert_is_one_object() {
        let mut page = Page::new(());
        Alert::new("Delete “a\nb”?")
            .danger("delete", "Delete")
            .cancel()
            .parent("w")
            .put("ask", &mut page);
        let out = String::from_utf8(page.commands).unwrap();
        assert!(
            out.contains("+alert ask title=\"Delete “a\u{fffd}b”?\" parent=w"),
            "{out}"
        );
        assert!(
            out.contains(r#"buttons="delete=Delete\ncancel=Cancel" danger=delete"#),
            "{out}"
        );
    }

    #[test]
    fn numbers_are_large() {
        let mut page = Page::new(());
        let alert = Alert::new("Same?").number("123 456");
        alert.put_with("ask", &mut page, |page| page.text("more", "Hm", ""));
        let out = String::from_utf8(page.commands).unwrap();
        let (_, inside) = out.split_once('{').unwrap();
        assert!(
            inside.contains("+text ask-number content=\"123 456\""),
            "{out}"
        );
        assert!(inside.contains("+text more content=Hm"), "{out}");
    }

    #[test]
    fn answers() {
        let props = [val("button", "go"), val("text", "a"), flag("checked")];
        let answer = Answer {
            button: "go",
            text: "a",
            is_checked: true,
        };
        assert_eq!(Answer::of(&props), answer);
        // Nothing is done if it doesn't say what.
        assert_eq!(Answer::of(&[]).button, "cancel");
    }
}
