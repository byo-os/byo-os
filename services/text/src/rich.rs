//! Styles of text: which letters are bold and so on, and what kind of paragraph each is.

use std::ops::Range;
use std::rc::Rc;

/// Names of the styles that letters can have, any number at once
pub const STYLES: [&str; 5] = ["bold", "italic", "underline", "strike", "code"];

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDERLINE: u8 = 4;
pub const STRIKE: u8 = 8;
pub const CODE: u8 = 16;

/// What kind of paragraph something is
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Block {
    #[default]
    Plain,
    Heading(u8),
    Bullet,
    Number,
    Quote,
    Code,
}

const BLOCKS: [(&str, Block); 8] = [
    ("plain", Block::Plain),
    ("heading-1", Block::Heading(1)),
    ("heading-2", Block::Heading(2)),
    ("heading-3", Block::Heading(3)),
    ("bullet", Block::Bullet),
    ("number", Block::Number),
    ("quote", Block::Quote),
    ("code", Block::Code),
];

impl Block {
    pub fn from_name(name: &str) -> Option<Self> {
        BLOCKS.iter().find(|(n, _)| *n == name).map(|(_, b)| *b)
    }

    pub fn name(self) -> &'static str {
        let block = BLOCKS.iter().find(|(_, b)| *b == self);
        block.map_or("plain", |(name, _)| name)
    }

    /// What one means with something at the start of a paragraph, as in Markdown
    pub fn from_typed(text: &str) -> Option<Self> {
        Some(match text {
            "-" | "*" | "•" => Self::Bullet,
            "1." | "1)" => Self::Number,
            "#" => Self::Heading(1),
            "##" => Self::Heading(2),
            "###" => Self::Heading(3),
            ">" => Self::Quote,
            "```" => Self::Code,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    pub styles: u8,
    pub link: Option<Rc<str>>,
    /// The kind of paragraph that a line break ends. Letters don't have one.
    pub block: Block,
}

impl Look {
    /// The names of all that it is, but not the kind of paragraph
    pub fn names(&self) -> String {
        let is_on = |(i, _): &(usize, &&str)| self.styles & (1 << i) != 0;
        let all = STYLES.iter().enumerate().filter(is_on);
        let mut all: Vec<String> = all.map(|(_, name)| (*name).to_owned()).collect();
        all.extend(self.link.as_ref().map(|l| format!("link={l}")));
        all.join(" ")
    }

    fn from_names(names: &str) -> Self {
        let mut look = Self::default();
        for name in names.split_whitespace() {
            if let Some(i) = STYLES.iter().position(|s| *s == name) {
                look.styles |= 1 << i;
            } else if let Some(link) = name.strip_prefix("link=") {
                look.link = clean_link(link);
            }
        }
        look
    }
}

/// An address without what would end it in `spans`. Nothing is a link that could run something.
pub fn clean_link(link: &str) -> Option<Rc<str>> {
    let link = link.trim().replace(' ', "%20").replace(',', "%2C");
    let is_clean =
        !link.is_empty() && !link.contains(|c: char| c.is_control() || c.is_whitespace());
    let scheme = link.split_once(':').map(|(s, _)| s.to_lowercase());
    let is_code = matches!(scheme.as_deref(), Some("javascript" | "data" | "vbscript"));
    (is_clean && !is_code).then(|| link.into())
}

/// How long parts are, in bytes, and how they look
pub type Run = (usize, Look);

#[cfg(test)]
pub fn length(runs: &[Run]) -> usize {
    runs.iter().map(|(len, _)| len).sum()
}

/// The looks of a whole text, and of one more byte at its end, for the last paragraph
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runs(Vec<Run>);

impl Default for Runs {
    fn default() -> Self {
        Self::plain(0)
    }
}

/// Those next to each other that look the same become one.
pub fn merge(runs: &mut Vec<Run>) {
    runs.dedup_by(|b, a| {
        let is_same = a.1 == b.1;
        if is_same {
            a.0 += b.0;
        }
        is_same
    });
}

impl Runs {
    pub fn plain(len: usize) -> Self {
        Self(vec![(len + 1, Look::default())])
    }

    /// The index of the run that starts there
    fn split(&mut self, at: usize) -> usize {
        let mut start = 0;
        for i in 0..self.0.len() {
            let len = self.0[i].0;
            if at == start {
                return i;
            }
            if at < start + len {
                let look = self.0[i].1.clone();
                self.0[i].0 = at - start;
                self.0.insert(i + 1, (start + len - at, look));
                return i + 1;
            }
            start += len;
        }
        self.0.len()
    }

    /// Returns what was there.
    pub fn replace(&mut self, range: Range<usize>, new: &[Run]) -> Vec<Run> {
        let start = self.split(range.start);
        let end = self.split(range.end);
        let new = new.iter().filter(|(len, _)| *len > 0).cloned();
        let old = self.0.splice(start..end, new).collect();
        merge(&mut self.0);
        old
    }

    /// Go through a long text from its start to its end.
    pub fn walk(&self) -> Walk<'_> {
        Walk {
            runs: &self.0,
            start: 0,
        }
    }

    pub fn at(&self, position: usize) -> &Look {
        let mut end = 0;
        let mut runs = self.0.iter();
        let here = runs.find(|(len, _)| {
            end += len;
            position < end
        });
        &here.or(self.0.last()).expect("there is at least one").1
    }

    /// Those in a range, cut to that
    pub fn within(&self, range: Range<usize>) -> Vec<(Range<usize>, Look)> {
        self.walk().within(range)
    }

    /// From what an app says
    pub fn parse(text: &str, spans: &str, paragraphs: &str) -> Self {
        let mut runs = Self::plain(text.len());
        let mut places: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        places.push(text.len());
        let place = |index: usize| places[index.min(places.len() - 1)];
        for span in spans.split(',') {
            let Some((range, names)) = span.trim().split_once(char::is_whitespace) else {
                continue;
            };
            let Some(range) = parse_range(range) else {
                continue;
            };
            let look = Look::from_names(names);
            for (part, mut old) in runs.within(place(range.start)..place(range.end)) {
                old.styles |= look.styles;
                old.link = look.link.clone().or(old.link);
                runs.replace(part.clone(), &[(part.len(), old)]);
            }
        }
        let ends = text.match_indices('\n').map(|(i, _)| i);
        let ends: Vec<usize> = ends.chain([text.len()]).collect();
        for entry in paragraphs.split(',') {
            let Some((range, name)) = entry.trim().split_once(char::is_whitespace) else {
                continue;
            };
            let range = parse_range(range).or_else(|| range.parse().ok().map(|i| i..i + 1));
            if let (Some(range), Some(block)) = (range, Block::from_name(name.trim())) {
                for end in ends.iter().take(range.end).skip(range.start) {
                    runs.set_block(*end, block);
                }
            }
        }
        runs
    }

    /// `at` is the end of the paragraph.
    pub fn set_block(&mut self, at: usize, block: Block) {
        self.replace(
            at..at + 1,
            &[(
                1,
                Look {
                    block,
                    ..Look::default()
                },
            )],
        );
    }

    /// The `spans` and `paragraphs` of a text
    pub fn to_props(&self, text: &str) -> (String, String) {
        let mut spans = Vec::new();
        let mut paragraphs = Vec::new();
        let (mut index, mut start) = (0, 0);
        let mut walk = self.walk();
        for (number, line) in text.split('\n').enumerate() {
            let end = start + line.len();
            for (part, look) in walk.within(start..end) {
                let names = look.names();
                let from = index + text[start..part.start].chars().count();
                let to = from + text[part].chars().count();
                if !names.is_empty() {
                    spans.push(format!("{from}-{to} {names}"));
                }
            }
            let block = walk.at(end).block;
            if block != Block::Plain {
                paragraphs.push(format!("{number} {}", block.name()));
            }
            index += line.chars().count() + 1;
            start = end + 1;
        }
        (spans.join(", "), paragraphs.join(", "))
    }
}

/// Finds what is in ranges that come one after the other, without starting at the first run each time
pub struct Walk<'a> {
    /// Those that are left
    runs: &'a [Run],
    /// Where the first one of them starts
    start: usize,
}

