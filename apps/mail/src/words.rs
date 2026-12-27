//! What doesn't need a window: links, dates, sizes, and what is in a list.

use byo::Prop;
use byo_kit::props::get;
use byo_kit::uri::decode;
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};

/// What a list shows of a mail or a draft
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pub from: String,
    pub address: String,
    pub to: String,
    pub subject: String,
    pub snippet: String,
    pub date: i64,
    pub is_unread: bool,
    pub is_flagged: bool,
    pub is_answered: bool,
    pub is_forwarded: bool,
    pub has_files: bool,
    pub folder: String,
    pub role: String,
    /// Only for drafts: whether it is on its way, and what went wrong
    pub state: String,
    pub error: String,
}

/// The lines of a prop, also the last one if it is empty
pub fn split(props: &[Prop], name: &str) -> Vec<String> {
    match get(props, name) {
        None | Some("") => Vec::new(),
        Some(text) => text.split('\n').map(str::to_owned).collect(),
    }
}

impl Line {
    /// Read the answer to `?summaries` or `?drafts`, with the IDs.
    pub fn read_all(props: &[Prop]) -> Vec<(String, Self)> {
        let ids = split(props, "ids");
        let column = |name: &str| split(props, name);
        let (froms, addresses, tos) = (column("froms"), column("addresses"), column("tos"));
        let (subjects, snippets) = (column("subjects"), column("snippets"));
        let (dates, marks, files) = (column("dates"), column("marks"), column("files"));
        let (folders, roles) = (column("folders"), column("roles"));
        let (states, errors) = (column("states"), column("errors"));
        let line = |i: usize| {
            let at = |column: &Vec<String>| column.get(i).cloned().unwrap_or_default();
            let marks = at(&marks);
            let has = |name: &str| marks.split(' ').any(|m| m == name);
            Self {
                from: at(&froms),
                address: at(&addresses),
                to: at(&tos),
                subject: at(&subjects),
                snippet: at(&snippets),
                date: at(&dates).parse().unwrap_or(0),
                is_unread: has("unread"),
                is_flagged: has("flagged"),
                is_answered: has("answered"),
                is_forwarded: has("forwarded"),
                has_files: at(&files) == "yes",
                folder: at(&folders),
                role: at(&roles),
                state: at(&states),
                error: at(&errors),
            }
        };
        let all = ids.into_iter().enumerate();
        all.map(|(i, id)| (id, line(i))).collect()
    }
}

/// `"0-4 7"`, or `all`
pub fn read_ranges(text: &str, count: usize) -> Vec<usize> {
    if text == "all" {
        return (0..count).collect();
    }
    let read = |part: &str| {
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let (from, to): (usize, usize) = (from.parse().ok()?, to.parse().ok()?);
        Some(from..to.saturating_add(1).min(count))
    };
    text.split_whitespace().filter_map(read).flatten().collect()
}

pub fn show_ranges(all: &[usize]) -> String {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for i in all {
        match ranges.last_mut() {
            Some((_, last)) if *last + 1 == *i => *last = *i,
            _ => ranges.push((*i, *i)),
        }
    }
    let show = |(from, to): &(usize, usize)| match from == to {
        true => from.to_string(),
        false => format!("{from}-{to}"),
    };
    ranges.iter().map(show).collect::<Vec<_>>().join(" ")
}

/// Short for a list: the time today, a day in this year, or else with the year
pub fn short_date(seconds: i64, now: &Zoned) -> String {
    let Some(date) = zoned(seconds, now.time_zone()) else {
        return String::new();
    };
    let format = if date.date() == now.date() {
        "%H:%M"
    } else if now.date().yesterday().ok() == Some(date.date()) {
        return "Yesterday".into();
    } else if date.year() == now.year() {
        "%-d %b"
    } else {
        "%-d %b %Y"
    };
    date.strftime(&byo_kit::formats::shown(format)).to_string()
}

pub fn long_date(seconds: i64, zone: &TimeZone) -> String {
    let date = zoned(seconds, zone);
    date.map_or(String::new(), |d| {
        d.strftime(&byo_kit::formats::shown("%A, %-d %B %Y at %H:%M"))
            .to_string()
    })
}

fn zoned(seconds: i64, zone: &TimeZone) -> Option<Zoned> {
    let at = Timestamp::from_second(seconds).ok()?;
    (seconds > 0).then(|| at.to_zoned(zone.clone()))
}

