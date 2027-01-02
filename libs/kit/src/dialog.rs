//! What is in a sheet or dialog: a title, the content and buttons. Apps say what each button is for, and the controls daemon where
//! that belongs, which isn't the same on a computer and a phone. See `services/controls/DIALOGS.md`.

use byo::Prop;

use crate::out::{flag, val};
use crate::page::{Page, Part};

/// The slots for buttons, from left to right on a computer
pub const DANGER: &str = "danger";
pub const EXTRA: &str = "extra";
pub const NOTE: &str = "note";
pub const ALSO: &str = "also";
pub const CANCEL: &str = "cancel";
pub const CONFIRM: &str = "confirm";
pub const SLOTS: [&str; 6] = [DANGER, EXTRA, NOTE, ALSO, CANCEL, CONFIRM];

#[derive(Debug, Clone, PartialEq)]
struct Action {
    slot: &'static str,
    kind: &'static str,
    id: String,
    /// The `label` of a button
    label: String,
    props: Vec<Prop>,
}

/// The buttons of a dialog, by what they are for:
///
/// ```
/// use byo_kit::dialog::Actions;
/// let can_add = false;
/// Actions::new()
///     .cancel("sheet-no", "Cancel")
///     .confirm("sheet-yes", "Add")
///     .disabled_if(!can_add);
/// ```
///
/// `variant`, `disabled_if` and `with` are about the one before them. Several for the same are shown in this order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Actions(Vec<Action>);

impl Actions {
    pub fn new() -> Self {
        Self::default()
    }

    fn button(mut self, slot: &'static str, id: &str, label: &str) -> Self {
        self.0.push(Action {
            slot,
            kind: "button",
            id: id.to_owned(),
            label: label.to_owned(),
            props: vec![val("label", label)],
        });
        self
    }

    /// Leaves it, and nothing happens
    pub fn cancel(self, id: &str, label: &str) -> Self {
        self.button(CANCEL, id, label)
    }

    /// What the dialog is for, or Done
    pub fn confirm(self, id: &str, label: &str) -> Self {
        self.button(CONFIRM, id, label).variant("primary")
    }

    /// Something that one shouldn't hit instead of another one, such as Delete
    pub fn danger(self, id: &str, label: &str) -> Self {
        self.button(DANGER, id, label).variant("danger")
    }

    /// Something else that is about the dialog, such as “Restore Defaults”. It is away from the others.
    pub fn extra(self, id: &str, label: &str) -> Self {
        self.button(EXTRA, id, label)
    }

    /// A round button that opens a page of our help, such as `help:notes#write-a-note`. See [`crate::help`].
    pub fn help(mut self, id: &str, address: &str) -> Self {
        self.0.push(Action {
            slot: EXTRA,
            kind: "help-button",
            id: id.to_owned(),
            label: "?".to_owned(),
            props: vec![val("url", address)],
        });
        self
    }

    /// Something else to do with what is in the dialog, such as Copy or Print. It is next to Cancel.
    pub fn also(self, id: &str, label: &str) -> Self {
        self.button(ALSO, id, label)
    }

    /// A few words between the buttons, such as the size of a file. There is only space for one line.
    pub fn note(mut self, id: &str, text: &str) -> Self {
        if !text.is_empty() {
            let class = "text-sm text-fg-muted truncate";
            let text = text.replace(char::is_control, " ");
            self.0.push(Action {
                slot: NOTE,
                kind: "text",
                id: id.to_owned(),
                label: String::new(),
                props: vec![val("content", text), val("class", class)],
            });
        }
        self
    }

    /// `if` for the others
    pub fn when(self, is_there: bool, more: impl FnOnce(Self) -> Self) -> Self {
        if is_there { more(self) } else { self }
    }

    /// Give a prop to the last one.
    pub fn with(mut self, prop: Prop) -> Self {
        if let Some(last) = self.0.last_mut() {
            put(&mut last.props, prop);
        }
        self
    }

    pub fn variant(self, variant: &str) -> Self {
        self.with(val("variant", variant))
    }

    pub fn disabled_if(self, is_disabled: bool) -> Self {
        match is_disabled {
            true => self.with(flag("disabled")),
            false => self,
        }
    }

    /// Give a prop to all buttons that there are until now.
    pub fn all_with(mut self, prop: &Prop) -> Self {
        for action in self.0.iter_mut().filter(|a| a.kind == "button") {
            put(&mut action.props, prop.clone());
        }
        self
    }

    /// What the daemon has to know about them, as it doesn't see what is in slots
    fn said(&self) -> Prop {
        let line = |a: &Action| format!("{}={}", a.slot, a.label.replace(char::is_control, " "));
        let lines: Vec<String> = self.0.iter().map(line).collect();
        val("actions", lines.join("\n"))
    }

