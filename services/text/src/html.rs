//! Rich text as others copy and paste it. This knows what text consists of, and nothing about pages.

use std::fmt::Write as _;
use std::ops::Range;

use crate::rich::{BOLD, Block, CODE, ITALIC, Look, Run, Runs, STRIKE, UNDERLINE, clean_link};

/// Style and element
const TAGS: [(u8, &str); 5] = [
    (BOLD, "b"),
    (ITALIC, "i"),
    (UNDERLINE, "u"),
    (STRIKE, "s"),
    (CODE, "code"),
];

fn escape(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;").replace('"', "&quot;")
}

/// A part of a text as HTML
pub fn write(text: &str, runs: &Runs, range: Range<usize>) -> String {
    let mut out = String::from("<meta charset=\"utf-8\">");
    let is_one = !text[range.clone()].contains('\n');
    let mut list = "";
    let mut start = range.start;
    for line in text[range.clone()].split('\n') {
        let end = start + line.len();
        let paragraph_end = text[end..].find('\n').map_or(text.len(), |i| end + i);
        let block = match is_one {
            true => Block::Plain,
            false => runs.at(paragraph_end).block,
        };
        let new_list = match block {
            Block::Bullet => "ul",
            Block::Number => "ol",
            _ => "",
        };
        if new_list != list {
            if !list.is_empty() {
                write!(out, "</{list}>").ok();
            }
            if !new_list.is_empty() {
                write!(out, "<{new_list}>").ok();
            }
            list = new_list;
        }
        let tag = match block {
            Block::Heading(1) => "h1",
            Block::Heading(2) => "h2",
            Block::Heading(_) => "h3",
            Block::Bullet | Block::Number => "li",
            Block::Quote => "blockquote",
            Block::Code => "pre",
            Block::Plain if is_one => "span",
            Block::Plain => "p",
        };
        write!(out, "<{tag}>").ok();
        // One can't see spaces at the start in HTML, and several are like one, but not in `pre`.
        let mut is_after_space = block != Block::Code;
        for (part, look) in runs.within(start..end) {
            let tags = TAGS.iter().filter(|(style, _)| look.styles & style != 0);
            let tags: Vec<&str> = tags.map(|(_, tag)| *tag).collect();
            if let Some(link) = &look.link {
                write!(out, "<a href=\"{}\">", escape(link)).ok();
            }
            out.extend(tags.iter().map(|t| format!("<{t}>")));
            for c in text[part].chars() {
                match c {
                    ' ' if is_after_space => out.push_str("&nbsp;"),
                    c => out.push_str(&escape(c.encode_utf8(&mut [0; 4]))),
                }
                is_after_space = c == ' ' && block != Block::Code;
            }
            out.extend(tags.iter().rev().map(|t| format!("</{t}>")));
            if look.link.is_some() {
                out.push_str("</a>");
            }
        }
        if line.is_empty() {
            out.push_str("<br>");
        }
        write!(out, "</{tag}>").ok();
        start = end + 1;
    }
    if !list.is_empty() {
        write!(out, "</{list}>").ok();
    }
    out
}

/// What was pasted
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pasted {
    pub text: String,
    /// For the text only
    pub runs: Vec<Run>,
    /// Of the last paragraph
    pub block: Block,
}

#[derive(Default)]
struct Reader {
    out: Pasted,
    /// Elements that are open, and what was before each
    open: Vec<(String, Look, Block)>,
    look: Look,
    block: Block,
    /// Something ended, so what comes next starts a new paragraph.
    is_ended: bool,
    has_space: bool,
}

/// Elements that are paragraphs, or have some
fn is_block(tag: &str) -> bool {
    let all = "p div h1 h2 h3 h4 h5 h6 li ul ol blockquote pre table tr section article header footer \
               dl dt dd figure";
    all.split_whitespace().any(|t| t == tag)
}

impl Reader {
    fn end_paragraph(&mut self) {
        if self.is_ended {
            self.is_ended = false;
            self.out.text.push('\n');
            let block = self.out.block;
            self.out.runs.push((
                1,
                Look {
                    block,
                    ..Look::default()
                },
            ));
        }
    }

    fn push(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.end_paragraph();
        self.out.block = self.block;
        self.out.text.push_str(text);
        self.out.runs.push((text.len(), self.look.clone()));
    }

