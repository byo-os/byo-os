//! What is said in an episode: WebVTT, SRT, the JSON of Podcasting 2.0, HTML and plain text

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chapters::time;
use crate::markup::{self, Element, Node};
use crate::{entities, json};

const MOST: usize = 100_000;

/// Something that someone says
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    /// In seconds. Without it, nobody knows when it is said.
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub speaker: String,
    pub text: String,
}

/// `kind` is the `Content-Type`, or the type from the feed if the server says nothing useful.
pub fn parse(data: &[u8], kind: &str) -> Vec<Line> {
    let text = markup::text_of(data, kind);
    let start = text.trim_start_matches('\u{feff}').trim_start();
    let mut lines = if start.starts_with('{') {
        of_json(start)
    } else if start.starts_with("WEBVTT") || start.contains(" --> ") && !start.starts_with('<') {
        of_cues(start)
    } else if start.starts_with('<') || kind.contains("html") {
        of_html(start)
    } else {
        start
            .split("\n\n")
            .map(|p| line(p, String::new()))
            .collect()
    };
    lines.retain(|l| !l.text.is_empty());
    lines.truncate(MOST);
    lines
}

fn line(text: &str, speaker: String) -> Line {
    Line {
        text: text.split_whitespace().collect::<Vec<_>>().join(" "),
        speaker,
        ..Line::default()
    }
}

fn of_json(text: &str) -> Vec<Line> {
    let file: Value = serde_json::from_str(text).unwrap_or_default();
    let list = file["segments"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let one = |value: &Value| Line {
        start: json::number(&value["startTime"]),
        end: json::number(&value["endTime"]),
        ..line(
            value["body"].as_str().unwrap_or_default(),
            markup::line(value["speaker"].as_str().unwrap_or_default()),
        )
    };
    list.iter().take(MOST).map(one).collect()
}

/// SRT is nearly the same as WebVTT.
fn of_cues(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut rest = text.lines().peekable();
    while let Some(head) = rest.next() {
        let Some((start, end)) = head.split_once("-->") else {
            continue;
        };
        let end = end.split_whitespace().next().unwrap_or_default();
        let mut said = String::new();
        while let Some(more) = rest.next_if(|l| !l.trim().is_empty() && !l.contains("-->")) {
            said += more;
            said.push('\n');
        }
        let (speaker, said) = speaker(&said);
        lines.push(Line {
            start: time(start),
            end: time(end),
            ..line(&said, speaker)
        });
    }
    lines
}

/// `<v Ana>Hello` or `Ana: Hello`, and other tags in it are left out.
fn speaker(text: &str) -> (String, String) {
    let mut name = String::new();
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('<') {
        out += before;
        let Some((tag, after)) = after.split_once('>') else {
            out.push('<');
            rest = after;
            break;
        };
        if let Some(voice) = tag.strip_prefix("v ").filter(|_| name.is_empty()) {
            name = markup::line(voice);
        }
        rest = after;
    }
    out += rest;
    let out = entities::decode(&out);
    if name.is_empty()
        && let Some((first, said)) = out.split_once(": ")
        && first.len() <= 40
        && first.split(' ').count() <= 3
        && first.starts_with(char::is_uppercase)
        && !first.contains(['.', ',', '?', '!'])
    {
        return (first.trim().to_owned(), said.to_owned());
    }
    (name, out)
}

/// `<cite>Ana:</cite><time>0:01</time><p>Hello</p>`, in any order that makes sense
fn of_html(text: &str) -> Vec<Line> {
    fn walk(element: &Element, lines: &mut Vec<Line>, next: &mut Line) {
        for child in &element.children {
            match child {
                Node::Element(e) if e.name == "cite" => {
                    next.speaker = markup::line(&e.text()).trim_end_matches(':').to_owned();
                }
                Node::Element(e) if e.name == "time" => next.start = time(&e.text()),
                Node::Element(e) if markup::is_hidden(&e.name) => {}
                Node::Element(e) if e.name == "p" => {
                    let mut inner = Line::default();
                    let mut rest = e.clone();
                    rest.children.retain(|n| match n {
                        Node::Element(e) if e.name == "cite" => {
                            inner.speaker =
                                markup::line(&e.text()).trim_end_matches(':').to_owned();
                            false
                        }
                        Node::Element(e) if e.name == "time" => {
                            inner.start = time(&e.text());
                            false
                        }
                        _ => true,
                    });
                    let before = std::mem::take(next);
                    let speaker = if inner.speaker.is_empty() {
                        before.speaker
                    } else {
                        inner.speaker
                    };
                    lines.push(Line {
                        start: inner.start.or(before.start),
                        ..line(&rest.text(), speaker)
                    });
                }
                Node::Element(e) => walk(e, lines, next),
                Node::Text(text) if !text.trim().is_empty() => {
                    let before = std::mem::take(next);
                    lines.push(Line {
                        start: before.start,
                        ..line(text, before.speaker)
                    });
                }
                Node::Text(_) => {}
            }
        }
    }
    let mut lines = Vec::new();
    walk(&markup::html(text), &mut lines, &mut Line::default());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short(data: &str, kind: &str) -> Vec<(Option<u32>, String, String)> {
        let lines = parse(data.as_bytes(), kind).into_iter();
        lines
            .map(|l| (l.start.map(|s| s as u32), l.speaker, l.text))
            .collect()
    }

    fn one(start: Option<u32>, speaker: &str, text: &str) -> (Option<u32>, String, String) {
        (start, speaker.into(), text.into())
    }

    #[test]
    fn all_kinds() {
        let said = [
            one(Some(1), "Ana", "Hello & welcome"),
            one(Some(62), "", "Thanks"),
        ];
        let vtt = "WEBVTT\n\nNOTE x\n\n1\n00:01.000 --> 00:02.000 align:start\n<v Ana>Hello\n<i>&amp;</i> welcome\n\n01:02.5 --> 01:03.000\nThanks\n";
        assert_eq!(short(vtt, "text/vtt"), said);
        let srt = "1\r\n00:00:01,000 --> 00:00:02,000\r\nAna: Hello & welcome\r\n\r\n2\r\n00:01:02,500 --> 00:01:03,000\r\nThanks\r\n";
        assert_eq!(short(srt, "application/x-subrip"), said);
        let json = r#"{"version":"1.0.0","segments":[{"speaker":"Ana","startTime":1.0,"endTime":2,"body":"Hello & welcome"},
            {"startTime":62.5,"body":"Thanks"}]}"#;
        assert_eq!(short(json, "application/json"), said);
        let html = "<cite>Ana:</cite> <time>0:01</time><p>Hello &amp; <b>welcome</b></p><p><time>1:02</time>Thanks</p>";
        assert_eq!(short(html, "text/html"), said);
        assert_eq!(
            short("One\ntwo\n\nThree", "text/plain"),
            [one(None, "", "One two"), one(None, "", "Three")]
        );
        assert!(short("{", "application/json").is_empty());
        assert!(short("", "").is_empty());
    }

    #[test]
    fn who_speaks() {
        assert_eq!(speaker("Note this. It is so: yes").0, "");
        assert_eq!(speaker("At 5: we go").0, "At 5");
        assert_eq!(speaker("a <b"), (String::new(), "a <b".into()));
    }
}
