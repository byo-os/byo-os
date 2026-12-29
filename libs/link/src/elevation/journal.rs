//! What people from elsewhere did here with more rights. Each line has the hash of the one before it, so nobody can change or take out one without
//! that being seen, and the newest hash can be given to others, so that lines can't be missing at the end either.
//!
//! Whoever has all rights on this computer can still write a new one. Then the hashes that others have don't fit.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::{AccountId, DeviceId, Error, OpHash, Result, plain_name};

const LONGEST_TEXT: usize = 4096;
const LARGEST_LINE: usize = 32 << 10;
/// A file has at most so many. Then a new one begins, which goes on with the last hash.
pub const MOST_LINES: usize = 50_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "did", rename_all = "kebab-case")]
pub enum Did {
    /// `by`: someone else than the person here who has agreed.
    Began {
        management: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<DeviceId>,
    },
    Refused,
    /// Such as `restart`, or `install` with what.
    Task {
        task: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        about: String,
    },
    Command {
        text: String,
    },
    /// What was pressed.
    Pressed {
        text: String,
    },
    Ended {
        why: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub number: u64,
    /// The hash of the line before, or zeros.
    before: OpHash,
    /// Seconds since 1970, by the clock of this device.
    pub time: u64,
    pub session: u64,
    pub device: DeviceId,
    pub person: AccountId,
    /// As they were called then.
    pub name: String,
    #[serde(flatten)]
    pub did: Did,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Journal {
    lines: Vec<Line>,
    /// How many there were, also in files before this one, and the hash of the last.
    count: u64,
    last: OpHash,
}

fn hash(line: &str) -> OpHash {
    OpHash(blake3::derive_key(
        "byo-link journal of management v1",
        line.as_bytes(),
    ))
}

/// Everything stays readable, but on one line, and nobody can hide something with invisible characters.
fn plain(text: &str) -> String {
    let mut plain = String::new();
    for one in text.chars() {
        let shown: Cow<str> = match one {
            '\\' => "\\\\".into(),
            ' ' => " ".into(),
            _ if one.is_control()
                || one.is_whitespace()
                || plain_name(&one.to_string()).is_empty() =>
            {
                one.escape_unicode().to_string().into()
            }
            _ => one.to_string().into(),
        };
        if plain.len() + shown.len() > LONGEST_TEXT {
            plain.push('…');
            break;
        }
        plain.push_str(&shown);
    }
    plain
}

impl Default for Journal {
    fn default() -> Self {
        Journal {
            lines: Vec::new(),
            count: 0,
            last: OpHash([0; 32]),
        }
    }
}

impl Journal {
    /// Reads a file. `after` is the end of the file before it, if there is one. An error means that something was changed, which has to be shown.
    /// The last line can be cut off by a crash: then `true` comes with it, and the file has to be written again from `text`.
    pub fn parse(text: &str, after: Option<(u64, OpHash)>) -> Result<(Journal, bool)> {
        let mut journal = Journal::after(after);
        let wrong = Error::Malformed("the log of who has managed this device");
        let (whole, rest) = text
            .rsplit_once('\n')
            .map_or(("", text), |(whole, rest)| (whole, rest));
        if !whole.is_empty() {
            for text in whole.split('\n') {
                if text.len() > LARGEST_LINE || journal.lines.len() >= MOST_LINES {
                    return Err(Error::TooLarge);
                }
                let line: Line = serde_json::from_str(text).map_err(|_| wrong.clone())?;
                if line.number != journal.count || line.before != journal.last {
                    return Err(wrong);
                }
                journal.keep(line, text);
            }
        }
        Ok((journal, !rest.is_empty()))
    }

    /// An empty one, which goes on after another file.
    pub fn after(end: Option<(u64, OpHash)>) -> Journal {
        let (count, last) = end.unwrap_or((0, OpHash([0; 32])));
        Journal {
            lines: Vec::new(),
            count,
            last,
        }
    }

    fn keep(&mut self, line: Line, text: &str) {
        self.lines.push(line);
        self.count = self.count.saturating_add(1);
        self.last = hash(text);
    }

    /// Gives what has to be put at the end of the file, with a line break, before it is done. What can't be written down must not happen. `Full`:
    /// begin a new file with `after`.
    #[must_use = "it has to be written into the file"]
    pub fn add(
        &mut self,
        time: u64,
        session: u64,
        who: (DeviceId, AccountId),
        name: &str,
        did: Did,
    ) -> Result<String> {
        if self.lines.len() >= MOST_LINES {
            return Err(Error::Full);
        }
        let did = match did {
            Did::Task { task, about } => Did::Task {
                task: plain(&task),
                about: plain(&about),
            },
            Did::Command { text } => Did::Command { text: plain(&text) },
            Did::Pressed { text } => Did::Pressed { text: plain(&text) },
            Did::Ended { why } => Did::Ended { why: plain(&why) },
            other => other,
        };
        let (device, person) = who;
        let line = Line {
            number: self.count,
            before: self.last,
            time,
            session,
            device,
            person,
            name: plain_name(name),
            did,
        };
        let mut text = serde_json::to_string(&line).map_err(|_| Error::TooLarge)?;
        self.keep(line, &text);
        text.push('\n');
        Ok(text)
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// How many lines there are, and the hash of the last one, for others to keep.
    pub fn end(&self) -> (u64, OpHash) {
        (self.count, self.last)
    }

    /// Whether this has all that there was when someone got `end`. None if that was in a file before this one.
    pub fn has(&self, end: (u64, OpHash)) -> Option<bool> {
        let (count, last) = end;
        if count > self.count {
            return Some(false);
        }
        if count == self.count {
            return Some(last == self.last);
        }
        // The line after it has its hash.
        let first = self.count - self.lines.len() as u64;
        let at = usize::try_from(count.checked_sub(first)?).ok()?;
        self.lines.get(at).map(|line| line.before == last)
    }

    /// The whole file.
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .filter_map(|line| Some(serde_json::to_string(line).ok()? + "\n"))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHO: (DeviceId, AccountId) = (DeviceId([1; 32]), AccountId([2; 32]));

    fn three() -> (Journal, String) {
        let (mut journal, mut text) = (Journal::default(), String::new());
        for did in [
            Did::Began {
                management: true,
                by: None,
            },
            Did::Command {
                text: "apt update\nrm x \u{202e}y".into(),
            },
            Did::Ended {
                why: "stopped".into(),
            },
        ] {
            text += &journal.add(1000, 7, WHO, "Sam", did).unwrap();
        }
        (journal, text)
    }

    #[test]
    fn reading_what_was_written() {
        let (journal, text) = three();
        assert_eq!(text.lines().count(), 3);
        assert_eq!(journal.text(), text);
        assert_eq!(Journal::parse(&text, None), Ok((journal.clone(), false)));
        let Did::Command { text: command } = &journal.lines()[1].did else {
            panic!()
        };
        assert_eq!(command, "apt update\\u{a}rm x \\u{202e}y");
        assert_eq!(
            Journal::parse("", None).unwrap(),
            (Journal::default(), false)
        );
    }

    #[test]
    fn nothing_can_be_changed() {
        let (journal, text) = three();
        let lines: Vec<&str> = text.lines().collect();
        assert!(Journal::parse(&text.replace("apt", "cat"), None).is_err());
        assert!(Journal::parse(&format!("{}\n{}\n", lines[0], lines[2]), None).is_err());
        assert!(Journal::parse(&format!("{}\n{}\n", lines[1], lines[2]), None).is_err());
        assert!(
            Journal::parse(&format!("{}\n{}\n{}\n", lines[0], lines[2], lines[1]), None).is_err()
        );
        assert!(Journal::parse(&format!("{text}\n"), None).is_err());
        // Missing at the end is only seen by those who know the end.
        let (short, _) = Journal::parse(&format!("{}\n{}\n", lines[0], lines[1]), None).unwrap();
        assert_eq!(short.has(journal.end()), Some(false));
        assert_eq!(journal.has(short.end()), Some(true));
        assert_eq!(journal.has(journal.end()), Some(true));
        assert_eq!(journal.has((2, OpHash([9; 32]))), Some(false));
    }

    #[test]
    fn a_crash_while_writing() {
        let (journal, text) = three();
        let first = text.find('\n').unwrap() + 1;
        for end in first..text.len() {
            let (read, is_cut) = Journal::parse(&text[..end], None).unwrap();
            assert_eq!(is_cut, !text[..end].ends_with('\n'));
            assert_eq!(journal.has(read.end()), Some(true));
        }
    }

    #[test]
    fn several_files() {
        let (journal, _) = three();
        let mut next = Journal::after(Some(journal.end()));
        let text = next.add(2000, 8, WHO, "Sam", Did::Refused).unwrap();
        assert_eq!(next.lines()[0].number, 3);
        assert!(Journal::parse(&text, Some(journal.end())).is_ok());
        assert!(Journal::parse(&text, None).is_err());
        assert_eq!(next.has((1, OpHash([9; 32]))), None);
        assert_eq!(next.has(journal.end()), Some(true));
    }
}
