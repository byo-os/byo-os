//! What is in the head of a page about it: where its manifest is, and what it is called without one.

use byo_webview::url::Url;

use crate::manifest::{Icon, color, largest, name};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Head {
    pub manifest: Option<Url>,
    pub name: Option<String>,
    pub theme: Option<u32>,
    /// The color that is only for when everything is dark
    pub theme_dark: Option<u32>,
    pub icons: Vec<Icon>,
}

/// Those that are in names and addresses
fn decoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        rest = &rest[at..];
        // The longest one that we know has ten letters.
        let end = rest.bytes().take(12).position(|b| b == b';');
        let char = end.and_then(|end| char_of(&rest[1..end]));
        match (char, end) {
            (Some(char), Some(end)) => {
                out.push(char);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

fn char_of(name: &str) -> Option<char> {
    let number = |text: &str, base| char::from_u32(u32::from_str_radix(text, base).ok()?);
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "middot" => '·',
        "bull" => '•',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        _ => match name.strip_prefix('#')? {
            hex if hex.starts_with(['x', 'X']) => number(&hex[1..], 16)?,
            decimal => number(decimal, 10)?,
        },
    })
}

/// What a color is for
#[derive(Debug, Clone, Copy, PartialEq)]
enum Scheme {
    Any,
    Light,
    Dark,
}

/// From the `media` of a color, if it only depends on whether everything is dark
fn scheme(media: &str) -> Option<Scheme> {
    let media: String = media.split_whitespace().collect();
    match media.to_ascii_lowercase().as_str() {
        "" | "all" => Some(Scheme::Any),
        "(prefers-color-scheme:light)" => Some(Scheme::Light),
        "(prefers-color-scheme:dark)" => Some(Scheme::Dark),
        _ => None,
    }
}

/// Reads one tag after `<`: its name, its attributes, and what comes after it.
fn tag(text: &str) -> Option<(String, Vec<(String, String)>, &str)> {
    let is_end = |c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>');
    let end = text.find(is_end)?;
    let name = text[..end].to_ascii_lowercase();
    let mut rest = &text[end..];
    let mut attributes = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if let Some(rest) = rest.strip_prefix('>') {
            return Some((name, attributes, rest));
        }
        // An attribute has at least one letter, whatever that is, so this comes to an end.
        let first = rest.chars().next()?.len_utf8();
        let end = first + rest[first..].find(|c: char| is_end(c) || c == '=')?;
        let key = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            (value, rest) = match after.chars().next()? {
                quote @ ('"' | '\'') => after[1..].split_once(quote)?,
                _ => after.split_at(after.find(|c: char| c.is_ascii_whitespace() || c == '>')?),
            };
        }
        attributes.push((key, decoded(value)));
    }
}

