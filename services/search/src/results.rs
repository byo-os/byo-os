//! What an app has, as it says it, and what those who ask get to see.

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::extract::clean;
use crate::kinds::Kind;

const MOST_KEY: usize = 250;
const MOST_LINE: usize = 500;
const MOST_URI: usize = 2000;
const MOST_TEXT: usize = 64 * 1024;

/// Something that an app has, such as a mail or a contact
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// What the app calls it
    pub key: String,
    pub kind: Kind,
    pub title: String,
    /// Who is in it: senders, guests, authors, one per line
    pub people: String,
    /// In seconds since 1970
    pub date: Option<i64>,
    pub text: String,
    /// What opens it, in this app only
    pub uri: String,
    /// It isn't there any more.
    pub is_gone: bool,
}

#[derive(Deserialize)]
#[serde(default)]
struct Raw {
    key: String,
    kind: String,
    title: String,
    people: String,
    date: Value,
    text: String,
    uri: String,
    gone: bool,
}

impl Default for Raw {
    fn default() -> Self {
        Self {
            key: String::new(),
            kind: String::new(),
            title: String::new(),
            people: String::new(),
            date: Value::Null,
            text: String::new(),
            uri: String::new(),
            gone: false,
        }
    }
}

/// `2026-12-29`, `2026-12-29T10:00` or seconds since 1970
fn date(value: &Value) -> Option<i64> {
    if let Some(number) = value.as_i64() {
        return (-100_000_000_000..=100_000_000_000)
            .contains(&number)
            .then_some(number);
    }
    let text = value.as_str()?;
    let time: DateTime = match text.parse::<DateTime>() {
        Ok(time) => time,
        Err(_) => text.parse::<Date>().ok()?.into(),
    };
    Some(
        time.to_zoned(TimeZone::system())
            .ok()?
            .timestamp()
            .as_second(),
    )
}

impl Item {
    /// One line of JSON. `None` if it isn't one, or has nothing that one could open or see.
    pub fn parse(line: &str) -> Option<Self> {
        let raw: Raw = serde_json::from_str(line).ok()?;
        let line = |text: &str| clean(text, MOST_LINE).replace('\n', " ");
        // One that was cut would be the key of something else.
        let is_whole = |text: &str, most| text.len() <= most && !text.contains(char::is_control);
        if raw.key.is_empty() || !is_whole(&raw.key, MOST_KEY) || !is_whole(&raw.uri, MOST_URI) {
            return None;
        }
        let item = Self {
            kind: Kind::of_item(&raw.kind),
            title: line(&raw.title),
            people: clean(&raw.people, 4 * MOST_LINE),
            date: date(&raw.date),
            text: clean(&raw.text, MOST_TEXT),
            uri: raw.uri,
            is_gone: raw.gone,
            key: raw.key,
        };
        (item.is_gone || !item.title.is_empty() && !item.uri.is_empty()).then_some(item)
    }

    pub fn parse_all(text: &str, most: usize) -> Vec<Self> {
        text.lines().filter_map(Self::parse).take(most).collect()
    }
}

#[allow(clippy::ptr_arg)] // serde wants it like this.
fn is_empty(text: &String) -> bool {
    text.is_empty()
}

/// One result, as a line of JSON in `results`. Everything in it is only text to be shown, except for `path`, `place` and `uri`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hit {
    pub kind: String,
    pub title: String,
    /// The folder of a file, or who is in a mail
    #[serde(skip_serializing_if = "is_empty")]
    pub detail: String,
    #[serde(skip_serializing_if = "is_empty")]
    pub snippet: String,
    /// A file on this computer
    #[serde(skip_serializing_if = "is_empty")]
    pub path: String,
    /// A file on another one, such as `remote://laptop/home/ana/a.txt`
    #[serde(skip_serializing_if = "is_empty")]
    pub place: String,
    /// What to open, only in `app`
    #[serde(skip_serializing_if = "is_empty")]
    pub uri: String,
    #[serde(skip_serializing_if = "is_empty")]
    pub app: String,
    /// The object that it is from, and what that is called
    #[serde(skip_serializing_if = "is_empty")]
    pub source: String,
    #[serde(skip_serializing_if = "is_empty")]
    pub label: String,
    /// The ID and name of another device
    #[serde(skip_serializing_if = "is_empty")]
    pub device: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<i64>,
    pub score: f64,
}

/// As lines of JSON, which have no line breaks in them
pub fn lines(hits: &[Hit]) -> String {
    let all: Vec<String> = hits
        .iter()
        .filter_map(|h| serde_json::to_string(h).ok())
        .collect();
    all.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_apps_say() {
        let item = Item::parse(
            r#"{"key":"1","kind":"mail","title":"Hello\nyou","people":"Ana","date":1766966400,"uri":"mail:1","new":true}"#,
        )
        .unwrap();
        assert_eq!((item.kind, item.title.as_str()), (Kind::Mail, "Hello you"));
        assert_eq!(item.date, Some(1_766_966_400));
        for bad in [
            "",
            "[]",
            r#"{"key":""}"#,
            r#"{"key":"1","title":"x"}"#,
            r#"{"key":"1","uri":"a:b"}"#,
            r#"{"key":"1\n","gone":true}"#,
        ] {
            assert_eq!(Item::parse(bad), None, "{bad}");
        }
        assert!(Item::parse(r#"{"key":"1","gone":true}"#).unwrap().is_gone);
        // It can't pretend to be a file.
        let item = Item::parse(r#"{"key":"1","kind":"folder","title":"x","uri":"a:b"}"#).unwrap();
        assert_eq!(item.kind, Kind::Item);
        assert_eq!(date(&"2026-13-01".into()), None);
        assert!(date(&"2026-12-01".into()).is_some() && date(&"2026-12-01T10:00".into()).is_some());
        assert_eq!(date(&i64::MAX.into()), None);
    }

    #[test]
    fn one_line_each() {
        let hit = Hit {
            title: "a\nb".into(),
            ..Hit::default()
        };
        assert_eq!(lines(&[hit.clone(), hit]).lines().count(), 2);
    }
}
