//! What is in the file of a note: some lines of front matter, if there are any, and its text.

use jiff::Timestamp;

use crate::markdown::{self, Habits, Rich};

/// More lines aren't front matter any more.
const MOST: usize = 200;

/// What there is between two `---` at the start, which many programs have for things that aren't
/// text. Of these, we only know a few, and leave the others alone.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Front(Vec<String>);

const PINNED: &str = "pinned";
const DELETED: &str = "deleted";
const FROM: &str = "deleted-from";

impl Front {
    /// Returns the rest as well.
    fn split(text: &str) -> (Self, &str) {
        let nothing = (Self::default(), text);
        let mut all = text.split_inclusive('\n');
        let Some(first) = all.next().filter(|l| l.trim_end() == "---") else {
            return nothing;
        };
        let mut length = first.len();
        let mut lines = Vec::new();
        for line in all.take(MOST) {
            length += line.len();
            let line = line.trim_end_matches(['\n', '\r']);
            if line.trim_end() == "---" {
                return (Self(lines), &text[length..]);
            }
            // Otherwise, it is text between two lines across the page.
            let is_right = line.starts_with([' ', '\t', '#', '-'])
                || line
                    .split_once(':')
                    .is_some_and(|(key, _)| !key.is_empty() && !key.contains(' '));
            if !is_right {
                return nothing;
            }
            lines.push(line.to_owned());
        }
        nothing
    }

    fn get(&self, key: &str) -> Option<&str> {
        let mut values = self.0.iter().filter_map(|l| l.strip_prefix(key));
        values.find_map(|l| l.strip_prefix(':')).map(str::trim)
    }

    fn set(&mut self, key: &str, value: Option<&str>) {
        let is_it = |l: &String| l.strip_prefix(key).is_some_and(|l| l.starts_with(':'));
        let at = self.0.iter().position(is_it);
        let line = value.map(|v| format!("{key}: {v}"));
        match (at, line) {
            (Some(at), Some(line)) => self.0[at] = line,
            (Some(at), None) => drop(self.0.remove(at)),
            (None, Some(line)) => self.0.push(line),
            (None, None) => {}
        }
    }

    fn write(&self, text: &str) -> String {
        // Text that looks like front matter is only text if there is some before it.
        let is_unclear = Self::split(text).1.len() != text.len();
        if self.0.is_empty() && !is_unclear {
            return text.to_owned();
        }
        let lines: String = self.0.iter().map(|l| format!("{l}\n")).collect();
        format!("---\n{lines}---\n{text}")
    }

    pub fn is_pinned(&self) -> bool {
        self.get(PINNED) == Some("true")
    }

    pub fn set_pinned(&mut self, is_pinned: bool) {
        self.set(PINNED, is_pinned.then_some("true"));
    }

    /// When it was deleted, if it was
    pub fn deleted(&self) -> Option<Timestamp> {
        self.get(DELETED)?.parse().ok()
    }

    /// The folder that it was in before that
    pub fn from(&self) -> String {
        let from = self.get(FROM).unwrap_or_default();
        let inside = from.strip_prefix('"').and_then(|f| f.strip_suffix('"'));
        inside
            .unwrap_or(from)
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    }

    pub fn set_deleted(&mut self, at: Timestamp, from: &str) {
        let from = from.replace('\\', "\\\\").replace('"', "\\\"");
        self.set(DELETED, Some(&at.to_string()));
        self.set(FROM, Some(&format!("\"{from}\"")));
    }

    pub fn set_restored(&mut self) {
        self.set(DELETED, None);
        self.set(FROM, None);
    }
}

/// All that is in a file
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Content {
    pub front: Front,
    pub rich: Rich,
    habits: Habits,
    /// Lines end as on Windows.
    has_returns: bool,
}

impl Content {
    pub fn read(text: &str) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let (front, rest) = Front::split(text);
        let (rich, habits) = markdown::read(rest);
        Self {
            front,
            rich,
            habits,
            has_returns: text.contains("\r\n"),
        }
    }

    pub fn write(&self) -> String {
        let text = self.front.write(&self.text());
        match self.has_returns {
            true => text.replace('\n', "\r\n"),
            false => text,
        }
    }

    /// Without the front matter
    pub fn text(&self) -> String {
        markdown::write(&self.rich, self.habits)
    }
}

/// The first line that has something in it, which is what a note is called
pub fn title(rich: &Rich) -> String {
    let lines = rich.lines.iter().map(|l| l.text());
    let title = lines.map(|l| one_line(&l)).find(|l| !l.is_empty());
    title.map_or(String::new(), |t| byo_kit::page::cut(&t, 100))
}

/// What comes after that
pub fn first_words(rich: &Rich) -> String {
    let lines = rich.lines.iter().map(|l| one_line(&l.text()));
    let mut words = String::new();
    for line in lines.filter(|l| !l.is_empty()).skip(1) {
        words += &line;
        if words.len() > 400 {
            break;
        }
        words.push(' ');
    }
    byo_kit::page::cut(words.trim(), 160)
}

fn one_line(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_matter() {
        let text = "---\ntags:\n  - a\ntitle: X\n---\n# Hello\n";
        let mut content = Content::read(text);
        assert_eq!(content.rich.value(), "Hello");
        assert_eq!(content.write(), text);
        assert!(!content.front.is_pinned());
        content.front.set_pinned(true);
        let at: Timestamp = "2026-12-24T10:00:00Z".parse().unwrap();
        content.front.set_deleted(at, "a \"b\"/c\\d");
        let again = Content::read(&content.write());
        assert!(again.front.is_pinned());
        assert_eq!(again.front.deleted(), Some(at));
        assert_eq!(again.front.from(), "a \"b\"/c\\d");
        content.front.set_pinned(false);
        content.front.set_restored();
        assert_eq!(content.write(), text);
    }

    #[test]
    fn what_only_looks_like_it() {
        for text in ["---\nJust text\n---\n", "---\nkey: never ends\n", "---", ""] {
            let content = Content::read(text);
            assert_eq!(content.front, Front::default(), "{text}");
            assert_eq!(content.write(), text);
        }
        // Someone types this.
        let rich = Rich::plain("---\na: b\n---\nc");
        let content = Content {
            rich: rich.clone(),
            ..Content::default()
        };
        assert_eq!(Content::read(&content.write()).rich.value(), rich.value());
    }

    #[test]
    fn from_windows() {
        let text = "---\r\npinned: true\r\n---\r\nA\r\n- b\r\n";
        let content = Content::read(text);
        assert!(content.front.is_pinned());
        assert_eq!(content.rich.value(), "A\nb");
        assert_eq!(content.write(), text);
    }

    #[test]
    fn titles() {
        let content = Content::read("\n\n## Shopping   list\n\n- Milk\n- **Eggs**\n");
        assert_eq!(title(&content.rich), "Shopping list");
        assert_eq!(first_words(&content.rich), "Milk Eggs");
        assert_eq!(title(&Rich::default()), "");
        assert_eq!(first_words(&Rich::default()), "");
    }
}
