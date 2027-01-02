//! What a page shows if there is nothing in it: an icon, a title, a sentence on what to do about it, and buttons for that.
//! See “Empty pages” in `services/WORDING.md`.
//!
//! ```ignore
//! Empty::new("No Notes")
//!     .icon("sf:note.text fd:accessories-text-editor")
//!     .note("Create a note to see it here.")
//!     .button("do-new", "New Note", "primary")
//!     .part("nothing")
//! ```

use crate::out::val;
use crate::page::{Page, Part};

/// The class of a view that has something in its middle, and fills all space that there is. What is at the bottom of the
/// screen doesn't cover it.
pub const MIDDLE: &str = "w-full h-full flex-1 min-h-0 flex-col items-center justify-center gap-3 p-6 \
                          pb-safe-offset-6 flow-auto";

#[derive(Debug, Clone, Default)]
pub struct Empty {
    title: String,
    icon: String,
    note: String,
    /// Something goes on that it waits for, so there is a spinner.
    is_busy: bool,
    /// Their IDs, labels and variants
    buttons: Vec<[String; 3]>,
}

impl Empty {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    /// Only a line, or a whole sentence. For “Loading…”, there is [`Empty::busy`].
    pub fn line(note: impl Into<String>) -> Self {
        Self::default().note(note)
    }

    /// A line such as “Loading…”, with a spinner above it
    pub fn busy(note: impl Into<String>) -> Self {
        Self {
            is_busy: true,
            ..Self::line(note)
        }
    }

    pub fn icon(mut self, name: &str) -> Self {
        name.clone_into(&mut self.icon);
        self
    }

    /// Nothing if it is empty, like all others here
    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    /// `variant` is as for any `button`, such as `primary`.
    pub fn button(mut self, id: &str, label: &str, variant: &str) -> Self {
        self.buttons.push([id, label, variant].map(str::to_owned));
        self
    }

    /// A view that fills all space there is
    pub fn part(&self, id: &str) -> Part {
        Part::new("view", id, |id, page| self.draw(id, page))
    }

    pub fn draw<I>(&self, id: &str, page: &mut Page<I>) {
        page.view(id, MIDDLE, |page| self.draw_inside(id, page));
    }

    /// The same for a view that is there already. `id` is only what the IDs of the icon and so on start with.
    pub fn draw_inside<I>(&self, id: &str, page: &mut Page<I>) {
        if !self.icon.is_empty() {
            let props = [
                val("name", &*self.icon),
                val("size", "56"),
                val("class", "opacity-50"),
            ];
            page.put("icon", &format!("{id}-icon"), &props);
        }
        if self.is_busy {
            page.put("spinner", &format!("{id}-spinner"), &[val("size", "lg")]);
        }
        if !self.title.is_empty() {
            let class = "text-lg font-semibold text-fg text-center max-w-md";
            page.text(&format!("{id}-title"), &self.title, class);
        }
        if !self.note.is_empty() {
            let class = "text-sm text-fg-muted text-center max-w-sm";
            page.text(&format!("{id}-note"), &self.note, class);
        }
        if self.buttons.is_empty() {
            return;
        }
        // What is around it often lets the pointer through to an empty list.
        let class = "flex-row flex-wrap justify-center gap-2 pointer-events-auto";
        page.view(&format!("{id}-buttons"), class, |page| {
            for [id, label, variant] in &self.buttons {
                let mut props = vec![val("label", &**label)];
                props.extend((!variant.is_empty()).then(|| val("variant", &**variant)));
                page.put("button", id, &props);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(empty: &Empty) -> String {
        let mut page = Page::new(());
        empty.part("nothing").draw(&mut page);
        String::from_utf8(page.commands).unwrap()
    }

    #[test]
    fn all_of_it() {
        let all = Empty::new("No Notes")
            .icon("sf:note.text")
            .note("Create a note to see it here.")
            .button("do-new", "New Note", "primary")
            .button("do-open", "Open…", "");
        let out = draw(&all);
        for part in [
            "+view nothing ",
            "+icon nothing-icon ",
            "+text nothing-title content=\"No Notes\"",
            "+text nothing-note ",
            "+button do-new label=\"New Note\" variant=primary",
            "+button do-open ",
        ] {
            assert!(out.contains(part), "{part} in {out}");
        }
    }

    #[test]
    fn waiting() {
        let out = draw(&Empty::busy("Loading…"));
        assert!(out.contains("+spinner nothing-spinner size=lg"), "{out}");
        assert!(out.contains("+text nothing-note content="), "{out}");
    }

    #[test]
    fn only_a_line() {
        let out = draw(&Empty::line("All is well."));
        assert!(out.contains("+text nothing-note content="), "{out}");
        for part in ["nothing-title", "nothing-icon", "nothing-buttons"] {
            assert!(!out.contains(part), "{part} in {out}");
        }
    }
}
