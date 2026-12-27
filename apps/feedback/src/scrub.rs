//! Takes out of a log what says who someone is and what they have: names of files, their own name and that of the
//! computer, addresses. Better too much than too little, as reports are public.
//!
//! Where in the code of a program something is stays, as that is what a report is for.

use std::net::{Ipv4Addr, Ipv6Addr};

/// Folders with what belongs to people, and whether those are their home folders
const ROOTS: [(&str, bool); 9] = [
    ("~/", true),
    ("/home/", true),
    ("/Users/", true),
    ("/var/home/", true),
    ("/root/", true),
    ("/media/", false),
    ("/run/media/", false),
    ("/mnt/", false),
    ("/Volumes/", false),
];

/// Where a path without quotes ends. It can have spaces, so those alone don't count.
const ENDS: [&str; 9] = [": ", ", ", "; ", " (", " -> ", "\t", "\"", ")", "`"];

/// Names that say nothing about anyone
const COMMON: [&str; 7] = ["root", "user", "admin", "byo", "localhost", "linux", "mac"];

#[derive(Debug, Clone, Default)]
pub struct Names {
    pub home: String,
    pub user: String,
    pub computer: String,
}

/// Only the text of what a program has written to a terminal
pub fn plain(data: &[u8]) -> String {
    let text = String::from_utf8_lossy(data);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    chars.find(|c| ('@'..='~').contains(c));
                }
                // Until BEL, or ESC and a backslash
                Some(']' | 'P' | '_' | '^' | 'X') => {
                    if chars.find(|c| matches!(*c, '\x07' | '\x1b')) == Some('\x1b') {
                        chars.next();
                    }
                }
                _ => {}
            },
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

impl Names {
    pub fn clean(&self, text: &str) -> String {
        let lines: Vec<String> = text.lines().map(|l| self.line(l)).collect();
        lines.join("\n")
    }

    fn line(&self, line: &str) -> String {
        let mut line = self.paths(&websites(line));
        let is_part = |c: char| c.is_ascii_alphanumeric() || "._%+-@".contains(c);
        line = words(&line, is_part, |w| is_email(w).then_some("<email>"));
        let is_part = |c: char| c.is_ascii_alphanumeric() || c == '.';
        line = words(&line, is_part, |w| is_ipv4(w).then_some("<address>"));
        let is_part = |c: char| c.is_ascii_alphanumeric() || c == ':';
        line = words(&line, is_part, |w| is_ipv6(w).then_some("<address>"));
        let short = self.computer.split('.').next().unwrap_or_default();
        for (name, new) in [(short, "<computer>"), (self.user.as_str(), "<user>")] {
            if name.chars().count() < 3 || COMMON.iter().any(|c| c.eq_ignore_ascii_case(name)) {
                continue;
            }
            let is_part = |c: char| c.is_alphanumeric() || name.contains(c);
            line = words(&line, is_part, |w| {
                w.eq_ignore_ascii_case(name).then_some(new)
            });
        }
        line
    }

    fn paths(&self, line: &str) -> String {
        let mut out = String::with_capacity(line.len());
        let mut from = 0;
        while let Some(at) = self.next_path(line, from) {
            out += &line[from..at];
            let (short, length) = self.shorten(line, at);
            out += &short;
            from = at + length;
        }
        out + &line[from..]
    }

    fn next_path(&self, line: &str, from: usize) -> Option<usize> {
        let places = line[from..].char_indices().map(|(i, _)| from + i);
        let mut places = places.filter(|at| self.root(&line[*at..]).is_some());
        places.find(|at| {
            let before = &line[..*at];
            let last = before.chars().next_back();
            // Not in the middle of another path
            last.is_none_or(|c| !(c.is_alphanumeric() || "/.-_~…".contains(c)))
                || before.ends_with("://")
        })
    }

    /// What the path at the start of a text begins with, and whether that is in a home folder
    fn root(&self, text: &str) -> Option<(&'static str, bool)> {
        let is_home = self.home.len() > 1
            && text
                .strip_prefix(self.home.as_str())
                .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()));
        if is_home {
            return Some(("~/", true));
        }
        let mut roots = ROOTS.iter();
        roots.find(|(root, _)| text.starts_with(root)).copied()
    }

    /// What is left of the path at that place, and how long it was
    fn shorten(&self, line: &str, at: usize) -> (String, usize) {
        let rest = &line[at..];
        let is_end = |c: char| c.is_whitespace() || "\"'`”’)>]".contains(c);
        let word = &rest[..rest.find(is_end).unwrap_or(rest.len())];
        if let Some(place) = place_in_code(word) {
            return (place, word.len());
        }
        let close = match line[..at].chars().next_back() {
            Some(c @ ('"' | '\'' | '`')) => Some(c),
            Some('“') => Some('”'),
            Some('‘') => Some('’'),
            Some('(') => Some(')'),
            Some('[') => Some(']'),
            Some('<') => Some('>'),
            _ => None,
        };
        let end = match close {
            Some(close) => rest.find(close),
            None => ENDS.iter().filter_map(|e| rest.find(e)).min(),
        };
        let path = &rest[..end.unwrap_or(rest.len())];
        let short = match self.root(rest) {
            _ if path == self.home => "~".to_owned(),
            Some((_, true)) | None => "~/…".to_owned(),
            Some((root, false)) => format!("{root}…"),
        };
        (short, path.len())
    }
}

