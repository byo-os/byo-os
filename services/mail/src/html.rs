//! HTML in mail, as text, for those who can't or don't want to see it, for searching, and for answers.
//!
//! This only reads it. What is shown as a page is up to `byo-webview`, which takes everything out that
//! could do something.

use crate::codec;

/// More than that isn't shown as text.
const LONGEST: usize = 1 << 20;

/// Quotes in quotes in quotes …
const DEEPEST: usize = 8;

/// What is in these is nothing to read.
const SKIPPED: [&str; 9] = [
    "script", "style", "title", "head", "template", "noscript", "svg", "object", "iframe",
];

/// These begin a line, and end it.
const BLOCKS: [&str; 25] = [
    "address", "article", "aside", "body", "center", "dd", "div", "dl", "dt", "fieldset", "figure",
    "footer", "form", "header", "html", "li", "main", "nav", "ol", "pre", "section", "table",
    "tbody", "tr", "ul",
];

/// These also have an empty line around them.
const PARAGRAPHS: [&str; 8] = ["p", "h1", "h2", "h3", "h4", "h5", "h6", "blockquote"];

const ENTITIES: [(&str, char); 40] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
    ("copy", '©'),
    ("reg", '®'),
    ("trade", '™'),
    ("hellip", '…'),
    ("ndash", '–'),
    ("mdash", '—'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("sbquo", '‚'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("bdquo", '„'),
    ("laquo", '«'),
    ("raquo", '»'),
    ("bull", '•'),
    ("middot", '·'),
    ("euro", '€'),
    ("pound", '£'),
    ("yen", '¥'),
    ("cent", '¢'),
    ("sect", '§'),
    ("deg", '°'),
    ("times", '×'),
    ("rarr", '→'),
    ("larr", '←'),
    ("auml", 'ä'),
    ("ouml", 'ö'),
    ("uuml", 'ü'),
    ("Auml", 'Ä'),
    ("Ouml", 'Ö'),
    ("Uuml", 'Ü'),
    ("szlig", 'ß'),
    ("eacute", 'é'),
    ("egrave", 'è'),
];

/// Text with `&amp;` and so on
fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        let inside = &rest[at + 1..];
        let window = &inside[..inside.floor_char_boundary(12)];
        let end = window
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '#')
            .unwrap_or(window.len());
        let name = &window[..end];
        let sign = match name.strip_prefix('#') {
            Some(number) => {
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => number.parse(),
                };
                code.ok().and_then(char::from_u32)
            }
            None => ENTITIES.iter().find(|(n, _)| *n == name).map(|(_, c)| *c),
        };
        match sign {
            Some(sign) => {
                out.push(sign);
                let after = &inside[end..];
                rest = after.strip_prefix(';').unwrap_or(after);
            }
            None => {
                out.push('&');
                rest = inside;
            }
        }
    }
    out + rest
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Plain text as a part of a page
pub fn from_text(text: &str) -> String {
    format!(
        "<div style=\"white-space:pre-wrap\">{}</div>",
        escape(text.trim_end())
    )
}

/// Where a tag ends, which isn't in a value in quotes
fn end_of_tag(text: &str) -> Option<usize> {
    let mut quote = None;
    let mut before = ' ';
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => {}
            // Elsewhere, it is an ordinary letter.
            (None, '"' | '\'') if before == '=' => quote = Some(c),
            (None, '>') => return Some(i),
            _ => {}
        }
        if !c.is_whitespace() {
            before = c;
        }
    }
    // Without the end of the quotes, it ends where it seems to.
    text.find('>')
}

/// The value of an attribute, from what is between the name of a tag and its end
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            return None;
        }
        // Something has to be taken each time, or this would go on forever.
        let first = rest.chars().next().map_or(0, char::len_utf8);
        let end = rest[first..].find(|c: char| c.is_whitespace() || matches!(c, '=' | '/'));
        let end = end.map_or(rest.len(), |e| e + first);
        let (key, after) = rest.split_at(end);
        let Some(value) = after.trim_start().strip_prefix('=') else {
            rest = after;
            continue;
        };
        let value = value.trim_start();
        let (value, after) = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split_once(quote).unwrap_or((&value[1..], "")),
            _ => value.split_at(value.find(char::is_whitespace).unwrap_or(value.len())),
        };
        if key.eq_ignore_ascii_case(name) {
            return Some(decode(value));
        }
        rest = after;
    }
}

