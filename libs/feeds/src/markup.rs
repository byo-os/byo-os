//! XML and HTML as a tree, also if it is broken: tags that nobody closes, wrong ones, `&` alone and so on.
//!
//! Names are in lower case. Those of XML with a namespace that we know have the usual prefix, whatever the file calls it, such
//! as `itunes:image`, `dc:creator` or `atom:link`. Entities that a file defines itself aren't expanded.

use std::borrow::Cow;

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};

use crate::entities;

/// Tags in more than that many others are left out, but not what is in them.
const DEEPEST: usize = 200;
/// After that many tags and texts, the rest isn't read.
const MOST_NODES: usize = 3_000_000;
const MOST_ATTRIBUTES: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Xml,
    Html,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Element(Element),
    Text(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Element {
    pub fn get(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }

    /// An attribute that says something
    pub fn value(&self, name: &str) -> Option<&str> {
        self.get(name).map(str::trim).filter(|v| !v.is_empty())
    }

    /// The elements right in it
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    /// Those with this name
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.elements().filter(move |e| e.name == name)
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name == name)
    }

    /// The first one with this name anywhere in it
    pub fn find(&self, name: &str) -> Option<&Element> {
        self.elements().find_map(|e| match e.name == name {
            true => Some(e),
            false => e.find(name),
        })
    }

    /// Everything in it, from the first to the last one
    pub fn each<'a>(&'a self, f: &mut impl FnMut(&'a Element)) {
        for element in self.elements() {
            f(element);
            element.each(f);
        }
    }

    /// All text in it, as it is written
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.add_text(&mut out);
        out
    }

    fn add_text(&self, out: &mut String) {
        for node in &self.children {
            match node {
                Node::Text(text) => *out += text,
                Node::Element(e) => e.add_text(out),
            }
        }
    }

    /// The text of a child, without spaces around it, unless there is none
    pub fn text_of(&self, name: &str) -> Option<String> {
        let text = self.child(name)?.text();
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// What is in it, as HTML. If it has no tags, it is the text as it is, which can be HTML itself.
    pub fn html(&self) -> String {
        match self.elements().next() {
            None => self.text(),
            Some(_) => self.inside(),
        }
    }

    /// What is in it with all tags, and with `&lt;` and so on for the text
    pub fn inside(&self) -> String {
        let mut out = String::new();
        self.write_inside(&mut out);
        out
    }

    fn write_inside(&self, out: &mut String) {
        let is_raw = matches!(self.name.as_str(), "script" | "style");
        for node in &self.children {
            match node {
                Node::Text(text) if is_raw => *out += text,
                Node::Text(text) => *out += &entities::escape(text),
                Node::Element(e) => e.write(out),
            }
        }
    }

    pub fn write(&self, out: &mut String) {
        *out += &format!("<{}", self.name);
        for (name, value) in &self.attributes {
            *out += &format!(" {name}=\"{}\"", entities::escape(value));
        }
        out.push('>');
        // In broken XML, there can be something in a `<br>` that nobody has closed.
        self.write_inside(out);
        if !is_void(&self.name) {
            *out += &format!("</{}>", self.name);
        }
    }
}

/// These have nothing in them in HTML, and no end.
pub fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// Names in the usual form. Without a prefix are those that are the main one of a file.
fn known(space: &str) -> Option<&'static str> {
    let space = space
        .trim()
        .trim_end_matches(['/', '#'])
        .to_ascii_lowercase();
    let space = space
        .split_once("://")
        .map_or(space.as_str(), |(_, rest)| rest);
    Some(match space {
        "www.w3.org/2005/atom" | "purl.org/atom/ns" => "atom",
        "www.itunes.com/dtds/podcast-1.0.dtd" => "itunes",
        "podcastindex.org/namespace/1.0" => "podcast",
        "search.yahoo.com/mrss" => "media",
        "purl.org/rss/1.0/modules/content" => "content",
        "purl.org/dc/elements/1.1" => "dc",
        "purl.org/dc/terms" => "dcterms",
        "purl.org/rss/1.0/modules/syndication" => "sy",
        "www.w3.org/1999/02/22-rdf-syntax-ns" => "rdf",
        "www.w3.org/1999/xlink" => "xlink",
        "www.idpf.org/2007/ops" => "epub",
        "podlove.org/simple-chapters" => "psc",
        "purl.org/rss/1.0"
        | "www.w3.org/1999/xhtml"
        | "www.w3.org/2000/svg"
        | "www.idpf.org/2007/opf" => "",
        "www.daisy.org/z3986/2005/ncx" | "urn:oasis:names:tc:opendocument:xmlns:container" => "",
        _ if space.contains("podcastindex-org/podcast-namespace") => "podcast",
        _ => return None,
    })
}

