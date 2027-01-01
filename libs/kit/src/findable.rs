//! What a program has that people can search for, such as contacts. `byo-search` asks for it, see “What apps have” in
//! `services/search/SEARCH.md`. Never passwords, or anything that someone wouldn't want to come up while others look at the screen.

use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash as _, Hasher as _};

use byo::Prop;

use crate::localized::Domain;
use crate::out::{SharedOut, flag, val};
use crate::props::{get, has, number};

/// The ID of the object in programs that have only one
pub const ID: &str = "findable";

/// How much one answer has at most, in bytes
const LARGEST: usize = 256 * 1024;
/// Longer texts are cut, also in bytes.
const LONGEST: usize = 4096;

#[derive(Debug, Clone, Default)]
pub struct Item {
    /// What it is called here. It has to stay the same.
    pub key: String,
    /// `contact`, `event`, `reminder`, `mail`, `bookmark`, `history`, `setting`, `message` or `item`
    pub kind: &'static str,
    pub title: String,
    /// Who is in it, one per line
    pub people: String,
    /// In seconds since 1970
    pub date: Option<i64>,
    pub text: String,
    /// What the app opens for it, which it gets with `!open`
    pub uri: String,
}

fn quoted(text: &str) -> String {
    let text = &text[..text.floor_char_boundary(LONGEST)];
    serde_json::Value::from(text.replace(|c: char| c.is_control() && c != '\n', " ")).to_string()
}

impl Item {
    fn line(&self) -> String {
        let parts = [
            ("key", self.key.as_str()),
            ("kind", self.kind),
            ("title", &self.title),
            ("people", &self.people),
            ("text", &self.text),
            ("uri", &self.uri),
        ];
        let parts = parts.into_iter().filter(|(_, text)| !text.is_empty());
        let mut parts: Vec<_> = parts
            .map(|(name, text)| format!("\"{name}\":{}", quoted(text)))
            .collect();
        parts.extend(self.date.map(|d| format!("\"date\":{d}")));
        format!("{{{}}}", parts.join(","))
    }
}

pub struct Findable {
    out: SharedOut,
    id: &'static str,
    texts: Domain,
    label: &'static str,
    app: &'static str,
    /// Another one each time that the program runs, as the numbers begin again
    run: u64,
    /// Of the last change
    last: u64,
    /// By key: the number of its last change, and its line, or `None` if it is gone
    all: BTreeMap<String, (u64, Option<String>)>,
    version: u64,
}

impl Findable {
    /// `app` is the ID of the one that opens what is in it.
    /// `label` is marked with [`tr_later!`](crate::tr_later) by the program whose `texts` it is: `here!()`.
    pub fn new(out: SharedOut, texts: Domain, label: &'static str, app: &'static str) -> Self {
        let mut hash = std::hash::DefaultHasher::new();
        (std::process::id(), std::time::SystemTime::now()).hash(&mut hash);
        Self {
            out,
            id: ID,
            texts,
            label,
            app,
            run: hash.finish(),
            last: 0,
            all: BTreeMap::new(),
            version: 0,
        }
    }

    /// Another ID, for programs with several
    pub fn called(self, id: &'static str) -> Self {
        Self { id, ..self }
    }

    /// This is all that there is now.
    pub fn set(&mut self, items: impl IntoIterator<Item = Item>) {
        let mut there = HashSet::new();
        for item in items {
            let line = item.line();
            let old = self.all.get(&item.key);
            if old.is_none_or(|(_, old)| old.as_ref() != Some(&line)) {
                self.last += 1;
                self.all.insert(item.key.clone(), (self.last, Some(line)));
            }
            there.insert(item.key);
        }
        for (key, (number, line)) in &mut self.all {
            if line.is_some() && !there.contains(key) {
                self.last += 1;
                (*number, *line) = (self.last, None);
            }
        }
        // By what is in it, so that nothing has to be asked again only because the program has started again
        let mut hash = std::hash::DefaultHasher::new();
        for (key, line) in self
            .all
            .iter()
            .filter_map(|(k, (_, line))| Some((k, line.as_ref()?)))
        {
            (key, line).hash(&mut hash);
        }
        let version = hash.finish() | 1;
        if version != self.version {
            self.version = version;
            let props = [
                val("label", self.texts.of(self.label)),
                val("app-id", self.app),
                val("version", format!("{version:x}")),
            ];
            self.out
                .batch(|em| em.upsert("search-source", self.id, &props));
        }
    }

