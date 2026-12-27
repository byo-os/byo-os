//! What containers write. It can be anything, so only text and its colors are left of it before a terminal shows it.

use std::collections::VecDeque;

/// Longer lines are cut.
const LONGEST: usize = 16 * 1024;

/// All that is kept together isn't more than that.
const LARGEST: usize = 8 * 1024 * 1024;

/// At the end of each line, so that no color goes on in the next one
const PLAIN: &str = "\x1b[0m";

/// Text with colors, without anything else that a terminal would do something for
pub fn clean(line: &[u8]) -> String {
    let text = String::from_utf8_lossy(line);
    // A bar that is drawn over and over again: the last one is what one would see.
    let text = text.trim_end_matches('\r');
    let text = text.rsplit('\r').next().unwrap_or_default();
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    let mut numbers = String::new();
                    let mut end = None;
                    for c in chars.by_ref() {
                        match c {
                            '\x40'..='\x7e' => {
                                end = Some(c);
                                break;
                            }
                            c => numbers.push(c),
                        }
                    }
                    let is_plain = |c: char| c.is_ascii_digit() || c == ';' || c == ':';
                    if end == Some('m') && numbers.len() < 64 && numbers.chars().all(is_plain) {
                        out += &format!("\x1b[{numbers}m");
                    }
                }
                // Titles, links and so on go up to their end.
                Some(']' | 'P' | '_' | '^' | 'X') => {
                    while let Some(c) = chars.next() {
                        if c == '\x07' || c == '\u{9c}' {
                            break;
                        }
                        if c == '\x1b' {
                            chars.next_if_eq(&'\\');
                            break;
                        }
                    }
                }
                Some(' '..='/') => {
                    // Such as for another set of characters
                    let _ = chars.find(|c| !matches!(c, ' '..='/'));
                }
                _ => {}
            },
            '\t' => out.push('\t'),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The same without colors, to find something in it or to copy it
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find('\x1b') {
        out += &rest[..at];
        // `clean` has left nothing else.
        rest = rest[at..].split_once('m').map_or("", |(_, rest)| rest);
    }
    out + rest
}

/// The last lines, and what is only shown of them
pub struct Logs {
    lines: VecDeque<String>,
    size: usize,
    most: usize,
    /// The start of a line that isn't complete yet
    rest: Vec<u8>,
    query: String,
}

impl Logs {
    pub fn new(most: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            size: 0,
            most: most.max(1),
            rest: Vec::new(),
            query: String::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Read what has come. Returns what a terminal has to show for that.
    pub fn read(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = String::new();
        for part in data.split_inclusive(|b| *b == b'\n') {
            let space = LONGEST.saturating_sub(self.rest.len());
            self.rest.extend(&part[..part.len().min(space)]);
            if part.ends_with(b"\n") {
                let line = std::mem::take(&mut self.rest);
                let line = clean(line.strip_suffix(b"\n").unwrap_or(&line));
                out += &self.draw(&line);
                self.keep(line);
            }
        }
        out.into_bytes()
    }

    /// Nothing more comes.
    pub fn end(&mut self) -> Vec<u8> {
        match self.rest.is_empty() {
            true => Vec::new(),
            false => self.read(b"\n"),
        }
    }

    fn keep(&mut self, line: String) {
        self.size += line.len();
        self.lines.push_back(line);
        while self.lines.len() > self.most || self.size > LARGEST {
            let Some(old) = self.lines.pop_front() else {
                break;
            };
            self.size -= old.len();
        }
    }

    /// A line for the terminal, or nothing if it isn't what someone looks for
    fn draw(&self, line: &str) -> String {
        if self.query.is_empty() {
            return format!("{line}{PLAIN}\r\n");
        }
        let line = plain(line);
        let small = line.to_ascii_lowercase();
        if !small.contains(&self.query) {
            return String::new();
        }
        let mut out = String::new();
        let mut done = 0;
        for (at, found) in small.match_indices(&self.query) {
            let end = at + found.len();
            out += &format!("{}\x1b[7m{}\x1b[27m", &line[done..at], &line[at..end]);
            done = end;
        }
        format!("{out}{}\r\n", &line[done..])
    }

    /// Only show lines with this in them, or all. Returns whether that is something new.
    pub fn search(&mut self, query: &str) -> bool {
        let query = query.trim().to_ascii_lowercase();
        let is_new = query != self.query;
        self.query = query;
        is_new
    }

    /// Everything again, in an empty terminal without a cursor
    pub fn draw_all(&self) -> Vec<u8> {
        self.draw_last(usize::MAX)
    }

    /// The same with the last lines only, if a container writes more than anyone can show
    pub fn draw_last(&self, count: usize) -> Vec<u8> {
        let mut out = "\x1b[0m\x1b[?25l\x1b[H\x1b[2J\x1b[3J".to_owned();
        let first = self.lines.len().saturating_sub(count);
        out.extend(self.lines.iter().skip(first).map(|line| self.draw(line)));
        out.into_bytes()
    }

    pub fn has_found(&self) -> bool {
        self.lines.iter().any(|l| !self.draw(l).is_empty())
    }

    /// The lines that can be seen, to copy them
    pub fn text(&self) -> String {
        let lines = self.lines.iter().filter(|l| !self.draw(l).is_empty());
        lines.map(|l| plain(l) + "\n").collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(data: Vec<u8>) -> String {
        String::from_utf8(data).unwrap()
    }

    #[test]
    fn only_text_and_colors() {
        let clean = |text: &str| clean(text.as_bytes());
        assert_eq!(
            clean("\x1b[1;31merror\x1b[0m: a\tb"),
            "\x1b[1;31merror\x1b[0m: a\tb"
        );
        assert_eq!(clean("a\x1b[2Jb\x1b[10;10Hc\x1b[?25ld"), "abcd");
        assert_eq!(clean("a\x1b]0;title\x07b\x1b]8;;http://x\x1b\\c"), "abc");
        // Commands of our protocol, and pictures
        assert_eq!(clean("a\x1b_B -view x \x1b\\b\x1b_Ga=d\x1b\\"), "ab");
        assert_eq!(clean("a\x1b_B +view x"), "a");
        assert_eq!(clean("a\x1b(Bb\x07\x08\u{9b}2Jc"), "ab2Jc");
        assert_eq!(clean("10%\r50%\r100%\r"), "100%");
        assert_eq!(clean("a\x1b[>4;2m\x1b["), "a");
    }

    #[test]
    fn lines() {
        let mut logs = Logs::new(2);
        assert_eq!(text(logs.read(b"one\r\ntw")), "one\x1b[0m\r\n");
        assert_eq!(
            text(logs.read(b"o\nthree\n")),
            "two\x1b[0m\r\nthree\x1b[0m\r\n"
        );
        assert_eq!(logs.text(), "two\nthree\n");
        logs.read(b"rest");
        assert_eq!(text(logs.end()), "rest\x1b[0m\r\n");
        assert!(logs.end().is_empty());
    }

    #[test]
    fn searching() {
        let mut logs = Logs::new(10);
        logs.read(b"GET \x1b[32m/index\x1b[0m 200\nother\n\xc3\x84rger get\n");
        assert!(logs.search(" GET ") && !logs.search("get"));
        let all = text(logs.draw_all());
        assert!(all.ends_with("\x1b[7mGET\x1b[27m /index 200\r\nÄrger \x1b[7mget\x1b[27m\r\n"));
        assert_eq!(logs.text(), "GET /index 200\nÄrger get\n");
        // What comes later has to fit, too.
        assert!(logs.read(b"nothing\n").is_empty());
        logs.search("xyz");
        assert!(!logs.has_found());
    }
}