/// What prefixes mean in one element and all in it
type Spaces = Vec<(String, &'static str)>;

struct Open {
    element: Element,
    /// How it is called in the file, for finding its end
    written: String,
    /// How many names of spaces there were before it
    spaces: usize,
}

struct Reader<'a> {
    rest: &'a str,
    language: Language,
    open: Vec<Open>,
    spaces: Spaces,
    /// How many tags and texts there were
    nodes: usize,
    has_doctype: bool,
}

/// The tree of a file. What is at the top is in an element without a name.
pub fn parse(text: &str, language: Language) -> Element {
    let mut reader = Reader {
        rest: text,
        language,
        open: vec![Open {
            element: Element::default(),
            written: String::new(),
            spaces: 0,
        }],
        spaces: Vec::new(),
        nodes: 0,
        has_doctype: false,
    };
    while !reader.rest.is_empty() && reader.nodes < MOST_NODES {
        reader.step();
    }
    while reader.open.len() > 1 {
        reader.close_last();
    }
    reader.open.pop().map(|o| o.element).unwrap_or_default()
}

pub fn html(text: &str) -> Element {
    parse(text, Language::Html)
}

pub fn xml(text: &str) -> Element {
    parse(text, Language::Xml)
}

impl<'a> Reader<'a> {
    fn step(&mut self) {
        let rest = self.rest;
        let Some(at) = rest.find('<') else {
            self.text(&entities::decode(rest));
            self.rest = "";
            return;
        };
        if at > 0 {
            self.text(&entities::decode(&rest[..at]));
        }
        let rest = &rest[at..];
        self.rest = rest;
        if let Some(inside) = rest.strip_prefix("<!--") {
            // Those of HTML also end with `--!>`, which is so rare that nobody will miss it.
            self.rest = inside.split_once("-->").map_or("", |(_, after)| after);
        } else if let Some(inside) = rest.strip_prefix("<![CDATA[") {
            let (text, after) = inside.split_once("]]>").unwrap_or((inside, ""));
            self.text(text);
            self.rest = after;
        } else if rest.starts_with("<!") && !self.has_doctype {
            self.has_doctype = true;
            self.rest = &rest[end_of_doctype(rest)..];
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            self.rest = rest.split_once('>').map_or("", |(_, after)| after);
        } else if let Some(inside) = rest.strip_prefix("</") {
            let end = inside.find('>').unwrap_or(inside.len());
            let name = inside[..end].trim().to_ascii_lowercase();
            self.rest = inside.get(end + 1..).unwrap_or("");
            self.end(&name);
        } else if rest[1..].starts_with(|c: char| c.is_alphabetic() || c == '_') {
            self.start();
        } else {
            self.text("<");
            self.rest = &rest[1..];
        }
    }

    fn top(&mut self) -> &mut Element {
        let last = self.open.len() - 1;
        &mut self.open[last].element
    }

    fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(Node::Text(before)) = self.top().children.last_mut() {
            *before += text;
            return;
        }
        self.nodes += 1;
        self.top().children.push(Node::Text(text.to_owned()));
    }

    fn close_last(&mut self) {
        if self.open.len() < 2 {
            return;
        }
        if let Some(open) = self.open.pop() {
            self.spaces.truncate(open.spaces);
            self.top().children.push(Node::Element(open.element));
        }
    }

    fn end(&mut self, name: &str) {
        if self.language == Language::Html {
            match name {
                "br" => {
                    return self.top().children.push(Node::Element(Element {
                        name: "br".into(),
                        ..Element::default()
                    }));
                }
                // An end without a beginning stands for an empty one, which nobody needs.
                _ if is_void(name) => return,
                _ => {}
            }
        }
        // The end of a cell doesn't end what is around the table, and so on.
        let is_wall = |o: &Open| {
            self.language == Language::Html
                && matches!(o.written.as_str(), "table" | "td" | "th")
                && !matches!(
                    name,
                    "table" | "tr" | "td" | "th" | "tbody" | "thead" | "tfoot" | "body" | "html"
                )
        };
        let mut found = None;
        for (i, open) in self.open.iter().enumerate().skip(1).rev() {
            if open.written == name {
                found = Some(i);
                break;
            }
            if is_wall(open) {
                break;
            }
        }
        let Some(at) = found else {
            return;
        };
        while self.open.len() > at {
            self.close_last();
        }
    }

    /// What a new element ends by itself in HTML: `<li>` the one before, and so on
    fn make_room(&mut self, name: &str) {
        let (ends, until): (&[&str], &[&str]) = match name {
            "li" => (&["li"], &["ul", "ol", "menu"]),
            "dt" | "dd" => (&["dt", "dd"], &["dl"]),
            "tr" => (&["tr"], &["table"]),
            "td" | "th" => (&["td", "th"], &["tr", "table"]),
            "tbody" | "thead" | "tfoot" => (&["tbody", "thead", "tfoot"], &["table"]),
            "option" => (&["option"], &["select"]),
            "rt" | "rp" => (&["rt", "rp"], &["ruby"]),
            "body" => (&["head"], &[]),
            _ if is_block(name) => (&["p"], &["td", "th", "table", "button", "object"]),
            _ => return,
        };
        for i in (1..self.open.len()).rev() {
            let written = self.open[i].written.as_str();
            if ends.contains(&written) {
                while self.open.len() > i {
                    self.close_last();
                }
                return;
            }
            if until.contains(&written) {
                return;
            }
        }
    }

    fn start(&mut self) {
        let rest = &self.rest[1..];
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '>' | '/' | '<'));
        let end = end.unwrap_or(rest.len());
        let written = rest[..end].to_ascii_lowercase();
        let (attributes, is_closed, after) = attributes(&rest[end..]);
        self.rest = after;
        self.nodes += 1;
        let is_html = self.language == Language::Html;
        if is_html {
            self.make_room(&written);
        }
        let spaces = self.spaces.len();
        let mut element = Element {
            name: written.clone(),
            attributes,
            children: Vec::new(),
        };
        if !is_html {
            self.name(&mut element);
        }
        let is_raw = is_html
            && matches!(
                written.as_str(),
                "script" | "style" | "title" | "textarea" | "xmp"
            );
        if is_raw {
            let (text, after) = raw(self.rest, &written);
            let text = match matches!(written.as_str(), "title" | "textarea") {
                true => entities::decode(text),
                false => text.to_owned(),
            };
            self.rest = after;
            element.children.push(Node::Text(text));
            self.top().children.push(Node::Element(element));
            return;
        }
        // In HTML, the slash means nothing.
        if is_closed && !is_html || is_html && is_void(&written) {
            self.spaces.truncate(spaces);
            self.top().children.push(Node::Element(element));
            return;
        }
        if self.open.len() > DEEPEST {
            self.spaces.truncate(spaces);
            return;
        }
        self.open.push(Open {
            element,
            written,
            spaces,
        });
    }

    /// Give it and its attributes the names that we know.
    fn name(&mut self, element: &mut Element) {
        for (name, value) in &element.attributes {
            let prefix = match name.strip_prefix("xmlns:") {
                Some(prefix) => prefix,
                None if name == "xmlns" => "",
                None => continue,
            };
            // The main one of an unknown language is as good as none.
            let space = known(value).or(prefix.is_empty().then_some(""));
            if let Some(space) = space {
                self.spaces.push((prefix.to_owned(), space));
            }
        }
        element
            .attributes
            .retain(|(name, _)| !name.starts_with("xmlns"));
        let find = |prefix: &str| {
            let found = self.spaces.iter().rev().find(|(p, _)| p == prefix);
            found.map(|(_, space)| *space)
        };
        let usual = |name: &str, is_attribute: bool| {
            let (prefix, local) = name.split_once(':').unwrap_or(("", name));
            // Attributes without a prefix have no space.
            if prefix.is_empty() && is_attribute {
                return None;
            }
            match find(prefix)? {
                "" => Some(local.to_owned()),
                space => Some(format!("{space}:{local}")),
            }
        };
        if let Some(name) = usual(&element.name, false) {
            element.name = name;
        }
        for (name, _) in &mut element.attributes {
            if let Some(new) = usual(name, true) {
                *name = new;
            }
        }
    }
}

