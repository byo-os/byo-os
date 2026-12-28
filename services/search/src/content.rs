//! What is in files, from the index of LocalSearch, which GNOME has as well. It was called Tracker
//! before, and answers in the same way.

use std::io::{self, Read};
use std::path::PathBuf;

use byo_kit::uri;
use zbus::Connection;

/// It has one of these names, the newer one first.
const NAMES: [&str; 2] = [
    "org.freedesktop.LocalSearch3",
    "org.freedesktop.Tracker3.Miner.Files",
];
const PATH: &str = "/org/freedesktop/Tracker3/Endpoint";
const INTERFACE: &str = "org.freedesktop.Tracker3.Endpoint";

/// The longest answer that is read
const MOST: u64 = 4 << 20;

/// A file, and the words around what was found in it
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    pub path: PathBuf,
    pub snippet: String,
}

/// What the full-text search understands: all words have to be there, the last of which may not be
/// finished. They are in small letters, as `OR` and `NOT` have a meaning, and without quotes, as it
/// finds nothing with a `*` after those.
fn words(text: &str) -> String {
    let words = text.split(|c: char| !c.is_alphanumeric());
    let words: Vec<_> = words.filter(|w| !w.is_empty()).collect();
    words
        .iter()
        .map(|w| format!("{}*", w.to_lowercase()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// For a string in SPARQL
fn quote(text: &str) -> String {
    let mut out = String::from("'");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

fn query(text: &str, folder: Option<&PathBuf>, most: usize) -> Option<String> {
    let words = words(text);
    if words.is_empty() {
        return None;
    }
    let within = folder.map(|folder| {
        let start = uri::of_paths(&[folder]);
        // Not those next to it whose names begin the same
        let start = format!("{}/", start.trim().trim_end_matches('/'));
        format!(" . FILTER(STRSTARTS(STR(?u), {}))", quote(&start))
    });
    Some(format!(
        "SELECT ?u fts:snippet(?c, '', '', '…', 12) {{ GRAPH ?g {{ ?c fts:match {} ; \
         nie:isStoredAs ?u }}{} }} ORDER BY DESC(fts:rank(?c)) LIMIT {most}",
        quote(&words),
        within.unwrap_or_default()
    ))
}

/// The rows of an answer: how many columns there are, their types, where each ends, and then the
/// texts, with a zero after each.
fn rows(mut data: &[u8]) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let number = |data: &mut &[u8]| {
        let (first, rest) = data.split_first_chunk::<4>()?;
        *data = rest;
        usize::try_from(i32::from_le_bytes(*first)).ok()
    };
    while let Some(count) = number(&mut data).filter(|c| (1..64).contains(c)) {
        let numbers: Option<Vec<usize>> = (0..2 * count).map(|_| number(&mut data)).collect();
        let Some(numbers) = numbers else {
            break;
        };
        let ends = &numbers[count..];
        let Some(texts) = data.get(..ends[count - 1].saturating_add(1)) else {
            break;
        };
        let mut start = 0;
        let mut row = Vec::new();
        for &end in ends {
            let text = texts.get(start..end).unwrap_or_default();
            row.push(String::from_utf8_lossy(text).into_owned());
            start = end + 1;
        }
        data = &data[texts.len()..];
        rows.push(row);
    }
    rows
}

async fn ask(bus: &Connection, name: &str, query: &str) -> zbus::Result<Vec<u8>> {
    let (reader, writer) = io::pipe()?;
    let reading = tokio::task::spawn_blocking(move || {
        let mut data = Vec::new();
        reader.take(MOST).read_to_end(&mut data).map(|_| data)
    });
    let none = std::collections::HashMap::<&str, zbus::Variant>::new();
    let fd = zbus::Fd::from(std::os::fd::OwnedFd::from(writer));
    let arguments = (query, fd, none);
    let answer = bus.call_method(Some(name), PATH, Some(INTERFACE), "Query", &arguments);
    let answer = answer.await;
    // Reading ends once nobody can write any more, and we could.
    drop(arguments);
    answer?;
    let data = reading.await.map_err(io::Error::other)??;
    Ok(data)
}

/// Files with these words in them. Nothing if there is no index.
pub async fn find(text: &str, folder: Option<&PathBuf>, most: usize) -> Vec<Match> {
    let Some(query) = query(text, folder, most) else {
        return Vec::new();
    };
    let bus = match Connection::session().await {
        Ok(bus) => bus,
        Err(e) => {
            tracing::debug!("there is no D-Bus: {e}");
            return Vec::new();
        }
    };
    for name in NAMES {
        match ask(&bus, name, &query).await {
            Ok(data) => return matches(&data),
            Err(e) => tracing::debug!("{name}: {e}"),
        }
    }
    Vec::new()
}

fn matches(data: &[u8]) -> Vec<Match> {
    let rows = rows(data).into_iter();
    let found = rows.filter_map(|row| {
        let path = uri::to_paths(row.first()?).into_iter().next()?;
        let snippet = row.get(1).map(String::as_str).unwrap_or_default();
        let snippet = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
        Some(Match { path, snippet })
    });
    let mut all: Vec<Match> = Vec::new();
    for one in found {
        if !all.iter().any(|m| m.path == one.path) {
            all.push(one);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_words_only() {
        let query = query("it's a\" OR x}", Some(&"/home/a b".into()), 5).unwrap();
        assert!(query.contains("fts:match 'it* s* a* or* x*' ;"), "{query}");
        assert!(
            query.contains("STRSTARTS(STR(?u), 'file:///home/a%20b/')"),
            "{query}"
        );
        assert_eq!(super::query(" -! ", None, 5), None);
    }

    #[test]
    fn reads_rows() {
        let mut data = Vec::new();
        for (url, text) in [
            ("file:///a%20b", "one\ntwo"),
            ("file:///c", ""),
            ("file:///c", "x"),
        ] {
            let ends = [url.len(), url.len() + 1 + text.len()];
            for n in [2, 1, 2, ends[0], ends[1]] {
                data.extend(i32::try_from(n).unwrap().to_le_bytes());
            }
            data.extend(format!("{url}\0{text}\0").bytes());
        }
        let found = matches(&data);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].path, PathBuf::from("/a b"));
        assert_eq!(found[0].snippet, "one two");
        // What was cut off is left out.
        assert_eq!(matches(&data[..data.len() - 30]).len(), 2);
        assert_eq!(matches(&data[..50]).len(), 1);
        assert_eq!(matches(&[255; 40]).len(), 0);
    }
}
