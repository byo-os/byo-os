//! Documents from someone who isn't trusted, such as mails.
//!
//! What the engine gets is written anew, from a list of what is harmless: tags, their attributes and styles. Everything
//! else is left out, so it doesn't matter whether the engine would do something with it. Links have a scheme of ours,
//! which the engine can't open, so it asks us about it. This is only one of the things in the way, see `WEBVIEW.md`.

use byo_kit::uri;

/// Links go there, with the address as `%20` and so on.
pub const LINK: &str = "byo-link:";

/// How deep things can be in each other
const DEEPEST: usize = 200;

/// Those that have no end
const EMPTY: [&str; 5] = ["br", "hr", "img", "col", "wbr"];

const TAGS: [&str; 71] = [
    "a",
    "abbr",
    "address",
    "article",
    "aside",
    "b",
    "bdi",
    "bdo",
    "big",
    "blockquote",
    "body",
    "br",
    "caption",
    "center",
    "cite",
    "code",
    "col",
    "colgroup",
    "dd",
    "del",
    "details",
    "dfn",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "font",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "main",
    "mark",
    "nav",
    "ol",
    "p",
    "pre",
    "q",
    "s",
    "samp",
    "section",
    "small",
    "span",
    "strike",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "time",
    "tr",
    "tt",
    "u",
    "ul",
];

/// These are left out with all that is in them, which is text up to their end, whatever it looks like.
const TEXTS: [&str; 8] = [
    "script", "title", "textarea", "iframe", "noembed", "noframes", "noscript", "xmp",
];

/// These as well, but there can be others of them inside.
const BLOCKS: [&str; 9] = [
    "svg", "math", "object", "template", "video", "audio", "canvas", "select", "applet",
];

const ATTRIBUTES: [&str; 28] = [
    "align",
    "alt",
    "bgcolor",
    "border",
    "cellpadding",
    "cellspacing",
    "class",
    "color",
    "colspan",
    "dir",
    "face",
    "height",
    "hspace",
    "id",
    "lang",
    "name",
    "noshade",
    "nowrap",
    "open",
    "role",
    "rowspan",
    "size",
    "start",
    "title",
    "type",
    "valign",
    "vspace",
    "width",
];

/// What the page can use at all, for the engine
const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; form-action 'none'; \
                      base-uri 'none'; frame-src 'none'; img-src data:";

/// How it looks if it doesn't say so
const STYLE: &str = "html{background:#fff;color:#000}\
                     body{margin:16px;font:14px/1.45 sans-serif;overflow-wrap:break-word}\
                     img{max-width:100%}pre{white-space:pre-wrap}";

#[derive(Debug, Clone, PartialEq)]
pub struct Clean {
    pub html: String,
    /// How many pictures of others were left out. Who has sent them would get to know that someone reads this.
    pub blocked: usize,
}

/// The part before a character, and what comes from there on
fn until(text: &str, find: impl Fn(char) -> bool) -> (&str, &str) {
    text.split_at(text.find(find).unwrap_or(text.len()))
}

/// What is after the first `end`, in whatever case, or nothing
fn after<'a>(text: &'a str, end: &str) -> &'a str {
    let bytes = text.as_bytes();
    let found = bytes
        .windows(end.len())
        .position(|w| w.eq_ignore_ascii_case(end.as_bytes()));
    // `end` is ASCII, so this is the start of a character.
    found.map_or("", |at| &text[at + end.len()..])
}