/// `text` from the first place where `what` is, in large or small letters
fn find(text: &str, what: &str) -> Option<usize> {
    let what = what.as_bytes();
    let mut windows = text.as_bytes().windows(what.len());
    windows.position(|w| w.eq_ignore_ascii_case(what))
}

#[derive(Default)]
struct Writer {
    out: String,
    quotes: usize,
    /// How many there were around the last letter
    quotes_before: usize,
    /// Line breaks before the next letter
    breaks: usize,
    has_space: bool,
    pre: usize,
    /// Links that aren't over, with where their text begins
    links: Vec<(String, usize)>,
}

impl Writer {
    fn end_line(&mut self, count: usize) {
        self.breaks = self.breaks.max(count);
        self.has_space = false;
    }

    /// Go to where the next letter is.
    fn begin(&mut self) {
        let is_first = self.out.is_empty();
        if self.breaks > 0 || is_first {
            let quotes = "> ".repeat(self.quotes.min(DEEPEST));
            for i in 0..self.breaks {
                if !is_first {
                    self.out.push('\n');
                    // Empty lines in a quote belong to it, but not those around it.
                    if i + 1 < self.breaks {
                        let both = self.quotes.min(self.quotes_before).min(DEEPEST);
                        self.out += "> ".repeat(both).trim_end();
                    }
                }
            }
            self.out += &quotes;
            self.quotes_before = self.quotes;
            self.breaks = 0;
        } else if self.has_space {
            self.out.push(' ');
        }
        self.has_space = false;
    }

    fn text(&mut self, text: &str) {
        for c in text.chars() {
            if self.out.len() > LONGEST {
                return;
            }
            match c {
                '\n' if self.pre > 0 => self.breaks += 1,
                ' ' | '\t' if self.pre > 0 => {
                    self.begin();
                    self.out.push(c);
                }
                _ if c.is_whitespace() => self.has_space = self.breaks == 0 && !self.out.is_empty(),
                _ if !codec::is_harmless(c) => {}
                _ => {
                    self.begin();
                    self.out.push(c);
                }
            }
        }
    }

    fn open(&mut self, name: &str, tag: &str) {
        match name {
            "br" => {
                self.breaks += 1;
                self.has_space = false;
            }
            "hr" => {
                self.end_line(1);
                self.text("———");
                self.end_line(1);
            }
            "td" | "th" => self.has_space = self.breaks == 0 && !self.out.is_empty(),
            "li" => {
                self.end_line(1);
                self.text("- ");
                self.has_space = true;
            }
            "img" => {
                let alt = attribute(tag, "alt").unwrap_or_default();
                if !alt.trim().is_empty() {
                    self.text(&alt);
                }
            }
            "a" => {
                let to = attribute(tag, "href").unwrap_or_default();
                self.links.push((codec::line(&to, 2000), self.out.len()));
            }
            _ if PARAGRAPHS.contains(&name) => self.end_line(2),
            _ if BLOCKS.contains(&name) => self.end_line(1),
            _ => {}
        }
        match name {
            "blockquote" => self.quotes += 1,
            "pre" => self.pre += 1,
            _ => {}
        }
    }

    fn close(&mut self, name: &str) {
        match name {
            "a" => {
                let Some((to, at)) = self.links.pop() else {
                    return;
                };
                let label = self.out.get(at..).unwrap_or_default().trim();
                let is_link = ["http://", "https://", "mailto:"]
                    .iter()
                    .any(|s| to.starts_with(s));
                let plain = to.trim_start_matches("mailto:").trim_end_matches('/');
                let is_same = label.trim_end_matches('/') == plain;
                if is_link && !label.is_empty() && !is_same {
                    self.has_space = true;
                    self.text(&format!("<{to}>"));
                }
            }
            "blockquote" => {
                self.end_line(2);
                self.quotes = self.quotes.saturating_sub(1);
            }
            "pre" => {
                self.end_line(1);
                self.pre = self.pre.saturating_sub(1);
            }
            _ if PARAGRAPHS.contains(&name) => self.end_line(2),
            _ if BLOCKS.contains(&name) => self.end_line(1),
            _ => {}
        }
    }
}