    fn text(&mut self, text: &str) {
        let text = unescape(text);
        if self.open.iter().any(|(t, ..)| t == "pre") {
            for (i, line) in text.split('\n').enumerate() {
                self.is_ended |= i > 0;
                self.push(line);
            }
            return;
        }
        // Spaces that aren't seen in HTML
        let mut out = String::new();
        for c in text.chars() {
            let is_space = matches!(c, ' ' | '\n' | '\t' | '\r');
            let is_start =
                self.is_ended && out.is_empty() || self.out.text.is_empty() && out.is_empty();
            if !is_space {
                out.push(if c == '\u{a0}' { ' ' } else { c });
            } else if !self.has_space && !is_start {
                out.push(' ');
            }
            self.has_space = is_space;
        }
        self.push(&out);
    }

    fn start(&mut self, tag: &str, attributes: &str) {
        let old = (tag.to_owned(), self.look.clone(), self.block);
        match tag {
            "br" => {
                self.end_paragraph();
                self.is_ended = true;
                self.out.block = self.block;
                self.has_space = true;
                return;
            }
            "img" | "meta" | "hr" | "link" | "input" | "wbr" | "col" => return,
            "b" | "strong" => self.look.styles |= BOLD,
            "i" | "em" | "cite" => self.look.styles |= ITALIC,
            "u" | "ins" => self.look.styles |= UNDERLINE,
            "s" | "del" | "strike" => self.look.styles |= STRIKE,
            "code" | "tt" | "kbd" | "samp" if self.block != Block::Code => {
                self.look.styles |= CODE;
            }
            "a" => self.look.link = attribute(attributes, "href").and_then(|l| clean_link(&l)),
            "h1" => self.block = Block::Heading(1),
            "h2" => self.block = Block::Heading(2),
            "h3" | "h4" | "h5" | "h6" => self.block = Block::Heading(3),
            "ul" => self.block = Block::Bullet,
            "ol" => self.block = Block::Number,
            "li" if self.block == Block::Plain => self.block = Block::Bullet,
            "blockquote" => self.block = Block::Quote,
            "pre" => self.block = Block::Code,
            _ => {}
        }
        // Many programs only say it like this.
        let style = attribute(attributes, "style")
            .unwrap_or_default()
            .to_lowercase();
        let style = style.replace(' ', "");
        let value = |name: &str| {
            let mut all = style.split(';').filter_map(|s| s.split_once(':'));
            all.find(|(n, _)| *n == name).map(|(_, v)| v)
        };
        match value("font-weight") {
            Some("bold" | "600" | "700" | "800" | "900") => self.look.styles |= BOLD,
            Some(_) => self.look.styles &= !BOLD,
            None => {}
        }
        if value("font-style") == Some("italic") {
            self.look.styles |= ITALIC;
        }
        if value("text-decoration").is_some_and(|v| v.contains("line-through")) {
            self.look.styles |= STRIKE;
        }
        if is_block(tag) {
            self.is_ended |= !self.out.text.is_empty();
        }
        self.open.push(old);
    }

    fn end(&mut self, tag: &str) {
        let Some(i) = self.open.iter().rposition(|(t, ..)| t == tag) else {
            return;
        };
        (_, self.look, self.block) = self.open[i].clone();
        self.open.truncate(i);
        if is_block(tag) {
            self.is_ended |= !self.out.text.is_empty();
        }
    }
}

fn attribute(attributes: &str, name: &str) -> Option<String> {
    let mut rest = attributes;
    while let Some((key, after)) = rest.split_once('=') {
        let after = after.trim_start();
        let (value, next) = match after.chars().next()? {
            quote @ ('"' | '\'') => after[1..].split_once(quote)?,
            _ => after.split_once(char::is_whitespace).unwrap_or((after, "")),
        };
        let key = key.split_whitespace().next_back().unwrap_or_default();
        if key.eq_ignore_ascii_case(name) {
            return Some(unescape(value));
        }
        rest = next;
    }
    None
}

fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let name = rest[1..]
            .split_once(';')
            .map(|(n, _)| n)
            .filter(|n| n.len() < 10);
        let number = |n: &str| match n.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => n.parse().ok(),
        };
        let c = name.and_then(|name| match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            "hellip" => Some('…'),
            "lsquo" => Some('‘'),
            "rsquo" => Some('’'),
            "ldquo" => Some('“'),
            "rdquo" => Some('”'),
            "bull" => Some('•'),
            _ => char::from_u32(number(name.strip_prefix('#')?)?),
        });
        match (c, name) {
            (Some(c), Some(name)) => {
                out.push(c);
                rest = &rest[name.len() + 2..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

pub fn read(html: &str) -> Pasted {
    // Windows says where the part is that was copied.
    let html = html
        .split_once("<!--StartFragment-->")
        .map_or(html, |(_, h)| h);
    let html = html
        .split_once("<!--EndFragment-->")
        .map_or(html, |(h, _)| h);
    let mut reader = Reader::default();
    let mut rest = html;
    while !rest.is_empty() {
        let Some(i) = rest.find('<') else {
            reader.text(rest);
            break;
        };
        reader.text(&rest[..i]);
        rest = &rest[i..];
        if rest.starts_with("<!--") {
            rest = rest.split_once("-->").map_or("", |(_, r)| r);
            continue;
        }
        // Something else than an element
        if !rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
        {
            reader.text("&lt;");
            rest = &rest[1..];
            continue;
        }
        let Some((tag, after)) = rest[1..].split_once('>') else {
            break;
        };
        rest = after;
        let is_end = tag.starts_with('/');
        let tag = tag.trim_matches('/');
        let (name, attributes) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        let name = name.to_ascii_lowercase();
        // What isn't text
        if !is_end && matches!(name.as_str(), "script" | "style" | "head" | "title" | "svg") {
            let end = format!("</{name}");
            let at = rest.to_ascii_lowercase().find(&end);
            rest = at.map_or("", |i| &rest[i..]);
            continue;
        }
        match is_end {
            true => reader.end(&name),
            false => reader.start(&name, attributes),
        }
    }
    reader.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(html: &str, text: &str, spans: &str, paragraphs: &str) {
        let pasted = read(html);
        assert_eq!(pasted.text, text);
        assert_eq!(crate::rich::length(&pasted.runs), text.len());
        let mut runs = Runs::plain(text.len());
        runs.replace(0..text.len(), &pasted.runs);
        runs.set_block(text.len(), pasted.block);
        assert_eq!(runs.to_props(text), (spans.into(), paragraphs.into()));
    }

    #[test]
    fn reading() {
        check(
            "<html><head><title>x</title></head><body>\n <h1>A &amp; B</h1>\n<p>one <b>two\n <i>three</i></b></p>",
            "A & B\none two three",
            "10-14 bold, 14-19 bold italic",
            "0 heading-1",
        );
        check(
            "<ul><li>a</li>\n<li><a href='https://x.org/?a=1&amp;b=2'>b</a></li></ul><p>c<br>d</p>",
            "a\nb\nc\nd",
            "2-3 link=https://x.org/?a=1&b=2",
            "0 bullet, 1 bullet",
        );
        check(
            "<pre>a\n  <b>b</b></pre>",
            "a\n  b",
            "4-5 bold",
            "0 code, 1 code",
        );
        check(
            "<span style=\"font-weight: 700; color: red\">x</span> < 3 &unknown; &#8364;",
            "x < 3 &unknown; €",
            "0-1 bold",
            "",
        );
        check(
            "<a href=\"javascript:alert(1)\">x</a><script>y</script",
            "x",
            "",
            "",
        );
        check("<b", "", "", "");
    }

    #[test]
    fn there_and_back() {
        let text = "Title\none  <two>\nthree\nfour\n\nfive";
        let spans = "6-9 bold, 11-16 italic code, 23-27 link=https://a.b/?c=\"d\"&e";
        let paragraphs = "0 heading-2, 2 bullet, 3 number, 5 quote";
        let runs = Runs::parse(text, spans, paragraphs);
        let html = write(text, &runs, 0..text.len());
        check(&html, text, spans, paragraphs);
        // Spaces stay as they are.
        for (text, paragraphs) in [
            (" two", ""),
            (" ", ""),
            ("a   b", ""),
            ("  a\n  b", ""),
            ("if x:\n    y", "0 code, 1 code"),
        ] {
            let runs = Runs::parse(text, "", paragraphs);
            check(&write(text, &runs, 0..text.len()), text, "", paragraphs);
        }
        // A part of one paragraph doesn't take along what kind that is.
        assert_eq!(
            write(text, &runs, 1..3),
            "<meta charset=\"utf-8\"><span>it</span>"
        );
    }
}
