//! Conversations and messages as `byo-messages` tells them, and how they are arranged. Nothing here draws or asks.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::ops::Range;

use byo_kit::formats;
use byo_kit::objects::{Object, is, text};
use byo_kit::{tr, trc, trn};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;

/// What the same person has written within this many seconds belongs together.
const TOGETHER: i64 = 5 * 60;
/// Links in one message that can be opened
const MOST_LINKS: usize = 50;

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Message {
    pub id: String,
    pub conversation: String,
    pub time: i64,
    pub text: String,
    pub own: bool,
    pub by: String,
    pub name: String,
    pub edited: bool,
    pub gone: bool,
    pub reply: Option<Reply>,
    pub files: Vec<File>,
    pub reactions: Vec<Reaction>,
    /// `waiting`, `sent`, `delivered`, `read` or `failed`
    pub state: String,
    pub reason: String,
    /// Who it waits for
    #[serde(rename = "for")]
    pub waits_for: Vec<String>,
    pub read_by: Vec<String>,
    /// Of the conversation, if this was found
    pub title: String,
}

/// What a message answers. Neither is there if that message isn't.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Reply {
    pub id: String,
    pub name: Option<String>,
    pub own: bool,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct File {
    pub name: String,
    pub size: i64,
    pub kind: String,
    /// Where it is, if it is here
    pub path: Option<String>,
    /// What `byo-transfer` says about it, or `sending`
    pub state: String,
    pub done: i64,
}

impl File {
    pub fn is_picture(&self) -> bool {
        self.kind.starts_with("image/")
    }