/// What one would read of a page
pub fn to_text(html: &str) -> String {
    let mut writer = Writer::default();
    // A head without an end is all there is in broken pages, so its content counts.
    let mut has_head = true;
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        writer.text(&decode(&rest[..at]));
        rest = &rest[at + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let is_close = rest.starts_with('/');
        let begins = rest.trim_start_matches('/');
        if !begins.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '!' | '?')) {
            // Only a sign
            writer.text("<");
            continue;
        }
        let Some(end) = end_of_tag(begins) else { break };
        let tag = &begins[..end];
        rest = &begins[end + 1..];
        let length = tag.find(|c: char| c.is_whitespace() || c == '/');
        let (name, tag) = tag.split_at(length.unwrap_or(tag.len()));
        let name = name.to_ascii_lowercase();
        if is_close {
            writer.close(&name);
        } else if SKIPPED.contains(&&*name) && !tag.ends_with('/') && (has_head || name != "head") {
            let close = format!("</{name}");
            let Some(at) = find(rest, &close) else {
                if name != "head" {
                    break;
                }
                has_head = false;
                continue;
            };
            rest = &rest[at + close.len()..];
            rest = rest.split_once('>').map_or("", |(_, after)| after);
        } else {
            writer.open(&name, tag);
        }
        if writer.out.len() > LONGEST {
            break;
        }
    }
    writer.text(&decode(rest));
    writer.out.trim_end().to_owned()
}

/// Put pictures that came along into a page, instead of their names. `find` has them as an address.
pub fn embed(html: &str, find: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = self::find(rest, "cid:") {
        out += &rest[..at];
        let name = &rest[at + 4..];
        let end = name
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '>' | '<' | ')'))
            .unwrap_or(name.len());
        let (name, after) = name.split_at(end);
        // Only where an address can be
        let is_address = out.ends_with(['"', '\'', '=', '(']);
        let found = is_address.then(|| {
            let id = String::from_utf8_lossy(&codec::decode_percent(&decode(name))).into_owned();
            find(&id)
        });
        match found.flatten() {
            Some(data) => out += &data,
            None => {
                out += "cid:";
                out += name;
            }
        }
        rest = after;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_as_text() {
        let all = [
            ("a<br>b<br/>c", "a\nb\nc"),
            ("<p>One\n two</p><p>Three</p>", "One two\n\nThree"),
            ("<div>a</div><div>b</div>", "a\nb"),
            ("<ul><li>x<li>y</ul>z", "- x\n- y\nz"),
            (
                "<head><title>T</title><style>p>a{}</style></head><body>B",
                "B",
            ),
            ("a<script>if (a<b) '</p>'</script>b", "ab"),
            (
                "<a href='https://x.org/a?b&amp;c'>here</a>.",
                "here <https://x.org/a?b&c>.",
            ),
            (
                "<a href=\"https://x.org/\">https://x.org</a>",
                "https://x.org",
            ),
            ("<a href=\"javascript:x\">here</a>", "here"),
            (
                "Hi<blockquote>a<p>b</blockquote>c",
                "Hi\n\n> a\n>\n> b\n\nc",
            ),
            ("<pre>a\n  b</pre>", "a\n  b"),
            (
                "1 < 2 &amp;&lt; &euro;&#8364;&#x41; &nothing; &",
                "1 < 2 &< €€A &nothing; &",
            ),
            ("<table><tr><td>a</td><td>b</td></tr><tr><td>c", "a b\nc"),
            ("<!-- <p>no --><b title=\"a>b\">yes</b>", "yes"),
            ("<p title='broken>text", "text"),
            ("a\u{200b}\u{202e}b", "ab"),
            ("", ""),
            ("<", "<"),
        ];
        for (html, wanted) in all {
            assert_eq!(to_text(html), wanted, "{html}");
        }
    }

    #[test]
    fn nothing_takes_long() {
        for part in [
            "<",
            "<a",
            "<a href=\"",
            "<blockquote>",
            "&",
            "<!--",
            "<b ='>",
            "<li>",
        ] {
            let _ = to_text(&part.repeat(20_000));
        }
    }

    #[test]
    fn pictures_that_came_along() {
        let find = |id: &str| (id == "a@b").then(|| "data:image/png;base64,AA".to_owned());
        let html = "<img src=\"cid:a@b\"><img src='CID:a%40b'><img src=cid:c>cid:a@b";
        assert_eq!(
            embed(html, find),
            "<img src=\"data:image/png;base64,AA\"><img src='data:image/png;base64,AA'>\
             <img src=cid:c>cid:a@b"
        );
    }
}