impl Head {
    /// Reads the part of a page before its body.
    pub fn read(html: &str, page: &Url) -> Self {
        let mut head = Self::default();
        let mut title = None;
        let mut light = None;
        let mut base = page.clone();
        let mut rest = html;
        while let Some(at) = rest.find('<') {
            rest = &rest[at + 1..];
            if let Some(comment) = rest.strip_prefix("!--") {
                rest = comment.split_once("-->").map_or("", |(_, rest)| rest);
                continue;
            }
            let Some((tag, attributes, after)) = tag(rest) else {
                break;
            };
            rest = after;
            let get = |key: &str| {
                let found = attributes.iter().find(|(k, _)| k == key);
                found.map_or("", |(_, value)| value.as_str())
            };
            match tag.as_str() {
                "body" => break,
                "base" => base = page.join(get("href")).unwrap_or(base),
                // What is in these isn't a part of the head.
                "script" | "style" | "noscript" | "template" => {
                    let ends = |text: &str| {
                        let name = text.as_bytes().get(2..2 + tag.len());
                        name.is_some_and(|n| n.eq_ignore_ascii_case(tag.as_bytes()))
                    };
                    let mut all = rest.match_indices("</").map(|(at, _)| &rest[at..]);
                    rest = all.find(|text| ends(text)).unwrap_or_default();
                }
                "title" if title.is_none() => {
                    let (text, after) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
                    (title, rest) = (name(&decoded(text)), after);
                }
                "meta" => match get("name").to_ascii_lowercase().as_str() {
                    "theme-color" => {
                        let to = match scheme(get("media")) {
                            Some(Scheme::Any) => &mut head.theme,
                            Some(Scheme::Light) => &mut light,
                            Some(Scheme::Dark) => &mut head.theme_dark,
                            None => continue,
                        };
                        *to = to.or_else(|| color(get("content")));
                    }
                    "application-name" | "apple-mobile-web-app-title" => {
                        head.name = head.name.take().or_else(|| name(get("content")));
                    }
                    _ => {}
                },
                "link" => {
                    let kinds = get("rel").to_ascii_lowercase();
                    let is = |kind: &str| kinds.split_whitespace().any(|k| k == kind);
                    let Some(url) = base.join(get("href")).filter(|_| !get("href").is_empty())
                    else {
                        continue;
                    };
                    let size = largest(get("sizes"));
                    if is("manifest") {
                        head.manifest.get_or_insert(url);
                    } else if is("apple-touch-icon") {
                        // They are of this size if nothing else is said, and fill their square.
                        let size = if size == 0 { 180 } else { size };
                        head.icons.push(Icon {
                            url,
                            size,
                            is_maskable: true,
                        });
                    } else if is("icon") {
                        head.icons.push(Icon {
                            url,
                            size,
                            is_maskable: false,
                        });
                    }
                }
                _ => {}
            }
        }
        head.name = head.name.or(title);
        head.theme = light.or(head.theme);
        head
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(html: &str) -> Head {
        Head::read(html, &Url::parse("https://a.org/x/page").unwrap())
    }

    #[test]
    fn what_a_page_says() {
        let head = read(
            r##"<!doctype html><html><head><!-- <link rel=manifest href=/no> -->
            <script>document.write("<link rel='manifest' href='/no'>")</script>
            <TITLE>Tom &amp; Jerry&#39;s&nbsp;page</TITLE>
            <meta name=theme-color media="(prefers-color-scheme: dark)" content="#000">
            <meta content='#123456' name="Theme-Color"/>
            <link href="app.json?a=1&amp;b=2" crossorigin rel="Manifest">
            <link rel="shortcut icon" href=/favicon.ico>
            <link rel="apple-touch-icon" href="touch.png"><link rel=icon sizes=any href=i.svg>
            <body><link rel=icon href=/late.png>"##,
        );
        let url = |text: &str| Url::parse(text).unwrap();
        assert_eq!(head.manifest, Some(url("https://a.org/x/app.json?a=1&b=2")));
        assert_eq!(head.name.as_deref(), Some("Tom & Jerry's page"));
        assert_eq!(head.theme, Some(0x12_3456));
        assert_eq!(head.theme_dark, Some(0));
        let both = read(
            "<meta name=theme-color media='(prefers-color-scheme:light)' content=#fff>
             <meta name=theme-color media='(Prefers-Color-Scheme: DARK)' content=#111>
             <meta name=theme-color media='(max-width: 9px)' content=#222>",
        );
        assert_eq!(
            (both.theme, both.theme_dark),
            (Some(0xff_ffff), Some(0x11_1111))
        );
        let icons: Vec<(String, u32)> = head
            .icons
            .iter()
            .map(|i| (i.url.to_string(), i.size))
            .collect();
        assert_eq!(
            icons,
            [
                ("https://a.org/favicon.ico".to_owned(), 0),
                ("https://a.org/x/touch.png".to_owned(), 180),
                ("https://a.org/x/i.svg".to_owned(), u32::MAX)
            ]
        );
        let named = read("<title>T</title><meta name=application-name content=App>");
        assert_eq!(named.name.as_deref(), Some("App"));
        let based = read("<base href=/b/><link rel=manifest href=m.json>");
        assert_eq!(based.manifest, Some(url("https://a.org/b/m.json")));
    }

    #[test]
    fn strange_pages_do_no_harm() {
        for html in [
            "",
            "<",
            "<>",
            "< a",
            "<link",
            "<link rel",
            "<link rel=",
            "<link rel='",
            "<a ===>",
            "<title>",
            "<script>",
            "<!--",
            "&",
            "<title>&#xffffffff;&#x;&é;</title>",
            "<é =é>",
        ] {
            read(html);
        }
        assert_eq!(read("<title> \n </title>").name, None);
    }
}