    /// How far it is, if it is on its way here
    pub fn share(&self) -> Option<f64> {
        let is_coming = matches!(&*self.state, "active" | "waiting" | "paused");
        (is_coming && self.size > 0).then(|| (self.done as f64 / self.size as f64).clamp(0.0, 1.0))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Reaction {
    pub with: String,
    pub names: Vec<String>,
    pub own: bool,
}

/// IDs become parts of our own, so nothing else can be in them.
fn is_id(id: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    (1..=120).contains(&id.len()) && id.bytes().all(is_fine)
}

/// The answer to a request, without what makes no sense. `None` if none of it does.
pub fn read_messages(json: &str) -> Option<Vec<Message>> {
    let mut all: Vec<Message> = serde_json::from_str(json).ok()?;
    let mut seen = HashSet::new();
    all.retain(|m| is_id(&m.id) && seen.insert(m.id.clone()));
    Some(all)
}

/// Older ones come before those that are there.
pub fn put_before(messages: &mut Vec<Message>, mut older: Vec<Message>) {
    let known: HashSet<&str> = messages.iter().map(|m| &*m.id).collect();
    older.retain(|m| !known.contains(&*m.id));
    drop(known);
    older.append(messages);
    *messages = older;
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub is_group: bool,
    /// The ID of the person or group of `byo-devices`
    pub who: String,
    /// All others in it
    pub names: Vec<String>,
    pub unread: u64,
    pub version: String,
    pub time: i64,
    pub last: String,
    /// Who has written that. It is empty if that was someone here.
    pub last_by: String,
    pub writing: Vec<String>,
    pub is_muted: bool,
    pub is_pinned: bool,
    pub is_closed: bool,
    pub is_empty: bool,
}

fn lines(text: &str) -> Vec<String> {
    let all = text.lines().filter(|l| !l.is_empty());
    all.map(str::to_owned).collect()
}

/// IDs of others have the name of the program in front.
pub fn bare(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

impl Conversation {
    pub fn read(object: &Object) -> Option<Self> {
        let id = bare(&object.id).to_owned();
        let is_group = text(object, "kind") == "group";
        let of = |name| text(object, name).to_owned();
        is_id(&id).then(|| Self {
            who: of(if is_group { "group" } else { "person" }),
            title: of("title"),
            names: lines(text(object, "names")),
            unread: text(object, "unread").parse().unwrap_or(0),
            version: of("version"),
            time: text(object, "time").parse().unwrap_or(0),
            last: of("last"),
            last_by: of("last-by"),
            writing: lines(text(object, "writing")),
            is_muted: is(object, "muted"),
            is_pinned: is(object, "pinned"),
            is_closed: is(object, "closed"),
            is_empty: is(object, "empty"),
            is_group,
            id,
        })
    }

    /// The last message in one line
    pub fn preview(&self) -> String {
        match (&*self.last_by, self.is_group) {
            _ if self.is_empty => String::new(),
            ("", _) => tr!("You: {text}", text = self.last),
            (by, true) => format!("{by}: {}", self.last),
            _ => self.last.clone(),
        }
    }
}

/// Those that are pinned are first, and then the newest ones.
pub fn sort(all: &mut [Conversation]) {
    all.sort_by_cached_key(|c| {
        (
            !c.is_pinned,
            Reverse(c.time),
            c.title.to_lowercase(),
            c.id.clone(),
        )
    });
}

/// `Ana`, `Ana and Ben`, `Ana, Ben and 3 others`
pub fn names(all: &[String]) -> String {
    match all {
        [first, second, rest @ ..] if rest.len() > 1 => trn!(
            "{first}, {second} and {count} other",
            "{first}, {second} and {count} others",
            rest.len(),
            first,
            second
        ),
        _ => formats::list(all),
    }
}

pub fn writing(all: &[String]) -> String {
    match all {
        [] => String::new(),
        [_] => tr!("{person} is writing…", person = names(all)),
        _ => tr!("{people} are writing…", people = names(all)),
    }
}

/// What is said below the last message of someone here
pub fn status(message: &Message, is_group: bool) -> String {
    match &*message.state {
        "waiting" if message.waits_for.is_empty() => tr!("Waiting for the other devices").into(),
        "waiting" => tr!("Waiting for {people}", people = names(&message.waits_for)),
        // Translators: The state of a message
        "sent" => tr!("Sent").into(),
        "failed" => match (is_group, message.waits_for.is_empty()) {
            (true, false) => tr!(
                "Not delivered to {people}",
                people = names(&message.waits_for)
            ),
            _ => tr!("Not delivered").into(),
        },
        // Translators: The other person has read this message.
        "read" => trc!("state", "Read").into(),
        "delivered" if is_group && !message.read_by.is_empty() => {
            tr!("Read by {people}", people = names(&message.read_by))
        }
        // Translators: The state of a message
        "delivered" => tr!("Delivered").into(),
        _ => String::new(),
    }
}

// -- Time ---------------------------------------------------------------------------------------

/// What time it is, and where. Tests have one of their own.
#[derive(Debug, Clone)]
pub struct Clock {
    pub now: i64,
    pub zone: TimeZone,
}

impl Clock {
    pub fn system() -> Self {
        Self {
            now: Timestamp::now().as_second(),
            zone: TimeZone::system(),
        }
    }

    fn at(&self, time: i64) -> Option<jiff::Zoned> {
        let time = Timestamp::from_second(time).ok()?;
        Some(time.to_zoned(self.zone.clone()))
    }

    pub fn time(&self, time: i64) -> String {
        let time = self.at(time);
        time.map_or(String::new(), |t| formats::time(&t, "%H:%M"))
    }

    /// `Today`, `Yesterday`, `24 Dec`, or with the year if it is another one
    pub fn day(&self, time: i64) -> String {
        let (Some(time), Some(now)) = (self.at(time), self.at(self.now)) else {
            return String::new();
        };
        let (date, today) = (time.date(), now.date());
        if date == today {
            return tr!("Today").into();
        }
        if date.tomorrow().is_ok_and(|d| d == today) {
            return tr!("Yesterday").into();
        }
        let usual = if date.year() == today.year() {
            "%-d %b"
        } else {
            "%-d %b %Y"
        };
        formats::time(date, usual)
    }

    /// For lists: the time today, and otherwise the day
    pub fn short(&self, time: i64) -> String {
        let day = |time: i64| self.at(time).map(|t| t.date());
        match day(time) == day(self.now) {
            _ if time <= 0 => String::new(),
            true => self.time(time),
            false => self.day(time),
        }
    }
}

// -- What a conversation looks like -------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum Line<'a> {
    /// A new day, with the message that follows
    Day(String, &'a str),
    /// What is below this is new.
    Unread,
    /// Whether it is the first and the last one of those that belong together
    Message(&'a Message, bool, bool),
}

fn is_together(clock: &Clock, one: &Message, two: &Message) -> bool {
    let is_same = one.own == two.own && one.by == two.by;
    is_same && (two.time - one.time).abs() <= TOGETHER && clock.day(one.time) == clock.day(two.time)
}

pub fn arrange<'a>(
    messages: &'a [Message],
    first_unread: Option<&str>,
    clock: &Clock,
) -> Vec<Line<'a>> {
    let mut all = Vec::with_capacity(messages.len() + 8);
    let mut day = String::new();
    for (i, message) in messages.iter().enumerate() {
        let new = clock.day(message.time);
        if new != day {
            all.push(Line::Day(new.clone(), &message.id));
            day = new;
        }
        let is_unread = first_unread == Some(&*message.id);
        if is_unread {
            all.push(Line::Unread);
        }
        let before = i.checked_sub(1).and_then(|i| messages.get(i));
        let after = messages.get(i + 1);
        let is_split = after.is_some_and(|m| first_unread == Some(&*m.id));
        let is_first = is_unread || before.is_none_or(|m| !is_together(clock, m, message));
        let is_last = is_split || after.is_none_or(|m| !is_together(clock, message, m));
        all.push(Line::Message(message, is_first, is_last));
    }
    all
}

/// Whether a text is only a few emoji, which are shown larger
pub fn is_emoji(text: &str) -> bool {
    let is_sign = |c: char| matches!(c, '\u{2600}'..='\u{27bf}' | '\u{2b00}'..='\u{2bff}' | '\u{1f300}'..='\u{1faff}' | '\u{1f1e6}'..='\u{1f1ff}');
    let is_joint = |c: char| matches!(c, '\u{fe0f}' | '\u{200d}') || c.is_whitespace();
    let signs = text.chars().filter(|c| is_sign(*c)).count();
    (1..=12).contains(&signs)
        && text.len() <= 100
        && text.chars().all(|c| is_sign(c) || is_joint(c))
}

/// Where the addresses of websites are, in characters. They are shown as they are, so nobody is led elsewhere.
pub fn links(text: &str) -> Vec<(Range<usize>, String)> {
    let mut all = Vec::new();
    let mut at = 0;
    for word in text.split_inclusive(char::is_whitespace) {
        let starts = ["https://", "http://"];
        let found = starts
            .iter()
            .filter_map(|s| Some((word.find(s)?, s.len())))
            .min();
        if let Some((start, length)) = found {
            let link = word[start..].trim_end();
            let link = &link[..link
                .find(['<', '>', '"', '“', '”', '»'])
                .unwrap_or(link.len())];
            let link = without_end(link);
            if link.len() > length {
                let from = at + word[..start].chars().count();
                all.push((from..from + link.chars().count(), link.to_owned()));
            }
        }
        at += word.chars().count();
    }
    all.truncate(MOST_LINKS);
    all
}

/// Without what belongs to the sentence around it
fn without_end(mut link: &str) -> &str {
    loop {
        let shorter = link.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '’', '*', ']']);
        // A bracket belongs to it if there is another one in it.
        let is_odd = shorter.matches(')').count() > shorter.matches('(').count();
        let shorter = shorter
            .strip_suffix(')')
            .filter(|_| is_odd)
            .unwrap_or(shorter);
        if shorter.len() == link.len() {
            return link;
        }
        link = shorter;
    }
}