impl Walk<'_> {
    fn go_to(&mut self, position: usize) {
        while let [(len, _), rest @ ..] = self.runs
            && !rest.is_empty()
            && self.start + len <= position
        {
            (self.runs, self.start) = (rest, self.start + len);
        }
    }

    pub fn at(&mut self, position: usize) -> &Look {
        self.go_to(position);
        &self.runs[0].1
    }

    pub fn within(&mut self, range: Range<usize>) -> Vec<(Range<usize>, Look)> {
        self.go_to(range.start);
        let mut start = self.start;
        let mut found = Vec::new();
        for (len, look) in self.runs {
            if start >= range.end {
                break;
            }
            let part = start.max(range.start)..(start + len).min(range.end);
            if part.start < part.end {
                found.push((part, look.clone()));
            }
            start += len;
        }
        found
    }
}

fn parse_range(range: &str) -> Option<Range<usize>> {
    let (start, end) = range.split_once('-')?;
    let range = start.parse().ok()?..end.parse().ok()?;
    (range.start <= range.end).then_some(range)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn props() {
        let text = "Tïtle\nsome bold text\nlast";
        let spans = "11-15 bold italic, 16-20 link=https://byo.org/a%2Cb";
        let runs = Runs::parse(text, spans, "0 heading-1, 2 bullet");
        assert_eq!(length(&runs.0), text.len() + 1);
        let (spans, paragraphs) = (spans.to_owned(), "0 heading-1, 2 bullet".to_owned());
        assert_eq!(runs.to_props(text), (spans, paragraphs));
        // What makes no sense is left out.
        let runs = Runs::parse(
            "ab",
            "5-9 bold, 2-1 bold, x, 0-1 big, 0-9 link=javascript:x",
            "7 quote, a",
        );
        assert_eq!(runs, Runs::plain(2));
    }

    #[test]
    fn replacing() {
        let mut runs = Runs::plain(6);
        let bold = Look {
            styles: BOLD,
            ..Look::default()
        };
        let old = runs.replace(2..4, &[(3, bold.clone())]);
        assert_eq!(old, [(2, Look::default())]);
        assert_eq!(runs.0.len(), 3);
        assert_eq!(runs.at(4), &bold);
        assert_eq!(runs.within(3..6).len(), 2);
        let mut walk = runs.walk();
        for range in [0..2, 2..3, 3..6, 6..9] {
            assert_eq!(walk.within(range.clone()), runs.within(range));
        }
        assert_eq!(walk.at(99), runs.at(99));
        runs.replace(2..5, &old);
        assert_eq!(runs, Runs::plain(6));
    }
}