/// `&amp;` and so on. Those that aren't known stay as they are, and are only text then.
fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        rest = &rest[at..];
        let (name, after) = until(&rest[1..], |c| !c.is_ascii_alphanumeric() && c != '#');
        let char = match name.strip_prefix('#') {
            Some(number) => {
                let number = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => number.parse().ok(),
                };
                number.and_then(char::from_u32)
            }
            None if !after.starts_with(';') => None,
            None => match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                "colon" => Some(':'),
                "sol" => Some('/'),
                "Tab" => Some('\t'),
                "NewLine" => Some('\n'),
                _ => None,
            },
        };
        match char {
            Some(char) => {
                out.push(char);
                rest = after.strip_prefix(';').unwrap_or(after);
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// An address without what the engine would leave out as well
fn address(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn starts_with(text: &str, start: &str) -> bool {
    text.get(..start.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(start))
}

fn is_remote(url: &str) -> bool {
    starts_with(url, "http:") || starts_with(url, "https:")
}

/// The address of a link in a document, from what the engine calls it
pub fn link_of(url: &str) -> Option<String> {
    let encoded = starts_with(url, LINK).then(|| &url[LINK.len()..])?;
    let url = uri::decode(encoded);
    is_link(&url).then_some(url)
}

/// The same in a document that the app has made itself, so its links can be whatever it knows. They are only told to it.
pub fn own_link_of(url: &str) -> Option<String> {
    let encoded = starts_with(url, LINK).then(|| &url[LINK.len()..])?;
    Some(byo_kit::plain::line(&uri::decode(encoded), 4096)).filter(|url| !url.is_empty())
}

/// Whether it may be told to the app
fn is_link(url: &str) -> bool {
    ["http:", "https:", "mailto:", "tel:"]
        .iter()
        .any(|s| starts_with(url, s))
}

struct Cleaner {
    out: String,
    /// What was begun and not ended yet
    open: Vec<&'static str>,
    has_remote: bool,
    blocked: usize,
}

impl Cleaner {
    /// Styles, without pictures of others and anything that hides them, such as `\75rl(`
    fn css(&mut self, text: &str) -> String {
        let mut plain = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find("/*") {
            plain += &rest[..at];
            plain.push(' ');
            rest = after(&rest[at + 2..], "*/");
        }
        plain += rest;
        let mut plain: String = plain
            .chars()
            // Without `<`, it can't end the element that it is in.
            .filter(|c| !matches!(c, '\\' | '<'))
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        for rule in ["@import", "@font-face", "@namespace"] {
            plain = replace(&plain, rule, "@no").0;
        }
        if !self.has_remote {
            for start in ["http:", "https:"] {
                let (new, count) = replace(&plain, start, "blocked:");
                plain = new;
                self.blocked += count;
            }
        }
        plain
    }

    /// A picture, unless it isn't allowed
    fn picture(&mut self, url: &str) -> Option<String> {
        let url = address(url);
        if starts_with(&url, "data:image/") {
            return Some(url);
        }
        if !is_remote(&url) {
            return None;
        }
        self.blocked += usize::from(!self.has_remote);
        self.has_remote.then_some(url)
    }

    fn attribute(&mut self, tag: &str, name: &str, value: &str) {
        let value = decode(value);
        let value = match (tag, name) {
            ("a", "href") => {
                let url = address(&value);
                match url.starts_with('#') {
                    true => url,
                    false if is_link(&url) => format!("{LINK}{}", uri::encode(url.as_bytes())),
                    false => return,
                }
            }
            ("img", "src") | (_, "background") => match self.picture(&value) {
                Some(url) => url,
                None => return,
            },
            (_, "style") => self.css(&value),
            _ if ATTRIBUTES.contains(&name) => value,
            _ => return,
        };
        self.out += &format!(" {name}=\"{}\"", escape(&value));
    }

    /// The attributes of a tag, up to its end. Returns what comes after it.
    fn attributes<'a>(&mut self, tag: Option<&str>, mut rest: &'a str) -> &'a str {
        let mut seen: Vec<String> = Vec::new();
        loop {
            rest = until(rest, |c| !c.is_ascii_whitespace() && c != '/').1;
            if let Some(rest) = rest.strip_prefix('>') {
                return rest;
            }
            if rest.is_empty() {
                return rest;
            }
            // A name can begin with an equals sign, but nothing that is allowed does.
            let is_end = |c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>' | '=');
            let start = usize::from(rest.starts_with('='));
            let (name, after) = until(&rest[start..], is_end);
            let after_name = until(after, |c| !c.is_ascii_whitespace()).1;
            let value;
            (value, rest) = match after_name.strip_prefix('=') {
                Some(after) => {
                    let after = until(after, |c| !c.is_ascii_whitespace()).1;
                    match after.chars().next() {
                        Some(quote @ ('"' | '\'')) => {
                            let (value, after) = until(&after[1..], |c| c == quote);
                            (value, after.get(1..).unwrap_or_default())
                        }
                        _ => until(after, |c| c.is_ascii_whitespace() || c == '>'),
                    }
                }
                None => ("", after),
            };
            let name = name.to_ascii_lowercase();
            let is_known = ATTRIBUTES.contains(&name.as_str())
                || matches!(name.as_str(), "href" | "src" | "background" | "style");
            // Only the first one counts.
            if let Some(tag) = tag.filter(|_| is_known && !seen.contains(&name)) {
                self.attribute(tag, &name, value);
                seen.push(name);
            }
        }
    }

    fn begin<'a>(&mut self, name: &str, rest: &'a str) -> &'a str {
        let known = TAGS.iter().find(|t| **t == name).copied();
        let Some(tag) = known.filter(|_| self.open.len() < DEEPEST) else {
            return self.attributes(None, rest);
        };
        // There already is one around it all.
        self.out += if tag == "body" { "<div" } else { "<" };
        self.out += if tag == "body" { "" } else { tag };
        let rest = self.attributes(Some(tag), rest);
        self.out.push('>');
        if !EMPTY.contains(&tag) {
            self.open.push(tag);
        }
        rest
    }

    /// Ends the last one of those, with all that is in it.
    fn end(&mut self, name: &str) {
        if let Some(at) = self.open.iter().rposition(|tag| *tag == name) {
            self.end_from(at);
        }
    }

    fn end_from(&mut self, at: usize) {
        for tag in self.open.drain(at..).rev() {
            let tag = if tag == "body" { "div" } else { tag };
            self.out += &format!("</{tag}>");
        }
    }

    fn text(&mut self, text: &str) {
        self.out += &text.replace('<', "&lt;").replace('>', "&gt;");
    }

    fn all(&mut self, html: &str) {
        let mut rest = html;
        while let Some(at) = rest.find('<') {
            self.text(&rest[..at]);
            rest = &rest[at + 1..];
            if let Some(comment) = rest.strip_prefix("!--") {
                rest = after(comment, "-->");
                continue;
            }
            if rest.starts_with(['!', '?']) {
                rest = after(rest, ">");
                continue;
            }
            let is_end = rest.starts_with('/');
            let inside = &rest[usize::from(is_end)..];
            if !inside.starts_with(|c: char| c.is_ascii_alphabetic()) {
                if is_end {
                    rest = after(rest, ">");
                } else {
                    self.text("<");
                }
                continue;
            }
            let (name, after_name) = until(inside, is_after_name);
            let name = name.to_ascii_lowercase();
            let name = name.as_str();
            if is_end {
                rest = self.attributes(None, after_name);
                self.end(name);
                continue;
            }
            match name {
                "plaintext" => rest = "",
                "style" => {
                    let inside = self.attributes(None, after_name);
                    let (css, after) = raw(inside, name);
                    let css = self.css(css);
                    self.out += &format!("<style>{css}</style>");
                    rest = after;
                }
                _ if TEXTS.contains(&name) => {
                    let inside = self.attributes(None, after_name);
                    rest = raw(inside, name).1;
                }
                _ if BLOCKS.contains(&name) => {
                    let inside = self.attributes(None, after_name);
                    rest = block(inside, name);
                }
                _ => rest = self.begin(name, after_name),
            }
        }
        self.text(rest);
        self.end_from(0);
    }
}

