//! Chapters of episodes

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{address, json, markup};

const MOST: usize = 2_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chapter {
    /// In seconds
    pub start: f64,
    pub end: Option<f64>,
    pub title: String,
    pub url: Option<String>,
    pub image: Option<String>,
    /// It shouldn't be in the list, but can have a picture (`toc` is `false`).
    pub is_hidden: bool,
}

/// Those of a file in JSON, which `podcast:chapters` leads to, in their order. `url` is where it was.
pub fn parse(data: &[u8], url: &str) -> Vec<Chapter> {
    let file: Value = serde_json::from_slice(data).unwrap_or_default();
    let list = file["chapters"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let one = |value: &Value| {
        let link = |name: &str| {
            address::join(url, value[name].as_str()?.trim()).filter(|_| value[name] != "")
        };
        Some(Chapter {
            start: json::number(&value["startTime"])?,
            end: json::number(&value["endTime"]),
            title: markup::line(value["title"].as_str().unwrap_or_default()),
            url: link("url"),
            image: link("img"),
            is_hidden: value["toc"] == false,
        })
    };
    tidy(list.iter().take(MOST).filter_map(one).collect())
}

/// In their order, without those that make no sense
pub(crate) fn tidy(mut list: Vec<Chapter>) -> Vec<Chapter> {
    list.retain(|c| c.start.is_finite() && c.start >= 0.0);
    list.truncate(MOST);
    list.sort_by(|a, b| a.start.total_cmp(&b.start));
    for chapter in &mut list {
        chapter.end = chapter.end.filter(|e| *e > chapter.start);
    }
    list
}

/// `00:12:34.5` as in WebVTT and Podlove, in seconds
pub(crate) fn time(text: &str) -> Option<f64> {
    let mut sum = 0.0;
    for part in text.trim().replace(',', ".").split(':') {
        let number: f64 = part.trim().parse().ok()?;
        sum = sum * 60.0 + number;
    }
    (sum.is_finite() && sum >= 0.0).then_some(sum)
}

/// Those that are only written in the notes of an episode, such as `12:34 What we did`, one in each line. There have to be at
/// least two, and the times have to go up.
pub fn in_notes(html: &str) -> Vec<Chapter> {
    let mut lines = Vec::new();
    text_lines(&markup::html(html), &mut lines);
    let mut found: Vec<Chapter> = Vec::new();
    for line in lines {
        let line = line
            .trim()
            .trim_start_matches(['(', '[', '-', '•', '*', ' ']);
        let end = line.find(|c: char| !c.is_ascii_digit() && c != ':');
        let Some((start, title)) = end.map(|end| line.split_at(end)) else {
            continue;
        };
        let title = title
            .trim_start_matches([')', ']', '-', '–', '—', ':', ' ', '\u{a0}', '\t'])
            .trim();
        let is_time = start.contains(':') && !start.ends_with(':');
        let Some(start) = time(start).filter(|_| is_time && !title.is_empty()) else {
            continue;
        };
        if found.last().is_some_and(|c| c.start >= start) {
            return Vec::new();
        }
        found.push(Chapter {
            start,
            title: title.to_owned(),
            ..Chapter::default()
        });
    }
    if found.len() < 2 {
        Vec::new()
    } else {
        tidy(found)
    }
}

fn text_lines(element: &markup::Element, lines: &mut Vec<String>) {
    for node in &element.children {
        match node {
            markup::Node::Text(text) => {
                for (i, part) in text.split('\n').enumerate() {
                    match lines.last_mut() {
                        Some(last) if i == 0 => *last += part,
                        _ => lines.push(part.to_owned()),
                    }
                }
            }
            markup::Node::Element(e) => {
                let is_line =
                    markup::is_block(&e.name) || matches!(e.name.as_str(), "br" | "li" | "tr");
                if is_line {
                    lines.push(String::new());
                }
                text_lines(e, lines);
                if is_line {
                    lines.push(String::new());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files() {
        let list = parse(
            br#"{"version":"1.2.0","chapters":[
                {"startTime":60,"title":"Two &amp; more","url":"/two","img":"https://a.org/2.png","endTime":10},
                {"startTime":"0","title":"One","toc":false,"url":"javascript:x"},
                {"title":"No time"},{"startTime":-1}, 5]}"#,
            "https://a.org/x/chapters.json",
        );
        assert_eq!(list.len(), 2);
        assert_eq!(
            (list[0].title.as_str(), list[0].is_hidden, &list[0].url),
            ("One", true, &None)
        );
        assert_eq!((list[1].title.as_str(), list[1].end), ("Two & more", None));
        assert_eq!(list[1].url.as_deref(), Some("https://a.org/two"));
        for wrong in ["", "[]", "{}", "{\"chapters\":{}}"] {
            assert_eq!(parse(wrong.as_bytes(), "https://a.org/"), Vec::new());
        }
    }

    #[test]
    fn notes() {
        let list = in_notes(
            "<p>Hello</p><ul><li>00:00 Start</li><li>(1:02) – <b>News</b></li><li>1:02:03 End</li></ul>",
        );
        let all: Vec<_> = list
            .iter()
            .map(|c| (c.start as u32, c.title.as_str()))
            .collect();
        assert_eq!(all, [(0, "Start"), (62, "News"), (3723, "End")]);
        assert_eq!(
            in_notes("We begin at 10:30 today.\n10:30 Doors open"),
            Vec::new()
        );
        assert_eq!(in_notes("0:10 a<br>0:05 b"), Vec::new());
    }
}