/// These end a paragraph.
pub fn is_block(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "center"
            | "details"
            | "div"
            | "dl"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "ul"
    )
}

/// What is up to the end tag, and what comes after that
fn raw<'a>(text: &'a str, name: &str) -> (&'a str, &'a str) {
    let bytes = text.as_bytes();
    let is_end = |at: usize| {
        let after = bytes.get(at + 2..at + 2 + name.len());
        bytes[at..].starts_with(b"</")
            && after.is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes()))
    };
    match (0..bytes.len()).find(|at| bytes[*at] == b'<' && is_end(*at)) {
        Some(at) => {
            let after = text[at..].find('>').map_or("", |end| &text[at + end + 1..]);
            (&text[..at], after)
        }
        None => (text, ""),
    }
}

/// Where `<!DOCTYPE …>` ends. It can have more of them in `[]`.
fn end_of_doctype(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0;
    let mut quote = None;
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        match (quote, *byte) {
            (Some(q), byte) if q == byte => quote = None,
            (Some(_), _) => {}
            (None, b'<') if bytes[at..].starts_with(b"<!--") => match text[at..].find("-->") {
                Some(end) => at += end + 2,
                None => break,
            },
            (None, b'[') => depth += 1,
            (None, b']') => depth -= 1,
            (None, byte @ (b'"' | b'\'')) => quote = Some(byte),
            (None, b'>') if depth <= 0 => return at + 1,
            _ => {}
        }
        at += 1;
    }
    text.find('>').map_or(text.len(), |at| at + 1)
}

/// The attributes of a tag, whether it ends with `/>`, and what comes after it
fn attributes(text: &str) -> (Vec<(String, String)>, bool, &str) {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut rest = text;
    let mut is_closed = false;
    loop {
        rest = rest.trim_start();
        let Some(first) = rest.chars().next() else {
            return (found, is_closed, rest);
        };
        match first {
            '>' => return (found, is_closed, &rest[1..]),
            '/' => {
                is_closed = true;
                rest = &rest[1..];
                continue;
            }
            // Nobody has ended this tag.
            '<' => return (found, is_closed, rest),
            _ => is_closed = false,
        }
        let is_end = |c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/' | '<');
        let end = rest.find(is_end).unwrap_or(rest.len());
        let (name, after) = match end {
            // Something like `="x"` without a name
            0 => ("", rest),
            _ => rest.split_at(end),
        };
        let value;
        match after.trim_start().strip_prefix('=') {
            Some(after) => {
                let after = after.trim_start();
                let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''));
                let (text, next) = match quote {
                    Some(q) => match after[1..].split_once(q) {
                        Some(parts) => parts,
                        // It has no end, so take what is up to that of the tag.
                        None => {
                            after[1..].split_at(after[1..].find('>').unwrap_or(after.len() - 1))
                        }
                    },
                    None => {
                        let end = after.find(|c: char| c.is_whitespace() || c == '>');
                        after.split_at(end.unwrap_or(after.len()))
                    }
                };
                value = entities::decode(text);
                rest = next;
            }
            None => {
                value = String::new();
                rest = after;
            }
        }
        let name = name.to_ascii_lowercase();
        let is_new = !name.is_empty() && found.iter().all(|(n, _)| *n != name);
        if is_new && found.len() < MOST_ATTRIBUTES {
            found.push((name, value));
        }
    }
}

