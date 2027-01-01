//! What a report says, and the page of GitHub that it is put into.

use byo_kit::page::cut;

/// Where everybody can see it. The page is only opened if someone has agreed to that.
const NEW_ISSUE: &str = "https://github.com/byo-os/byo-os/issues/new";

/// How long that address can be. GitHub takes about 8000 letters. Whoever isn't signed in comes to it over another
/// page, though, for which the address gets longer.
pub const MOST: usize = 6000;

/// How much of that the last lines of a log may have
pub const LOG: usize = 3000;

/// So many lines before the one that says what went wrong are of use, too.
const BEFORE: usize = 15;

/// Nobody reads longer lines.
const WIDE: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Crash,
    Problem,
    Suggestion,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub kind: Kind,
    /// The name of the app, or of a part of the desktop
    pub about: String,
    pub title: String,
    pub text: String,
    pub details: String,
}

impl Report {
    /// In Markdown. All of a report is in English, as it is for those who make this.
    pub fn body(&self) -> String {
        let about = &self.about;
        let mut body = match self.kind {
            Kind::Crash => format!("Crash of {about}\n"),
            Kind::Problem => format!("Problem with {about}\n"),
            Kind::Suggestion => format!("Suggestion for {about}\n"),
        };
        let (text, details) = (self.text.trim(), self.details.trim_end());
        if !text.is_empty() {
            body += &format!("\n{text}\n");
        }
        if !details.is_empty() {
            // Nothing in it is Markdown, whatever a program has written.
            let fence = "`".repeat(longest_run(details).max(2) + 1);
            body += &format!("\n### Details\n\n{fence}text\n{details}\n{fence}\n");
        }
        body
    }

    pub fn address(&self) -> String {
        let (title, body) = (encode(self.title.trim()), encode(&self.body()));
        format!("{NEW_ISSUE}?title={title}&body={body}")
    }

    /// About how many characters are too many for GitHub
    pub fn excess(&self) -> Option<usize> {
        let length = self.address().len();
        let over = length.checked_sub(MOST).filter(|over| *over > 0)?;
        // Many characters are longer in an address.
        let count = self.title.chars().count() + self.body().chars().count();
        Some((over * count).div_ceil(length).next_multiple_of(10))
    }

    /// The same as a file
    pub fn file(&self) -> String {
        format!("# {}\n\n{}", self.title.trim(), self.body())
    }

    /// What to call that, without its ending
    pub fn file_name(&self) -> String {
        let what = match self.kind {
            Kind::Crash => "Crash Report",
            Kind::Problem | Kind::Suggestion => "Feedback",
        };
        format!("{} {what}", self.about.replace(['/', ':'], "-"))
    }
}

/// How many backticks there are next to each other at most
fn longest_run(text: &str) -> usize {
    let runs = text.split(|c: char| c != '`').map(str::len);
    runs.max().unwrap_or(0)
}

/// As a part of an address, as forms do it
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            _ => out += &format!("%{byte:02X}"),
        }
    }
    out
}

/// The lines of a log that say the most, which aren't longer than `room` in an address: where a program has given up,
/// with what came right before and after that, or else the last ones.
pub fn pick(log: &str, room: usize) -> String {
    let lines: Vec<String> = log
        .trim()
        .lines()
        .map(|l| cut(l.trim_end(), WIDE))
        .collect();
    let panic = lines.iter().rposition(|l| l.contains("panicked at"));
    let cost = |line: &str| encode(line).len() + 3;
    let (mut left, at) = (room, panic.unwrap_or(lines.len()));
    let (mut start, mut end) = (at, at);
    while end < lines.len() && cost(&lines[end]) <= left {
        left -= cost(&lines[end]);
        end += 1;
    }
    let least = panic.map_or(0, |at| at.saturating_sub(BEFORE));
    while start > least && cost(&lines[start - 1]) <= left {
        left -= cost(&lines[start - 1]);
        start -= 1;
    }
    lines[start..end].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(text: &str, details: &str) -> Report {
        Report {
            kind: Kind::Crash,
            about: "Notes".into(),
            title: " Notes quit ".into(),
            text: text.into(),
            details: details.into(),
        }
    }

    #[test]
    fn what_it_says() {
        let all = report("I typed é & more\n", "BYO/OS: 0.1.0\n@ana ```").body();
        assert_eq!(
            all,
            "Crash of Notes\n\nI typed é & more\n\n### Details\n\n````text\nBYO/OS: 0.1.0\n@ana ```\n````\n"
        );
        assert_eq!(report("", " ").body(), "Crash of Notes\n");
        assert!(report("", "").file().starts_with("# Notes quit\n\nCrash"));
        assert_eq!(report("", "").file_name(), "Notes Crash Report");
        assert_eq!(
            report("é & a", "").address(),
            "https://github.com/byo-os/byo-os/issues/new?title=Notes+quit\
             &body=Crash+of+Notes%0A%0A%C3%A9+%26+a%0A"
        );
    }

    #[test]
    fn addresses_are_not_too_long() {
        assert_eq!(report(&"a".repeat(5000), "").excess(), None);
        let long = report(&"é".repeat(5000), "");
        let excess = long.excess().unwrap();
        assert!((4000..4100).contains(&excess), "{excess}");
        let shorter = report(&"é".repeat(5000 - excess), "");
        assert_eq!(shorter.excess(), None);
    }

    #[test]
    fn lines_that_matter() {
        let before: String = (0..40).map(|i| format!("line {i}\n")).collect();
        let log = format!("{before}thread 'main' panicked at a.rs:1:2:\noh no\n\n");
        let picked = pick(&log, 1000);
        assert!(picked.starts_with("line 25\n"), "{picked}");
        assert!(picked.ends_with("a.rs:1:2:\noh no"), "{picked}");
        // Why it ended is more important than what came before.
        let picked = pick(&log, 60);
        assert!(picked.starts_with("thread"), "{picked}");
        assert_eq!(pick(&before, 29), "line 38\nline 39");
        assert_eq!(pick("", 100), "");
    }
}