pub fn size(bytes: u64) -> String {
    match bytes {
        0..1000 => format!("{bytes} bytes"),
        1000..1_000_000 => format!("{} kB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

/// What a `mailto:` link wants. Only what is harmless counts: nothing can attach files or send anything.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mailto {
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub text: String,
}

pub fn read_mailto(url: &str) -> Option<Mailto> {
    let start = url.get(..7)?;
    if !start.eq_ignore_ascii_case("mailto:") {
        return None;
    }
    let rest = url[7..].split('#').next().unwrap_or_default();
    let (to, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut mail = Mailto {
        to: decode(to),
        ..Mailto::default()
    };
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = decode(value);
        let place = match &*name.to_ascii_lowercase() {
            "to" => &mut mail.to,
            "cc" => &mut mail.cc,
            "bcc" => &mut mail.bcc,
            "subject" => &mut mail.subject,
            "body" => &mut mail.text,
            _ => continue,
        };
        if name.eq_ignore_ascii_case("subject") || name.eq_ignore_ascii_case("body") {
            *place = value.replace("\r\n", "\n");
        } else {
            if !place.is_empty() {
                *place += ", ";
            }
            *place += &value;
        }
    }
    Some(mail)
}

/// A link in a text, as characters from one to another
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    pub url: String,
}

/// Where addresses are in a plain text
pub fn links(text: &str) -> Vec<Link> {
    let mut all = Vec::new();
    let mut at = 0;
    for word in text.split_inclusive(char::is_whitespace) {
        let count = word.chars().count();
        if let Some((start, link, url)) = link_in(word) {
            let from = at + word[..start].chars().count();
            all.push(Link {
                from,
                to: from + link.chars().count(),
                url,
            });
        }
        at += count;
    }
    // More than that is no text.
    all.truncate(2000);
    all
}

fn link_in(word: &str) -> Option<(usize, &str, String)> {
    let known = ["https://", "http://", "mailto:"];
    let found = known.iter().filter_map(|s| word.find(s)).min();
    let start = match found {
        Some(start) => start,
        None if word.contains('@') || word.contains("www.") => {
            word.len()
                - word
                    .trim_start_matches(|c: char| !c.is_alphanumeric())
                    .len()
        }
        None => return None,
    };
    let rest = &word[start..];
    let end = rest
        .find(['<', '>', '"', '“', '”', '»'])
        .unwrap_or(rest.len());
    let mut link = rest[..end].trim_end();
    loop {
        let shorter =
            link.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '’', '*', '_', ']']);
        // A bracket belongs to it if there is another one in it.
        let is_odd = shorter.matches(')').count() > shorter.matches('(').count();
        let shorter = match shorter.strip_suffix(')') {
            Some(without) if is_odd => without,
            _ => shorter,
        };
        if shorter.len() == link.len() {
            break;
        }
        link = shorter;
    }
    if found.is_some() {
        let is_more = known
            .iter()
            .any(|s| link.strip_prefix(s).is_some_and(|r| !r.is_empty()));
        return is_more.then(|| (start, link, link.to_owned()));
    }
    if link.starts_with("www.") && link.len() > 6 {
        return Some((start, link, format!("https://{link}")));
    }
    let (name, domain) = link.split_once('@')?;
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c);
    let is_address = !name.is_empty()
        && link.chars().all(|c| is_fine(c) || c == '@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.contains('@');
    is_address.then(|| (start, link, format!("mailto:{link}")))
}

/// The same as `spans` of a text field
pub fn show_links(links: &[Link]) -> String {
    let span = |l: &Link| {
        let url = l.url.replace(',', "%2C").replace(' ', "%20");
        format!("{}-{} link={url}", l.from, l.to)
    };
    links.iter().map(span).collect::<Vec<_>>().join(", ")
}

/// The part of an address that says whose it is
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let place = rest.split(['/', '?', '#', '\\']).next().unwrap_or(rest);
    // What is before an `@` can look like another host.
    let place = place.rsplit('@').next().unwrap_or(place);
    match place.strip_prefix('[') {
        Some(_) => place,
        None => place.split(':').next().unwrap_or(place),
    }
}

/// Whether we would open a link at all
pub fn is_safe(url: &str) -> bool {
    let known = ["https://", "http://", "mailto:"];
    known.iter().any(|s| {
        url.get(..s.len())
            .is_some_and(|u| u.eq_ignore_ascii_case(s))
    })
}

/// What is being typed: the part after the last comma, but not one in quotes, and where it begins
pub fn last_part(text: &str) -> (usize, &str) {
    let (mut start, mut is_quoted) = (0, false);
    for (i, c) in text.char_indices() {
        match c {
            '"' => is_quoted = !is_quoted,
            ',' | ';' if !is_quoted => start = i + 1,
            _ => {}
        }
    }
    let part = &text[start..];
    (start + part.len() - part.trim_start().len(), part.trim())
}

/// Someone as they are written into a field
pub fn show_person(name: &str, address: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || " -_'’".contains(c);
    if name.is_empty() || name == address {
        address.to_owned()
    } else if name.chars().all(is_plain) {
        format!("{name} <{address}>")
    } else {
        let name = name.replace(['"', '\\'], "");
        format!("\"{name}\" <{address}>")
    }
}

/// `byo-mail:message/a1-5`
pub fn read_own(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("byo-mail:")?;
    Some(rest.split_once('/').unwrap_or((rest, "")))
}

#[cfg(test)]
mod tests {
    use byo_kit::out::val;