    /// Put them into the dialog that this is in.
    fn draw<I>(&self, page: &mut Page<I>) {
        for slot in SLOTS {
            let mut inside = self.0.iter().filter(|a| a.slot == slot).peekable();
            if inside.peek().is_some() {
                page.slot(slot, |page| {
                    inside.for_each(|a| page.put(a.kind, &a.id, &a.props));
                });
            }
        }
    }

    /// Have these instead of `old` in a dialog that is there already.
    pub fn update<I>(self, old: &mut Self, dialog: &str, page: &mut Page<I>) {
        if *old == self {
            return;
        }
        for gone in &old.0 {
            if !self.0.iter().any(|a| a.id == gone.id) {
                page.remove(gone.kind, &gone.id);
            }
        }
        page.patch("dialog", dialog, &[self.said()]);
        page.inside(|page| self.draw(page));
        *old = self;
    }
}

fn put(props: &mut Vec<Prop>, prop: Prop) {
    props.retain(|p| p.key() != prop.key());
    props.push(prop);
}

/// Fills a view of a sheet, such as the `{id}-body` of a `page::Sheet`
#[derive(Debug, Clone)]
pub struct Dialog<'a> {
    id: &'a str,
    title: &'a str,
    actions: Actions,
    more: Vec<Prop>,
}

impl<'a> Dialog<'a> {
    pub fn new(id: &'a str, title: &'a str, actions: Actions) -> Self {
        Self {
            id,
            title,
            actions,
            more: Vec::new(),
        }
    }

    /// The content fills the space between the title and the buttons, and scrolls by itself if it has to.
    pub fn fills(mut self) -> Self {
        self.more.push(flag("fills"));
        self
    }

    /// The buttons stay below it on a phone, as those of an `alert` do.
    pub fn question(mut self) -> Self {
        self.more.push(flag("question"));
        self
    }

    /// The title is only there if it is in a bar with the buttons, as on a phone.
    pub fn title_in_bar(mut self) -> Self {
        self.more.push(flag("title-in-bar"));
        self
    }

    /// On a computer, Cancel is away from the button that goes on, as it would throw away a lot.
    pub fn cancel_apart(mut self) -> Self {
        self.more.push(flag("cancel-apart"));
        self
    }

    /// There is no space around it, so the buttons have their own, with a line next to them if `has_line`.
    pub fn at_edge(mut self, has_line: bool) -> Self {
        let look = if has_line { "line" } else { "plain" };
        self.more.push(val("edge", look));
        self
    }

    pub fn draw<I>(&self, page: &mut Page<I>, content: impl FnOnce(&mut Page<I>)) {
        let mut props = Vec::new();
        props.extend((!self.title.is_empty()).then(|| val("title", self.title)));
        props.push(self.actions.said());
        props.extend_from_slice(&self.more);
        page.put_with("dialog", self.id, &props, |page| {
            content(page);
            self.actions.draw(page);
        });
    }

    /// The same as a part, for those that draw what is different again
    pub fn part(&self, content: Vec<Part>) -> Part {
        Part::new("dialog", self.id, |_, page| {
            self.draw(page, |page| content.into_iter().for_each(|p| p.draw(page)));
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(page: Page) -> String {
        let text = String::from_utf8(page.commands).unwrap();
        byo::parser::parse(&text).expect("it can be read");
        text.replace('\n', " ").trim().to_owned()
    }

    #[test]
    fn buttons_are_in_slots() {
        let actions = Actions::new()
            .cancel("no", "Cancel")
            .confirm("yes", "Add")
            .disabled_if(true)
            .danger("gone", "Delete")
            .variant("default")
            .note("size", "")
            .when(false, |all| all.extra("more", "Options…"));
        let dialog = Dialog::new("d", "New", actions).fills();
        let mut page: Page = Page::new(());
        dialog.draw(&mut page, |page| page.text("a", "b", "c"));
        assert_eq!(
            text(page).replace("\\n", " "),
            "+dialog d title=New actions=\"cancel=Cancel confirm=Add danger=Delete\" fills { \
             +text a content=b class=c \
             ::danger { +button gone label=Delete variant=default } \
             ::cancel { +button no label=Cancel } \
             ::confirm { +button yes label=Add variant=primary disabled } }"
        );
    }

    #[test]
    fn only_what_is_different_is_sent() {
        let mut old = Actions::default();
        let mut update = |new: Actions| {
            let mut page: Page = Page::new(());
            new.update(&mut old, "d", &mut page);
            text(page)
        };
        let all = || Actions::new().cancel("no", "Cancel").confirm("yes", "Go");
        assert!(update(all()).starts_with("@dialog d actions="));
        assert_eq!(update(all()), "");
        let out = update(Actions::new().confirm("no", "Done"));
        assert!(out.starts_with("-button yes @dialog d "), "{out}");
        assert!(out.ends_with("::confirm { +button no label=Done variant=primary } }"));
    }
}
