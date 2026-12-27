//! Finding pages, ours and those of the manual.

use byo_kit::find::{rank, simplify};

use crate::manual::Index;
use crate::pages::Topic;
use crate::place::Place;

/// Nobody reads more than that.
const MOST: usize = 300;

/// How much of a page is shown around what was found
const BEFORE: usize = 40;
const AFTER: usize = 120;

/// A line in a list of pages
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub title: String,
    pub note: String,
    pub icon: String,
    /// Whether it is of the manual
    pub is_manual: bool,
    pub place: Place,
}

fn of_topic(topic: &Topic, note: String) -> Row {
    Row {
        title: topic.title.clone(),
        note,
        icon: topic.icon.clone(),
        is_manual: false,
        place: Place::Topic(topic.name.clone()),
    }
}

fn of_page(name: &crate::manual::Name, about: &str) -> Row {
    Row {
        title: name.show(),
        note: about.to_owned(),
        icon: String::new(),
        is_manual: true,
        place: Place::Page(name.clone()),
    }
}

pub fn part(index: &Index, part: char) -> Vec<Row> {
    let mut all: Vec<_> = index.part(part).collect();
    all.sort_by(|(a, _), (b, _)| {
        byo_kit::find::compare_names(&a.name, &b.name).then_with(|| a.section.cmp(&b.section))
    });
    all.into_iter()
        .map(|(name, about)| of_page(name, about))
        .collect()
}

/// The text around the first of the words, if all of them are in the page
fn passage(topic: &Topic, words: &[String]) -> Option<String> {
    let mut first = None;
    let mut missing: Vec<&String> = words.iter().collect();
    for rich in topic.pieces.iter().flat_map(|p| p.texts()) {
        let text = simplify(&rich.text);
        missing.retain(|word| {
            let found = text.find(&**word);
            if first.is_none()
                && let Some(byte) = found
            {
                let at = text[..byte].chars().count();
                first = Some((&rich.text, at));
            }
            found.is_none()
        });
        if missing.is_empty() {
            break;
        }
    }
    let (text, at) = first.filter(|_| missing.is_empty())?;
    // Whole words
    let from = match at > BEFORE {
        true => {
            let start = text.char_indices().nth(at - BEFORE).map_or(0, |(i, _)| i);
            let space = text[start..].find(' ').map_or(0, |i| i + 1);
            &text[start + space..]
        }
        false => text,
    };
    let start = if from.len() < text.len() { "…" } else { "" };
    let short = byo_kit::page::cut(from, AFTER);
    Some(format!("{start}{short}").replace('\n', " "))
}

/// What fits best comes first.
pub fn search(topics: &[Topic], index: &Index, text: &str) -> Vec<Row> {
    let text = text.trim();
    let words: Vec<String> = simplify(text)
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    // Someone may write `ls(1)`.
    let exact = index.find(text);
    let mut found: Vec<(u32, Row)> = Vec::new();
    for topic in topics {
        if let Some(rank) = rank(&[&topic.title, &topic.words], text) {
            found.push((rank + 60, of_topic(topic, topic.about.clone())));
        } else if let Some(passage) = passage(topic, &words) {
            found.push((90, of_topic(topic, passage)));
        }
    }
    for (name, about) in index.iter() {
        let rank = match exact.as_ref() == Some(name) {
            true => Some(240),
            false => rank(&[&name.name, about], text),
        };
        found.extend(rank.map(|rank| (rank, of_page(name, about))));
    }
    found.sort_by(|(a, x), (b, y)| {
        let shorter = || x.title.len().cmp(&y.title.len());
        b.cmp(a)
            .then_with(shorter)
            .then_with(|| x.title.cmp(&y.title))
    });
    found.truncate(MOST);
    found.into_iter().map(|(_, row)| row).collect()
}