    use super::*;

    #[test]
    fn lines() {
        let props = [
            val("ids", "a1-1\na1-2"),
            val("froms", "Bo\n"),
            val("subjects", "Tea\n"),
            val("marks", "unread flagged\n"),
            val("dates", "12\n"),
            val("files", "\n"),
        ];
        let all = Line::read_all(&props);
        assert_eq!(all.len(), 2);
        let (id, one) = &all[0];
        assert_eq!((&**id, &*one.from, one.date), ("a1-1", "Bo", 12));
        assert!(one.is_unread && one.is_flagged && !one.is_answered && !one.has_files);
        assert_eq!(all[1].1, Line::default());
        assert!(Line::read_all(&[val("ids", "")]).is_empty());
    }

    #[test]
    fn dates() {
        let now: Zoned = "2026-12-24T18:00[UTC]".parse().unwrap();
        let at = |text: &str| text.parse::<Timestamp>().unwrap().as_second();
        assert_eq!(short_date(at("2026-12-24T09:05Z"), &now), "09:05");
        assert_eq!(short_date(at("2026-12-23T09:05Z"), &now), "Yesterday");
        assert_eq!(short_date(at("2026-02-03T09:05Z"), &now), "3 Feb");
        assert_eq!(short_date(at("2025-02-03T09:05Z"), &now), "3 Feb 2025");
        assert_eq!(short_date(0, &now), "");
        assert_eq!(
            long_date(at("2026-12-24T09:05Z"), now.time_zone()),
            "Thursday, 24 December 2026 at 09:05"
        );
        assert_eq!(
            (size(5), size(1001), size(2_340_000)),
            ("5 bytes".into(), "2 kB".into(), "2.3 MB".into())
        );
    }

    #[test]
    fn mailtos() {
        let mail = read_mailto(
            "mailto:a@x.org,b@x.org?subject=Hi%20you&BODY=1%0D%0A2&cc=c@x.org&attach=/etc/passwd&to=d@x.org",
        );
        let mail = mail.unwrap();
        assert_eq!(
            (&*mail.to, &*mail.cc),
            ("a@x.org,b@x.org, d@x.org", "c@x.org")
        );
        assert_eq!((&*mail.subject, &*mail.text), ("Hi you", "1\n2"));
        assert_eq!(read_mailto("https://x.org"), None);
        assert_eq!(read_mailto("é"), None);
    }

    #[test]
    fn links_in_text() {
        let text = "Größe: (https://x.org/a_(b)), see www.y.org. Or <mailto:c@z.org>\nana@x.org, a@b http://";
        let all = links(text);
        let urls: Vec<_> = all.iter().map(|l| &*l.url).collect();
        assert_eq!(
            urls,
            [
                "https://x.org/a_(b)",
                "https://www.y.org",
                "mailto:c@z.org",
                "mailto:ana@x.org"
            ]
        );
        let letters: Vec<char> = text.chars().collect();
        let shown: String = letters[all[1].from..all[1].to].iter().collect();
        assert_eq!(shown, "www.y.org");
        let one = [Link {
            from: 1,
            to: 3,
            url: "https://x.org/a,b".into(),
        }];
        assert_eq!(show_links(&one), "1-3 link=https://x.org/a%2Cb");
    }

    #[test]
    fn hosts() {
        assert_eq!(
            host("https://bank.example.org@evil.example.net/x"),
            "evil.example.net"
        );
        assert_eq!(
            host("https://evil.example.net\\@bank.example.org/"),
            "evil.example.net"
        );
        assert_eq!(host("http://x.org:80?a"), "x.org");
        assert!(is_safe("HTTPS://x.org") && !is_safe("javascript:x") && !is_safe("file:///etc"));
    }

    #[test]
    fn who_is_typed() {
        assert_eq!(last_part("bo@x.org, an"), (10, "an"));
        assert_eq!(
            last_part("\"Lund, Bo\" <bo@x.org>"),
            (0, "\"Lund, Bo\" <bo@x.org>")
        );
        assert_eq!(last_part("a, "), (3, ""));
        assert_eq!(
            show_person("Lund, Bo", "bo@x.org"),
            "\"Lund, Bo\" <bo@x.org>"
        );
        assert_eq!(show_person("Bo", "bo@x.org"), "Bo <bo@x.org>");
        assert_eq!(show_person("", "bo@x.org"), "bo@x.org");
    }

    #[test]
    fn selections() {
        assert_eq!(read_ranges("0-1 4", 9), [0, 1, 4]);
        assert_eq!(read_ranges("all", 2), [0, 1]);
        assert_eq!(read_ranges("5-99999999999", 7), [5, 6]);
        assert_eq!(show_ranges(&[0, 1, 4]), "0-1 4");
        assert_eq!(read_own("byo-mail:message/a1-5"), Some(("message", "a1-5")));
        assert_eq!(read_own("byo-mail:outbox"), Some(("outbox", "")));
    }
}