fn is_after_name(c: char) -> bool {
    c.is_ascii_whitespace() || matches!(c, '/' | '>')
}

/// What comes after the name of a tag, if it is that one
fn after_name<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let after = tag.get(name.len()..).filter(|_| starts_with(tag, name));
    after.filter(|a| a.starts_with(is_after_name))
}

/// Text up to the end of an element, and what comes after that
fn raw<'a>(text: &'a str, name: &str) -> (&'a str, &'a str) {
    let mut from = 0;
    while let Some(at) = text[from..].find("</") {
        let start = from + at;
        if let Some(end) = after_name(&text[start + 2..], name) {
            return (&text[..start], after(end, ">"));
        }
        from = start + 2;
    }
    (text, "")
}

/// What comes after the end of an element that can have others like it inside
fn block<'a>(text: &'a str, name: &str) -> &'a str {
    let mut depth = 1;
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        let is_end = rest.starts_with('/');
        if after_name(&rest[usize::from(is_end)..], name).is_none() {
            continue;
        }
        depth = if is_end { depth - 1 } else { depth + 1 };
        if depth == 0 {
            return after(rest, ">");
        }
    }
    ""
}

/// With something else in the place of each `what`, in whatever case, and how many there were
fn replace(text: &str, what: &str, with: &str) -> (String, usize) {
    let lower = text.to_ascii_lowercase();
    let (mut out, mut from, mut count) = (String::with_capacity(text.len()), 0, 0);
    while let Some(at) = lower[from..].find(what) {
        out += &text[from..from + at];
        out += with;
        from += at + what.len();
        count += 1;
    }
    (out + &text[from..], count)
}

