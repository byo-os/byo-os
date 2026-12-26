//! What people have drawn on the pages, and how to undo that across all of them.
//!
//! Only `annotation-view` knows what is in the text about a page. Here, it is only remembered. Pages count from 1.

use std::collections::BTreeMap;

/// How many steps can be undone
const MOST: usize = 500;

#[derive(Debug, Clone, PartialEq)]
struct Change {
    page: u32,
    before: String,
    after: String,
}

#[derive(Debug, Default)]
pub struct Marks {
    /// Pages where someone has changed something
    pages: BTreeMap<u32, String>,
    /// Those that are in the file
    own: BTreeMap<u32, String>,
    /// Those that a copy has got
    saved: BTreeMap<u32, String>,
    past: Vec<Change>,
    future: Vec<Change>,
    /// Someone is still typing, so what comes next belongs to the last change.
    is_unfinished: bool,
}

/// A page without anything on it, which isn't the same as one that nothing is known about
fn empty(page: u32) -> String {
    format!("+page _ number={page}")
}

impl Marks {
    /// What someone has changed on a page
    pub fn get(&self, page: u32) -> Option<&str> {
        self.pages.get(&page).map(String::as_str)
    }

    /// The pages with changes
    pub fn pages(&self) -> impl Iterator<Item = u32> {
        self.pages.keys().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// All of it, for saving
    pub fn all(&self) -> String {
        let all: Vec<&str> = self.pages.values().map(String::as_str).collect();
        all.join("\n")
    }

    /// What a page of the file has
    pub fn found(&mut self, page: u32, data: &str) {
        self.own.insert(page, data.to_owned());
    }

    fn first(&self, page: u32) -> String {
        self.own.get(&page).cloned().unwrap_or(empty(page))
    }

    fn now(&self, page: u32) -> String {
        let now = self.pages.get(&page).cloned();
        now.unwrap_or_else(|| self.first(page))
    }

    /// Whether something would be lost
    pub fn is_changed(&self) -> bool {
        self.pages.iter().any(|(page, data)| {
            let kept = self.saved.get(page).cloned();
            *data != kept.unwrap_or_else(|| self.first(*page))
        })
    }

    /// All of it is in another file now.
    pub fn saved(&mut self) {
        self.saved = self.pages.clone();
    }

    /// From before a crash
    pub fn restore(&mut self, page: u32, data: &str) {
        self.pages.insert(page, data.to_owned());
    }

    /// Someone has drawn something. The view of a page can undo what was done there by itself, too.
    pub fn change(&mut self, page: u32, data: &str, is_unfinished: bool) {
        let before = self.now(page);
        let goes_on = std::mem::replace(&mut self.is_unfinished, is_unfinished);
        self.pages.insert(page, data.to_owned());
        if let Some(last) = self.past.last_mut().filter(|c| goes_on && c.page == page) {
            data.clone_into(&mut last.after);
            if last.before == last.after {
                self.past.pop();
            }
            return;
        }
        if before == data {
            return;
        }
        let of_page = |changes: &[Change]| changes.iter().rposition(|c| c.page == page);
        if let Some(i) = of_page(&self.past).filter(|i| self.past[*i].before == data) {
            self.future.push(self.past.remove(i));
            return;
        }
        if let Some(i) = of_page(&self.future).filter(|i| self.future[*i].after == data) {
            self.past.push(self.future.remove(i));
            return;
        }
        self.future.clear();
        if self.past.len() >= MOST {
            self.past.remove(0);
        }
        self.past.push(Change {
            page,
            before,
            after: data.to_owned(),
        });
    }

    pub fn can(&self) -> (bool, bool) {
        (!self.past.is_empty(), !self.future.is_empty())
    }

    /// Returns the page that is different now.
    pub fn undo(&mut self) -> Option<u32> {
        let change = self.past.pop()?;
        self.is_unfinished = false;
        self.pages.insert(change.page, change.before.clone());
        let page = change.page;
        self.future.push(change);
        Some(page)
    }

    pub fn redo(&mut self) -> Option<u32> {
        let change = self.future.pop()?;
        self.is_unfinished = false;
        self.pages.insert(change.page, change.after.clone());
        let page = change.page;
        self.past.push(change);
        Some(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undoing_across_pages() {
        let mut marks = Marks::default();
        assert!(marks.is_empty() && !marks.is_changed());
        marks.found(2, "old");
        marks.change(1, "a", false);
        marks.change(2, "b", false);
        assert_eq!(marks.all(), "a\nb");
        assert_eq!(marks.undo(), Some(2));
        assert_eq!(marks.get(2), Some("old"));
        assert!(marks.is_changed(), "the first page still is");
        assert_eq!(marks.undo(), Some(1));
        assert_eq!(marks.get(1), Some("+page _ number=1"));
        assert!(!marks.is_changed());
        assert_eq!((marks.undo(), marks.can()), (None, (false, true)));
        assert_eq!(marks.redo(), Some(1));
        assert_eq!(marks.get(1), Some("a"));
        // Something new
        marks.change(1, "c", false);
        assert_eq!(marks.can(), (true, false));
    }

    #[test]
    fn a_view_can_undo_by_itself() {
        let mut marks = Marks::default();
        marks.change(1, "a", false);
        marks.change(2, "b", false);
        marks.change(1, "+page _ number=1", false);
        assert_eq!(marks.can(), (true, true));
        marks.change(1, "a", false);
        assert_eq!(marks.can(), (true, false));
        assert_eq!(marks.undo(), Some(1), "it was the last thing");
        assert_eq!(marks.undo(), Some(2));
    }

    #[test]
    fn typing_is_one_change() {
        let mut marks = Marks::default();
        marks.change(1, "a", false);
        for text in ["a H", "a He", "a Hey"] {
            marks.change(1, text, true);
        }
        marks.change(1, "a Hey", false);
        marks.undo();
        assert_eq!(marks.get(1), Some("a"));
        // Nothing was written in the end.
        marks.change(1, "a H", true);
        marks.change(1, "a", false);
        marks.undo();
        assert!(!marks.is_changed());
    }

    #[test]
    fn copies() {
        let mut marks = Marks::default();
        marks.change(1, "a", false);
        marks.saved();
        assert!(!marks.is_changed() && !marks.is_empty());
        marks.undo();
        assert!(marks.is_changed());
        marks.restore(3, "c");
        assert_eq!(marks.pages().collect::<Vec<_>>(), [1, 3]);
    }
}
