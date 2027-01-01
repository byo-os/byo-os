//! What rich text is made of, and how a `text-field` says it. See "Rich text" in `INPUT.md`.

use byo_kit::tr_later;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// Names of the styles that letters can have, any number at once
pub const STYLES: [&str; 5] = ["bold", "italic", "underline", "strike", "code"];

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDERLINE: u8 = 4;
pub const STRIKE: u8 = 8;
pub const CODE: u8 = 16;

/// The kinds of paragraphs: what the field calls them, and what people do
pub const BLOCKS: [(&str, &str, Block); 8] = [
    // Translators: The style of ordinary text, as opposed to headings
    ("plain", tr_later!("Body"), Block::Plain),
    ("heading-1", tr_later!("Heading 1"), Block::Heading(1)),
    ("heading-2", tr_later!("Heading 2"), Block::Heading(2)),
    ("heading-3", tr_later!("Heading 3"), Block::Heading(3)),
    ("bullet", tr_later!("Bulleted List"), Block::Bullet),
    ("number", tr_later!("Numbered List"), Block::Number),
    ("quote", "Quote", Block::Quote),
    ("code", tr_later!("Code Block"), Block::Code),
];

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

impl Block {
    pub fn name(self) -> &'static str {
        let found = BLOCKS.iter().find(|(.., b)| *b == self);
        found.map_or("plain", |(name, ..)| name)
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let found = BLOCKS.iter().find(|(n, ..)| *n == name);
        found.map(|(.., block)| *block)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Look {
    pub styles: u8,
    pub link: Option<Arc<str>>,
}

impl Look {
    fn names(&self) -> String {
        let all = STYLES.iter().enumerate();
        let all = all.filter(|(i, _)| self.styles & (1 << i) != 0);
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

    fn with(&self, more: &Self) -> Self {
        Self {
            styles: self.styles | more.styles,
            link: more.link.clone().or(self.link.clone()),
        }
    }
}

/// An address as the field has it: without what would end it in `spans`, or run something.
pub fn clean_link(link: &str) -> Option<Arc<str>> {
    let link = link.trim().replace(' ', "%20").replace(',', "%2C");
    let is_clean =
        !link.is_empty() && !link.contains(|c: char| c.is_control() || c.is_whitespace());
    let scheme = link.split_once(':').map(|(s, _)| s.to_lowercase());
    let is_code = matches!(scheme.as_deref(), Some("javascript" | "data" | "vbscript"));
    (is_clean && !is_code).then(|| link.into())
}

/// What is between two line breaks
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Paragraph {
    pub block: Block,
    pub runs: Vec<(String, Look)>,
}

/// What is in a field. The last two are only for rich text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Content {
    pub text: String,
    pub spans: String,
    pub paragraphs: String,
}

fn write_span((from, to, look): (usize, usize, &Look)) -> Option<String> {
    let names = look.names();
    (!names.is_empty()).then(|| format!("{from}-{to} {names}"))
}

impl Content {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    /// Exactly as the field would say it, so that one can compare the two.
    pub fn from_paragraphs(all: &[Paragraph]) -> Self {
        let mut text = String::new();
        let (mut spans, mut blocks) = (Vec::new(), Vec::new());
        let mut at = 0;
        for (number, paragraph) in all.iter().enumerate() {
            if number > 0 {
                text.push('\n');
                at += 1;
            }
            let mut last: Option<(usize, usize, &Look)> = None;
            for (piece, look) in paragraph.runs.iter().filter(|(p, _)| !p.is_empty()) {
                let count = piece.chars().count();
                text.push_str(piece);
                last = match last {
                    Some((from, to, old)) if old == look => Some((from, to + count, old)),
                    old => {
                        spans.extend(old.and_then(write_span));
                        Some((at, at + count, look))
                    }
                };
                at += count;
            }
            spans.extend(last.and_then(write_span));
            if paragraph.block != Block::Plain {
                blocks.push(format!("{number} {}", paragraph.block.name()));
            }
        }
        Self {
            text,
            spans: spans.join(", "),
            paragraphs: blocks.join(", "),
        }
    }

    pub fn to_paragraphs(&self) -> Vec<Paragraph> {
        let count = self.text.chars().count();
        // Which of the looks each character has
        let mut looks = vec![Look::default()];
        let mut known = HashMap::from([(Look::default(), 0)]);
        let mut of = vec![0usize; count];
        for (range, names) in entries(&self.spans) {
            let new = Look::from_names(names);
            let mut last = (usize::MAX, 0);
            for id in &mut of[range.start.min(count)..range.end.min(count)] {
                if last.0 != *id {
                    let look = looks[*id].with(&new);
                    let next = looks.len();
                    let found = *known.entry(look.clone()).or_insert(next);
                    if found == next {
                        looks.push(look);
                    }
                    last = (*id, found);
                }
                *id = last.1;
            }
        }
        let lines = self.text.split('\n').count();
        let mut all = vec![Paragraph::default(); lines];
        for (range, name) in entries(&self.paragraphs) {
            if let Some(block) = Block::from_name(name) {
                for paragraph in all.iter_mut().take(range.end).skip(range.start) {
                    paragraph.block = block;
                }
            }
        }
        let mut number = 0;
        let mut last = usize::MAX;
        for (c, id) in self.text.chars().zip(of) {
            if c == '\n' {
                number += 1;
                last = usize::MAX;
                continue;
            }
            let runs = &mut all[number].runs;
            if last != id {
                runs.push((String::new(), looks[id].clone()));
                last = id;
            }
            if let Some((run, _)) = runs.last_mut() {
                run.push(c);
            }
        }
        all
    }

    pub fn has_styles(&self) -> bool {
        !self.spans.is_empty() || !self.paragraphs.is_empty()
    }
}

/// Such as `0-4 bold, 7 bullet`
fn entries(list: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    list.split(',').filter_map(|entry| {
        let (range, names) = entry.trim().split_once(' ')?;
        let range = match range.split_once('-') {
            Some((from, to)) => from.parse().ok()?..to.parse().ok()?,
            None => {
                let at: usize = range.parse().ok()?;
                at..at.checked_add(1)?
            }
        };
        (range.start <= range.end).then_some((range, names.trim()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let content = Content {
            text: "Tïtle\nsome bold text\n\nlast".into(),
            spans: "11-15 bold italic, 16-20 link=https://byo.org/a%2Cb".into(),
            paragraphs: "0 heading-1, 3 bullet".into(),
        };
        let paragraphs = content.to_paragraphs();
        assert_eq!(paragraphs.len(), 4);
        assert_eq!(paragraphs[1].runs[1].0, "bold");
        assert_eq!(paragraphs[1].runs.len(), 4);
        assert_eq!(Content::from_paragraphs(&paragraphs), content);
    }

    #[test]
    fn nonsense_is_left_out() {
        let content = Content {
            text: "ab".into(),
            spans: "5-9 bold, 2-1 bold, x, 0-1 big, 0-9 link=javascript:x, 0-2 bold, 1-2 italic"
                .into(),
            paragraphs: "7 quote, a, 0-99 quote".into(),
        };
        let all = Content::from_paragraphs(&content.to_paragraphs());
        assert_eq!(all.spans, "0-1 bold, 1-2 bold italic");
        assert_eq!(all.paragraphs, "0 quote");
        assert_eq!(
            Content::default().to_paragraphs(),
            [Paragraph::default()],
            "there always is one"
        );
    }
}
