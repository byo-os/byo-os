//! What a rich text field has, as HTML and as plain text: `value`, `spans` and `paragraphs`, as
//! `INPUT.md` describes them.

use std::ops::Range;

use crate::html::escape;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Block {
    #[default]
    Plain,
    Heading(u8),
    Bullet,
    Number,
    Quote,
    Code,
}

impl Block {
    fn from_name(name: &str) -> Self {
        match name {
            "heading-1" => Self::Heading(1),
            "heading-2" => Self::Heading(2),
            "heading-3" => Self::Heading(3),
            "bullet" => Self::Bullet,
            "number" => Self::Number,
            "quote" => Self::Quote,
            "code" => Self::Code,
            _ => Self::Plain,
        }
    }

    /// What is around several of them, and around each
    fn tags(self) -> (&'static str, &'static str) {
        match self {
            Self::Plain => ("", "div"),
            Self::Heading(1) => ("", "h1"),
            Self::Heading(2) => ("", "h2"),
            Self::Heading(_) => ("", "h3"),
            Self::Bullet => ("ul", "li"),
            Self::Number => ("ol", "li"),
            Self::Quote => ("blockquote type=\"cite\"", "div"),
            Self::Code => ("pre", ""),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Look {
    /// `b`, `i` and so on
    tags: Vec<&'static str>,
    link: Option<String>,
}

const STYLES: [(&str, &str); 5] = [
    ("bold", "b"),
    ("italic", "i"),
    ("underline", "u"),
    ("strike", "s"),
    ("code", "code"),
];

/// `3-6 bold` or `3`, and what comes after it
fn range(text: &str) -> Option<(Range<usize>, &str)> {
    let text = text.trim();
    let (range, rest) = text.split_once(' ').unwrap_or((text, ""));
    let (from, to) = range.split_once('-').unwrap_or((range, range));
    Some((from.parse().ok()?..to.parse().ok()?, rest.trim()))
}

pub struct Rich {
    letters: Vec<(char, usize)>,
    /// Which looks there are. Letters have the number of theirs. The first one is plain.
    looks: Vec<Look>,
    blocks: Vec<Block>,
}

impl Rich {
    pub fn new(text: &str, spans: &str, paragraphs: &str) -> Self {
        let mut letters: Vec<_> = text.chars().map(|c| (c, 0)).collect();
        let mut looks = vec![Look::default()];
        for span in spans.split(',') {
            let Some((range, names)) = range(span) else {
                continue;
            };
            let mut look = Look::default();
            for name in names.split(' ') {
                let style = STYLES.iter().find(|(n, _)| *n == name);
                look.tags.extend(style.map(|(_, tag)| *tag));
                if let Some(link) = name.strip_prefix("link=") {
                    let link = link.replace("%2C", ",");
                    let is_safe = ["http://", "https://", "mailto:"]
                        .iter()
                        .any(|s| link.starts_with(s));
                    look.link = is_safe.then_some(link);
                }
            }
            let end = range.end.min(letters.len());
            if range.start < end {
                letters[range.start..end]
                    .iter_mut()
                    .for_each(|l| l.1 = looks.len());
                looks.push(look);
            }
        }
        let mut blocks = vec![Block::Plain; text.split('\n').count()];
        for part in paragraphs.split(',') {
            let Some((range, name)) = range(part) else {
                continue;
            };
            // Here, the end belongs to it.
            let end = range.end.saturating_add(1).min(blocks.len());
            if range.start < end {
                blocks[range.start..end].fill(Block::from_name(name));
            }
        }
        Self {
            letters,
            looks,
            blocks,
        }
    }

    /// Whether there is anything that plain text doesn't have. Quotes are in both.
    pub fn is_plain(&self) -> bool {
        self.letters.iter().all(|l| l.1 == 0)
            && self
                .blocks
                .iter()
                .all(|b| matches!(b, Block::Plain | Block::Quote))
    }

    fn lines(&self) -> impl Iterator<Item = (Block, &[(char, usize)])> {
        let lines = self.letters.split(|l| l.0 == '\n');
        self.blocks.iter().copied().zip(lines)
    }

    fn line(&self, letters: &[(char, usize)], out: &mut String) {
        let mut rest = letters;
        while let Some((_, at)) = rest.first() {
            let count = rest.iter().take_while(|l| l.1 == *at).count();
            let text: String = rest[..count].iter().map(|l| l.0).collect();
            let look = &self.looks[*at];
            if let Some(link) = &look.link {
                *out += &format!("<a href=\"{}\">", escape(link));
            }
            for tag in &look.tags {
                *out += &format!("<{tag}>");
            }
            // Two spaces would be one.
            *out += &escape(&text).replace("  ", "&nbsp; ");
            for tag in look.tags.iter().rev() {
                *out += &format!("</{tag}>");
            }
            if look.link.is_some() {
                *out += "</a>";
            }
            rest = &rest[count..];
        }
    }

    pub fn to_html(&self) -> String {
        let mut out =
            String::from("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"></head><body>\n");
        let mut open = "";
        for (block, letters) in self.lines() {
            let (around, tag) = block.tags();
            if around != open {
                if !open.is_empty() {
                    out += &format!("</{}>\n", open.split(' ').next().unwrap_or(open));
                }
                if !around.is_empty() {
                    out += &format!("<{around}>\n");
                }
                open = around;
            }
            if tag.is_empty() {
                self.line(letters, &mut out);
                out.push('\n');
                continue;
            }
            out += &format!("<{tag}>");
            match letters.is_empty() {
                true => out += "<br>",
                false => self.line(letters, &mut out),
            }
            out += &format!("</{tag}>\n");
        }
        if !open.is_empty() {
            out += &format!("</{}>\n", open.split(' ').next().unwrap_or(open));
        }
        out + "</body></html>\n"
    }

    /// For those who only see text
    pub fn to_plain(&self) -> String {
        let mut out = Vec::new();
        let mut number = 0;
        for (block, letters) in self.lines() {
            let mut line = String::new();
            let mut rest = letters;
            while let Some((_, at)) = rest.first() {
                let count = rest.iter().take_while(|l| l.1 == *at).count();
                let text: String = rest[..count].iter().map(|l| l.0).collect();
                line += &text;
                let link = self.looks[*at].link.as_deref();
                let same = text.trim().trim_end_matches('/');
                let is_other =
                    |l: &&str| l.trim_start_matches("mailto:").trim_end_matches('/') != same;
                if let Some(link) = link.filter(is_other) {
                    line += &format!(" <{link}>");
                }
                rest = &rest[count..];
            }
            number = if block == Block::Number {
                number + 1
            } else {
                0
            };
            out.push(match block {
                Block::Bullet => format!("- {line}"),
                Block::Number => format!("{number}. {line}"),
                Block::Quote if line.is_empty() => ">".to_owned(),
                Block::Quote if line.starts_with('>') => format!(">{line}"),
                Block::Quote => format!("> {line}"),
                _ => line,
            });
        }
        out.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(rich: &Rich) -> String {
        let html = rich.to_html();
        let html = html.split_once("<body>\n").unwrap().1;
        html.split_once("</body>").unwrap().0.replace('\n', "")
    }

    #[test]
    fn both_ways() {
        let text = "Hi <you>\nbold it\na\nb\n\nx  y\nsee here";
        let spans = "9-13 bold, 14-16 italic underline, 31-35 link=https://x.org/?a%2Cb&c";
        let rich = Rich::new(text, spans, "0 heading-1, 2-3 number, 5 quote, 9 bullet, x");
        assert_eq!(
            body(&rich),
            "<h1>Hi &lt;you&gt;</h1><div><b>bold</b> <i><u>it</u></i></div>\
             <ol><li>a</li><li>b</li></ol><div><br></div>\
             <blockquote type=\"cite\"><div>x&nbsp; y</div></blockquote>\
             <div>see <a href=\"https://x.org/?a,b&amp;c\">here</a></div>"
        );
        assert_eq!(
            rich.to_plain(),
            "Hi <you>\nbold it\n1. a\n2. b\n\n> x  y\nsee here <https://x.org/?a,b&c>"
        );
        assert!(!rich.is_plain());
    }

    #[test]
    fn nothing_dangerous() {
        let rich = Rich::new(
            "a",
            "0-1 link=javascript:x, 5-2 bold, 0-999 code",
            "7-1 bullet",
        );
        assert_eq!(body(&rich), "<div><code>a</code></div>");
        assert!(Rich::new("a\nb", "", "0-1 quote").is_plain());
        assert_eq!(Rich::new("", "", "").to_plain(), "");
    }
}