/// The text of a file, whatever its letters are written in. `kind` is the `Content-Type` of the server, if there is one.
pub fn text_of<'a>(data: &'a [u8], kind: &str) -> Cow<'a, str> {
    if let Some((encoding, skip)) = Encoding::for_bom(data) {
        return encoding.decode_without_bom_handling(&data[skip..]).0;
    }
    let head = String::from_utf8_lossy(&data[..data.len().min(2048)]).to_ascii_lowercase();
    // Before all, whether it is right: many say something else than what it is.
    if let Ok(text) = std::str::from_utf8(data) {
        // Those of Japan and China without a sign above 127
        let is_shifted = data.contains(&0x1b);
        if !is_shifted {
            return Cow::Borrowed(text);
        }
    }
    let label = |text: &str, before: &str| {
        let after = text
            .split_once(before)?
            .1
            .trim_start_matches([' ', '=', '"', '\'']);
        let end = after.find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_' | ':'));
        Encoding::for_label(&after.as_bytes()[..end.unwrap_or(after.len())])
    };
    let kind = kind.to_ascii_lowercase();
    let said = label(&kind, "charset")
        .or_else(|| label(head.split('>').next().unwrap_or_default(), "encoding"))
        .or_else(|| label(&head, "charset"));
    let encoding = match said {
        // It says so, but isn't. If only a few letters are wrong, the rest can still be read.
        Some(e) if e == UTF_8 => {
            let wrong = String::from_utf8_lossy(data).matches('\u{fffd}').count();
            let signs = data.iter().filter(|b| **b >= 0x80).count();
            if wrong * 4 > signs {
                WINDOWS_1252
            } else {
                UTF_8
            }
        }
        Some(encoding) => encoding,
        None if std::str::from_utf8(data).is_ok() => UTF_8,
        None => WINDOWS_1252,
    };
    encoding.decode_without_bom_handling(data).0
}

/// What is in these is nothing to read.
pub fn is_hidden(name: &str) -> bool {
    matches!(
        name,
        "script"
            | "style"
            | "head"
            | "title"
            | "template"
            | "noscript"
            | "svg"
            | "object"
            | "iframe"
            | "button"
            | "select"
            | "audio"
            | "video"
            | "canvas"
            | "math"
    )
}

/// One line of plain text from HTML or plain text, up to `most` characters. If it is longer, it ends with “…”.
pub fn excerpt(text: &str, most: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    // A long page needs time, and nobody sees its end.
    let part = &text[..text.floor_char_boundary(most.saturating_mul(40).max(4000))];
    let is_whole = add_line(&html(part), &mut out, &mut count, most);
    let line = out.trim_end();
    match is_whole {
        true => line.to_owned(),
        false => format!("{}…", line.trim_end_matches([',', ';', ':', '.', ' '])),
    }
}

fn add_line(element: &Element, out: &mut String, count: &mut usize, most: usize) -> bool {
    for node in &element.children {
        match node {
            Node::Text(text) => {
                for c in text.chars() {
                    let is_space = c.is_whitespace() || c == '\u{a0}';
                    if is_space && (out.is_empty() || out.ends_with(' '))
                        || c.is_control() && !is_space
                    {
                        continue;
                    }
                    if *count == most {
                        return false;
                    }
                    out.push(if is_space { ' ' } else { c });
                    *count += 1;
                }
            }
            Node::Element(e) if is_hidden(&e.name) => {}
            Node::Element(e) => {
                let is_line = is_block(&e.name)
                    || matches!(e.name.as_str(), "br" | "li" | "tr" | "td" | "dt" | "dd");
                let add = |out: &mut String| {
                    if is_line && !out.is_empty() && !out.ends_with(' ') {
                        out.push(' ');
                    }
                };
                add(out);
                if !add_line(e, out, count, most) {
                    return false;
                }
                add(out);
            }
        }
    }
    true
}