/// The whole page for the engine. With `has_remote`, pictures from the network are allowed.
pub fn clean(html: &str, has_remote: bool) -> Clean {
    let mut cleaner = Cleaner {
        out: String::with_capacity(html.len()),
        open: Vec::new(),
        has_remote,
        blocked: 0,
    };
    // Some begin with a mark for the order of bytes, and a zero means nothing in any page.
    cleaner.all(&html.trim_start_matches('\u{feff}').replace('\0', ""));
    let more = if has_remote { " https: http:" } else { "" };
    let html = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}{more}\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta name=\"referrer\" content=\"no-referrer\"><meta name=\"color-scheme\" content=\"light\">\
         <style>{STYLE}</style></head><body>{}</body></html>",
        cleaner.out
    );
    Clean {
        html,
        blocked: cleaner.blocked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only what was in the document
    fn body(html: &str, has_remote: bool) -> (String, usize) {
        let clean = clean(html, has_remote);
        let body = clean.html.split_once("<body>").unwrap().1;
        let body = body.strip_suffix("</body></html>").unwrap();
        (body.to_owned(), clean.blocked)
    }

    fn is(html: &str, wanted: &str) {
        assert_eq!(body(html, false).0, wanted, "{html}");
    }

    #[test]
    fn harmless_things_stay() {
        is(
            "<p class=a>Hi &amp; <b>you</b> 1 < 2<br/>",
            "<p class=\"a\">Hi &amp; <b>you</b> 1 &lt; 2<br></p>",
        );
        is(
            "<TD ColSpan='2' onclick=x>a</TD>",
            "<td colspan=\"2\">a</td>",
        );
        is("<b><i>x</b>y</i>", "<b><i>x</i></b>y");
        is(
            "<html><body bgcolor=red>x</body></html>",
            "<div bgcolor=\"red\">x</div>",
        );
        is(
            "<div title='a\"<b>'>",
            "<div title=\"a&quot;&lt;b&gt;\"></div>",
        );
        is("ü <b>é", "ü <b>é</b>");
    }

    #[test]
    fn everything_else_goes() {
        is("a<script>alert('</p>')</script >b", "ab");
        is("<SCRIPT/x>a</script foo>b", "b");
        is("<style>p{}</style>", "<style>p{}</style>");
        is("a<svg><svg></svg><script>x</script></svg>b", "ab");
        is("a<!-- <b> -->b<!DOCTYPE x>c<?php x ?>d", "abcd");
        is("a<meta http-equiv=refresh content='0;url=http://x'>b", "ab");
        is("<form action=x><input value=y>z</form>", "z");
        is("<img src=x onerror=alert(1)>", "<img>");
        is("<base href=//x><link rel=stylesheet href=//x>", "");
        is("a<iframe src=x><b></iframe>b", "ab");
        is("a<script>never ends", "a");
        is("a<plaintext><b>", "a");
        is("a</ b>c", "ac");
        is("<b", "<b></b>");
        is("<b x='", "<b></b>");
        is(
            "<noscript><p title=\"</noscript><img src=x onerror=y>\">",
            "<img>\"&gt;",
        );
        // An end that only a style could have
        is(
            "<div style=\"x:'</div><script>'\">y",
            "<div style=\"x:'/div&gt;script&gt;'\">y</div>",
        );
    }

    #[test]
    fn links_are_only_told() {
        let (out, _) = body(
            "<a href='https://a.org/?b=c&amp;d=é' target=_blank>x</a>",
            false,
        );
        let url = out.split('"').nth(1).unwrap();
        assert!(url.starts_with(LINK) && !out.contains("target"), "{out}");
        assert_eq!(link_of(url).as_deref(), Some("https://a.org/?b=c&d=é"));
        is("<a href='#top'>x</a>", "<a href=\"#top\">x</a>");
        for bad in [
            "javascript:alert(1)",
            "&#106;avascript:x",
            "java\tscript:x",
            "data:text/html,x",
            "file:///etc/passwd",
            "/x",
            "//x.org",
        ] {
            is(&format!("<a href=\"{bad}\">x</a>"), "<a>x</a>");
        }
        assert_eq!(link_of("byo-link:javascript%3Ax"), None);
        assert_eq!(link_of("https://a.org"), None);
    }

    #[test]
    fn pictures_of_others_are_counted() {
        let html = "<img src='https://a.org/x.png' width=1 alt=A><img src=data:image/png;base64,AA==>\
                    <table background=HTTP://b.org/y><tr></table>\
                    <p style=\"background:url(&quot;ht&#x74;ps://c.org&quot;)\">";
        let (out, blocked) = body(html, false);
        assert_eq!(blocked, 3, "{out}");
        assert!(
            !out.contains(".org\"") && out.contains("alt=\"A\"") && out.contains("base64,AA==")
        );
        assert!(!out.to_lowercase().contains("http"), "{out}");
        let (out, blocked) = body(html, true);
        assert!(blocked == 0 && out.contains("src=\"https://a.org/x.png\""));
        assert!(
            clean("", true)
                .html
                .contains("img-src data: https: http:\"")
        );
        assert!(clean("", false).html.contains("img-src data:\""));
    }

    #[test]
    fn styles_cant_hide_anything() {
        for css in [
            "a{background:u\\72l(http://x)}",
            "@im\\port 'http://x'",
            "a{background:url(ht/**/tp://x)}",
            "a{background:url('\\68ttp://x')}",
        ] {
            let (out, _) = body(&format!("<style>{css}</style>"), false);
            let out = out.to_lowercase();
            assert!(!out.contains("http:") && !out.contains("@import"), "{out}");
        }
        is(
            "<style>a{}</styleb></style>x",
            "<style>a{}/styleb></style>x",
        );
        is("<style>/* x */p{}</style>", "<style> p{}</style>");
    }

    #[test]
    fn nothing_is_too_much() {
        let deep = "<div>".repeat(5000);
        let (out, _) = body(&deep, false);
        assert_eq!(out.matches("<div>").count(), DEEPEST);
        assert_eq!(out.matches("</div>").count(), DEEPEST);
        body(&"<".repeat(10_000), false);
        body(&"&".repeat(10_000), false);
        body("<a href=\"é", false);
        body("<é><b =é='", false);
    }
}