    /// The answer to `?changes`
    pub fn changes(&self, props: &[Prop]) -> Vec<Prop> {
        let since = get(props, "since").unwrap_or_default();
        let parsed = since.split_once(':').and_then(|(run, number)| {
            Some((
                u64::from_str_radix(run, 16).ok()?,
                number.parse::<u64>().ok()?,
            ))
        });
        let since = match (since, parsed) {
            ("", _) => 0,
            (_, Some((run, number))) if run == self.run => number,
            _ => return vec![flag("reset")],
        };
        let limit = number(props, "limit").unwrap_or(200.0).clamp(1.0, 1000.0) as usize;
        let mut new: Vec<_> = self
            .all
            .iter()
            .filter(|(_, (number, _))| *number > since)
            .collect();
        new.sort_by_key(|(_, (number, _))| *number);
        let (mut items, mut size, mut next) = (Vec::new(), 0, since);
        for (key, (number, line)) in new.iter().take(limit) {
            let line = match line {
                Some(line) => line.clone(),
                None => format!("{{\"key\":{},\"gone\":true}}", quoted(key)),
            };
            size += line.len();
            if size > LARGEST && !items.is_empty() {
                break;
            }
            items.push(line);
            next = *number;
        }
        let has_more = items.len() < new.len();
        let mut answer = vec![
            val("items", items.join("\n")),
            val("next", format!("{:x}:{next}", self.run)),
        ];
        answer.extend(has_more.then(|| flag("more")));
        answer
    }

    /// Answers a request if it is about this. `target` is what it is for.
    pub fn answer(&self, kind: &str, seq: u64, target: &str, props: &[Prop]) -> bool {
        let is_ours = kind == "changes" && target.rsplit(':').next() == Some(self.id);
        if is_ours {
            let answer = self.changes(props);
            debug_assert!(has(&answer, "reset") || has(&answer, "next"));
            self.out.batch(|em| em.response("changes", seq, &answer));
        }
        is_ours
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::test_out;

    fn item(key: &str, title: &str) -> Item {
        Item {
            key: key.into(),
            kind: "contact",
            title: title.into(),
            uri: format!("a:{key}"),
            ..Item::default()
        }
    }

    #[test]
    fn tells_what_has_changed() {
        let (out, take) = test_out();
        let mut all = Findable::new(out, crate::here!(), "Contacts", "a");
        all.set([
            item("1", "Ana \"A\"\nLee"),
            item("2", "Bo"),
            item("3", "Cy"),
        ]);
        assert!(take().contains("+search-source findable label=Contacts app-id=a version="));
        let answer = all.changes(&[val("since", ""), val("limit", "2")]);
        assert!(has(&answer, "more"));
        assert_eq!(
            get(&answer, "items").unwrap().lines().next().unwrap(),
            r#"{"key":"1","kind":"contact","title":"Ana \"A\"\nLee","uri":"a:1"}"#
        );
        let next = get(&answer, "next").unwrap().to_owned();
        let answer = all.changes(&[val("since", next)]);
        assert!(!has(&answer, "more"));
        let next = get(&answer, "next").unwrap().to_owned();
        // Nothing is new.
        all.set([
            item("1", "Ana \"A\"\nLee"),
            item("2", "Bo"),
            item("3", "Cy"),
        ]);
        assert_eq!(take(), "");
        all.set([item("1", "Ana \"A\"\nLee"), item("2", "Boo")]);
        let answer = all.changes(&[val("since", next)]);
        let items: Vec<_> = get(&answer, "items").unwrap().lines().collect();
        assert_eq!(items.len(), 2);
        assert_eq!(items[1], r#"{"key":"3","gone":true}"#);
        assert!(has(&all.changes(&[val("since", "77:1")]), "reset"));
        assert!(has(&all.changes(&[val("since", "x")]), "reset"));
    }
}