/// A title or name, which can have tags and `&amp;` in it, although it shouldn't: one line of plain text
pub fn line(text: &str) -> String {
    let text = &text[..text.floor_char_boundary(crate::LONGEST_LINE)];
    // `a < b` and `<3` aren't tags, and neither is `<T>` if nothing else is left.
    let plain = match text.contains(['<', '&']) {
        true => html(text).text(),
        false => text.to_owned(),
    };
    let from = if plain.trim().is_empty() {
        text
    } else {
        &plain
    };
    from.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn again(text: &str) -> String {
        html(text).inside()
    }

    #[test]
    fn broken_pages() {
        assert_eq!(
            again("<P>one<p>two<br>x</br><b>y"),
            "<p>one</p><p>two<br>x<br><b>y</b></p>"
        );
        assert_eq!(
            again("<ul><li>a<li>b<ul><li>c</ul><li>d</ul>"),
            "<ul><li>a</li><li>b<ul><li>c</li></ul></li><li>d</li></ul>"
        );
        assert_eq!(
            again("a < b & c <3 </nothing> d"),
            "a &lt; b &amp; c &lt;3  d"
        );
        assert_eq!(
            again("<a href=x title='a\"b' hidden>y</a>"),
            "<a href=\"x\" title=\"a&quot;b\" hidden=\"\">y</a>"
        );
        assert_eq!(
            again("<script>if (a < b) '<p>'</script>c"),
            "<script>if (a < b) '<p>'</script>c"
        );
        assert_eq!(again("<!-- <p> -->a<!-- b"), "a");
        assert_eq!(
            again("<table><tr><td>a</div><td>b</table>c"),
            "<table><tr><td>a</td><td>b</td></tr></table>c"
        );
        assert_eq!(
            again("<img src=\"a.png\"/><a href=https://a.org/>x</a>"),
            "<img src=\"a.png\"><a href=\"https://a.org/\">x</a>"
        );
        // None of these may take forever or end us.
        for text in [
            "<",
            "<a",
            "<a b",
            "<a b=",
            "<a b='",
            "</",
            "<!",
            "<![CDATA[",
            "&",
            "<a =\"x\">",
            "<ä>",
        ] {
            again(text);
        }
        let deep = "<div>".repeat(100_000) + "x";
        assert_eq!(html(&deep).text(), "x");
    }

    #[test]
    fn names_of_xml() {
        let root = xml(
            "<?xml version='1.0'?><!DOCTYPE x [<!ENTITY a \"aa>\"> <!-- it's -->]>\
             <a:feed xmlns:a='http://www.w3.org/2005/Atom' xmlns:i='http://www.itunes.com/dtds/podcast-1.0.dtd'>\
             <a:Title>x &a; <![CDATA[<b>&amp;]]></a:Title><i:image href='y'/>\
             <div xmlns='http://www.w3.org/1999/xhtml'>z</div><itunes:x/></a:feed>",
        );
        let feed = root.child("atom:feed").unwrap();
        assert_eq!(feed.text_of("atom:title").unwrap(), "x &a; <b>&amp;");
        assert_eq!(feed.child("itunes:image").unwrap().get("href"), Some("y"));
        assert!(feed.child("div").is_some() && feed.child("itunes:x").is_some());
    }

    #[test]
    fn letters() {
        assert_eq!(text_of("\u{feff}ä".as_bytes(), ""), "ä");
        assert_eq!(
            text_of(b"<?xml version='1.0' encoding='ISO-8859-1'?>\xe4", ""),
            "<?xml version='1.0' encoding='ISO-8859-1'?>ä"
        );
        assert_eq!(text_of(b"\xe4 \x93", "text/html"), "ä “");
        assert_eq!(text_of(b"\x82\xa0", "text/xml; charset=Shift_JIS"), "あ");
        assert_eq!(text_of(b"\xff\xfea\0", ""), "a");
        // The server is wrong.
        assert_eq!(text_of("ä".as_bytes(), "text/xml; charset=iso-8859-1"), "ä");
        assert_eq!(
            text_of(b"<meta charset=\"utf-8\">\xe4", ""),
            "<meta charset=\"utf-8\">ä"
        );
    }

    #[test]
    fn lines() {
        assert_eq!(
            excerpt(
                "<p>One\n two</p><p>three<br>four</p><script>x</script>",
                100
            ),
            "One two three four"
        );
        assert_eq!(excerpt("One, two, three", 4), "One…");
        assert_eq!(excerpt("<ul><li>a</li><li>b</li></ul>", 100), "a b");
        assert_eq!(
            line(" A <b>bold</b>\n &amp; new title "),
            "A bold & new title"
        );
        assert_eq!(line("1 < 2"), "1 < 2");
        assert_eq!(line("<br>"), "<br>");
    }
}