/// `…/tokio-1.40.0/src/runtime/task.rs:12:5`: a file with code, from the name of its crate on
fn place_in_code(word: &str) -> Option<String> {
    let end = word.find(".rs").map(|at| at + 3)?;
    let (path, line) = word.split_at(end);
    if !line.is_empty() && !line.starts_with(':') {
        return None;
    }
    let parts: Vec<&str> = path.split('/').collect();
    let source = parts.iter().rposition(|p| *p == "src" || *p == "tests");
    let start = source.map_or(parts.len() - 1, |at| at.saturating_sub(1));
    Some(format!("…/{}{line}", parts[start..].join("/")))
}

/// Of the addresses of websites, only the server stays.
fn websites(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out += before;
        rest = after;
        if before.ends_with("file://") {
            continue;
        }
        let is_end = |c: char| c.is_whitespace() || "\"'`<>()[]{},”’".contains(c);
        let (address, next) = after.split_at(after.find(is_end).unwrap_or(after.len()));
        let end = address.find(['/', '?', '#']).unwrap_or(address.len());
        // There can be a name and a password before it.
        let server = address[..end].rsplit('@').next().unwrap_or_default();
        out += server;
        if address.len() > end + 1 {
            out += "/…";
        }
        rest = next;
    }
    out + rest
}

/// Replace words, which are what has only characters that `is_part` allows.
fn words(
    line: &str,
    is_part: impl Fn(char) -> bool,
    new: impl Fn(&str) -> Option<&'static str>,
) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let (word, after) = rest.split_at(rest.find(|c: char| !is_part(c)).unwrap_or(rest.len()));
        match new(word) {
            Some(new) => out += new,
            None => out += word,
        }
        let mut after = after.chars();
        out.extend(after.next());
        rest = after.as_str();
    }
    out
}

fn is_email(word: &str) -> bool {
    let Some((name, server)) = word.split_once('@') else {
        return false;
    };
    let last = server.trim_end_matches('.').rsplit_once('.');
    // Not a version, such as `tokio@1.40.0`
    !name.is_empty()
        && last.is_some_and(|(_, l)| l.len() >= 2 && l.chars().all(|c| c.is_ascii_alphabetic()))
}

fn is_ipv4(word: &str) -> bool {
    let address = word.trim_end_matches('.').parse::<Ipv4Addr>();
    address.is_ok_and(|a| !a.is_loopback() && !a.is_unspecified())
}

fn is_ipv6(word: &str) -> bool {
    let address = word.parse::<Ipv6Addr>();
    address.is_ok_and(|a| !a.is_loopback() && !a.is_unspecified())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(text: &str) -> String {
        let names = Names {
            home: "/home/ana".into(),
            user: "ana".into(),
            computer: "anas-laptop.lan".into(),
        };
        names.clean(text)
    }

    #[test]
    fn text_without_colors() {
        let data = b"\x1b[31mred\x1b[0m\r\n\x1b]0;title\x07a\x1b]0;b\x1b\\\tc\x08";
        assert_eq!(plain(data), "red\na\tc");
    }

    #[test]
    fn files_have_no_names() {
        for (text, expected) in [
            (
                "can't read /home/ana/My Letters/to Bo.txt: Permission denied",
                "can't read ~/…: Permission denied",
            ),
            ("saved “/home/ana/a b.md” twice", "saved “~/…” twice"),
            ("open \"~/x\" and '/home/bo/y'", "open \"~/…\" and '~/…'"),
            ("in /home/ana", "in ~"),
            ("file:///home/ana/a%20b", "file://~/…"),
            (
                "mounted /run/media/ana/Holiday, ok",
                "mounted /run/media/…, ok",
            ),
            ("/Users/bo/Music/x.mp3", "~/…"),
            ("/usr/share/fonts/x.ttf", "/usr/share/fonts/x.ttf"),
            ("apps/home/x and /homes/y", "apps/home/x and /homes/y"),
        ] {
            assert_eq!(clean(text), expected);
        }
    }

    #[test]
    fn places_in_code_stay() {
        for (text, expected) in [
            (
                "thread 'main' panicked at apps/notes/src/main.rs:12:5:",
                "thread 'main' panicked at apps/notes/src/main.rs:12:5:",
            ),
            (
                "at /home/ana/.cargo/registry/src/index/tokio-1.40.0/src/task/raw.rs:1:2",
                "at …/tokio-1.40.0/src/task/raw.rs:1:2",
            ),
            ("at /home/ana/x/build.rs:3", "at …/build.rs:3"),
        ] {
            assert_eq!(clean(text), expected);
        }
    }

    #[test]
    fn nobody_is_named() {
        for (text, expected) in [
            ("Ana on anas-laptop.lan", "<user> on <computer>.lan"),
            ("banana, ana-1", "banana, <user>-1"),
            ("to ana@example.org.", "to <email>"),
            ("tokio@1.40.0 at 127.0.0.1", "tokio@1.40.0 at 127.0.0.1"),
            ("from 192.168.1.20:80", "from <address>:80"),
            ("from fe80::1a2b", "from <address>"),
            ("std::fmt and 12:30:01", "std::fmt and 12:30:01"),
            (
                "GET https://bo:secret@example.org/diary?q=1 failed",
                "GET https://example.org/… failed",
            ),
        ] {
            assert_eq!(clean(text), expected);
        }
        // Without names, nothing is replaced.
        assert_eq!(Names::default().clean("a root b"), "a root b");
    }
}