/// One or two letters that stand for a name
pub fn initials(name: &str) -> String {
    let words = name
        .split_whitespace()
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()));
    let letters: Vec<char> = words.collect();
    let letters = match &letters[..] {
        [first, .., last] => vec![*first, *last],
        all => all.to_vec(),
    };
    letters.into_iter().flat_map(char::to_uppercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_120_800;

    fn clock() -> Clock {
        Clock {
            now: NOW,
            zone: TimeZone::UTC,
        }
    }

    fn message(id: &str, by: &str, time: i64) -> Message {
        Message {
            id: id.into(),
            own: by.is_empty(),
            by: by.into(),
            time,
            ..Message::default()
        }
    }

    #[test]
    fn what_is_read() {
        let json = r#"[
            {"id": "d-1", "time": 5, "text": "Hi", "by": "a", "name": "Ana", "unknown": 1,
             "reply": {"id": "d-0", "name": null, "own": false, "text": null},
             "files": [{"name": "a.png", "size": 10, "kind": "image/png", "state": "active", "done": 5}]},
            {"id": "d-2", "own": true, "state": "waiting", "for": ["Ana"], "read-by": ["Ben"]},
            {"id": "d-2", "text": "again"},
            {"id": "x y{", "text": "odd"},
            {"text": "none"}
        ]"#;
        let all = read_messages(json).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].reply.as_ref().unwrap().text, None);
        assert_eq!(all[0].files[0].share(), Some(0.5));
        assert_eq!((&*all[1].waits_for[0], &*all[1].read_by[0]), ("Ana", "Ben"));
        assert_eq!(read_messages("{"), None);
    }

    #[test]
    fn older_ones_come_first_and_once() {
        let mut all = vec![message("c", "", 3), message("d", "", 4)];
        put_before(&mut all, vec![message("a", "", 1), message("c", "", 3)]);
        let ids: Vec<_> = all.iter().map(|m| &*m.id).collect();
        assert_eq!(ids, ["a", "c", "d"]);
    }

    #[test]
    fn days_and_what_belongs_together() {
        let all = [
            message("a", "ana", NOW - 86_400),
            message("b", "ana", NOW - 60),
            message("c", "ana", NOW - 30),
            message("d", "", NOW - 20),
            message("e", "ana", NOW - 10),
            message("f", "ana", NOW),
        ];
        let lines = arrange(&all, Some("f"), &clock());
        let shown = lines.iter().map(|line| match line {
            Line::Day(day, _) => day.clone(),
            Line::Unread => "new".into(),
            Line::Message(m, first, last) => format!("{} {first} {last}", m.id),
        });
        let expected = [
            "Yesterday",
            "a true true",
            "Today",
            "b true false",
            "c false true",
            "d true true",
            "e true true",
            "new",
            "f true true",
        ];
        assert_eq!(shown.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn what_is_said_about_it() {
        let mut m = Message {
            state: "waiting".into(),
            waits_for: vec!["Ana".into(), "Ben".into()],
            ..Message::default()
        };
        assert_eq!(status(&m, true), "Waiting for Ana and Ben");
        m.state = "failed".into();
        assert_eq!(status(&m, true), "Not delivered to Ana and Ben");
        assert_eq!(status(&m, false), "Not delivered");
        m.state = "delivered".into();
        assert_eq!(status(&m, true), "Delivered");
        m.read_by = vec!["Cid".into()];
        assert_eq!(status(&m, true), "Read by Cid");
        assert_eq!(status(&Message::default(), false), "");
        let many: Vec<String> = ["A", "B", "C", "D", "E"].map(String::from).into();
        assert_eq!(names(&many), "A, B and 3 others");
        assert_eq!(writing(&many[..1]), "A is writing…");
        assert_eq!(writing(&many[..2]), "A and B are writing…");
    }

    #[test]
    fn websites() {
        let text = "Größe: (https://x.org/a_(b)), http:// and https://y.org.\njavascript:x";
        let all = links(text);
        let urls: Vec<_> = all.iter().map(|(_, url)| &**url).collect();
        assert_eq!(urls, ["https://x.org/a_(b)", "https://y.org"]);
        let letters: Vec<char> = text.chars().collect();
        let shown: String = letters[all[1].0.clone()].iter().collect();
        assert_eq!(shown, "https://y.org");
    }

    #[test]
    fn small_things() {
        assert!(is_emoji("👍") && is_emoji("❤️ 👩\u{200d}👧"));
        assert!(!is_emoji("") && !is_emoji("12") && !is_emoji("👍 yes") && !is_emoji(" "));
        assert_eq!(initials("Ana Maria Silva"), "AS");
        assert_eq!(initials("ben"), "B");
        assert_eq!(initials("…"), "");
        assert_eq!(clock().short(NOW - 86_400), "Yesterday");
        assert_eq!(clock().short(0), "");
    }

    #[test]
    fn pinned_ones_are_first() {
        let new = |id: &str, time, is_pinned| Conversation {
            id: id.into(),
            time,
            is_pinned,
            ..Conversation::default()
        };
        let mut all = [new("a", 1, false), new("b", 3, false), new("c", 0, true)];
        sort(&mut all);
        assert_eq!(all.map(|c| c.id), ["c", "b", "a"]);
    }
}
