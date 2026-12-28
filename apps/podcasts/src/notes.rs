//! The notes of an episode. They are HTML from anyone, so only their text and links are taken: nothing in them runs, and no picture
//! in them is loaded.

use std::ops::Range;

use byo_feeds::markup::{self, Element, Node};

/// Nobody reads more than that here.
const MOST: usize = 500;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Kind {
    #[default]
    Text,
    Heading,
    /// One in a list
    Entry,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paragraph {
    pub kind: Kind,
    pub text: String,
    /// Characters, without the last one, and where they lead to
    pub links: Vec<(Range<usize>, String)>,
}

impl Paragraph {
    fn count(&self) -> usize {
        self.text.chars().count()
    }

    fn add(&mut self, text: &str) {
        for c in text.chars() {
            if !c.is_whitespace() {
                self.text.push(if c.is_control() { '\u{fffd}' } else { c });
            } else if !self.text.is_empty() && !self.text.ends_with(' ') {
                self.text.push(' ');
            }
        }
    }

    /// The address at a character
    pub fn link_at(&self, index: usize) -> Option<&str> {
        let mut links = self.links.iter();
        let found = links.find(|(range, _)| (range.start..=range.end).contains(&index));
        found.map(|(_, to)| to.as_str())
    }

    /// Addresses that are only written there, without being a link
    fn find_links(&mut self) {
        let mut at = 0;
        for word in self.text.split(' ') {
            let count = word.chars().count();
            let start = word.find("https://").or(word.find("http://"));
            if let Some(start) = start {
                let ends = ['.', ',', ';', ':', '!', '?', ')', ']', '>', '"', '”', '’'];
                let address = word[start..].trim_end_matches(ends);
                let from = at + word[..start].chars().count();
                let range = from..from + address.chars().count();
                let is_free = self
                    .links
                    .iter()
                    .all(|(r, _)| r.end <= range.start || r.start >= range.end);
                if is_free && address.len() > 10 {
                    self.links.push((range, address.to_owned()));
                }
            }
            at += count + 1;
        }
    }
}

#[derive(Default)]
struct Reader {
    done: Vec<Paragraph>,
    now: Paragraph,
}

impl Reader {
    /// What comes next is in another one.
    fn end(&mut self, kind: Kind) {
        let mut last = std::mem::take(&mut self.now);
        self.now.kind = kind;
        if last.text.ends_with(' ') {
            last.text.pop();
        }
        if last.text.is_empty() || self.done.len() >= MOST {
            return;
        }
        let count = last.count();
        for (range, _) in &mut last.links {
            range.end = range.end.min(count);
        }
        last.links.retain(|(range, _)| !range.is_empty());
        last.find_links();
        self.done.push(last);
    }

    fn read(&mut self, element: &Element) {
        for node in &element.children {
            match node {
                Node::Text(text) => self.now.add(text),
                Node::Element(e) => self.element(e),
            }
        }
    }

    fn element(&mut self, e: &Element) {
        let kind = self.now.kind;
        match e.name.as_str() {
            name if markup::is_hidden(name) => {}
            "br" => self.end(kind),
            "a" => {
                let start = self.now.count();
                self.read(e);
                let to = e
                    .value("href")
                    .and_then(|to| byo_feeds::address::join("https://localhost/", to));
                // One that is only a part of an address can't lead anywhere.
                let to = to.filter(|t| !t.starts_with("https://localhost/"));
                if let Some(to) = to {
                    self.now.links.push((start..self.now.count(), to));
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.end(Kind::Heading);
                self.read(e);
                self.end(kind);
            }
            "li" => {
                self.end(Kind::Entry);
                self.read(e);
                self.end(kind);
            }
            name if markup::is_block(name) => {
                self.end(kind);
                self.read(e);
                self.end(kind);
            }
            _ => self.read(e),
        }
    }
}

pub fn read(html: &str) -> Vec<Paragraph> {
    let mut reader = Reader::default();
    let page = markup::html(html);
    if page.elements().next().is_none() {
        // It is only text, whose lines mean something.
        for line in page.text().lines() {
            reader.now.add(line);
            reader.end(Kind::Text);
        }
        return reader.done;
    }
    reader.read(&page);
    reader.end(Kind::Text);
    reader.done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_links() {
        let all = read(
            "<p>With  <b>Ana</b> &amp;\n<a href='https://a.org/b'>her site</a>.</p><script>alert(1)</script>\
             <h2>Links</h2><ul><li>One<br>Two</li><li><a href='javascript:x'>Bad</a> <a href='/c'>Half</a></li></ul>\
             <img src='https://spy.org/1.png'>",
        );
        let texts: Vec<_> = all.iter().map(|p| (p.kind, p.text.as_str())).collect();
        assert_eq!(
            texts,
            [
                (Kind::Text, "With Ana & her site."),
                (Kind::Heading, "Links"),
                (Kind::Entry, "One"),
                (Kind::Entry, "Two"),
                (Kind::Entry, "Bad Half"),
            ]
        );
        assert_eq!(all[0].links, [(11..19, "https://a.org/b".to_owned())]);
        assert_eq!(all[0].link_at(12), Some("https://a.org/b"));
        assert_eq!(all[0].link_at(3), None);
        assert!(all[4].links.is_empty());
    }

    #[test]
    fn only_text() {
        let all = read("Hello\n\nSee (https://a.org/x?y=1). Ä http://b.org/long, bye");
        assert_eq!(all.len(), 2);
        assert_eq!(
            all[1].links,
            [
                (5..24, "https://a.org/x?y=1".to_owned()),
                (29..46, "http://b.org/long".to_owned())
            ]
        );
    }
}
