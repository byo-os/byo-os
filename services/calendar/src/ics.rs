//! iCalendar files (RFC 5545), as lines in components.
//!
//! Whatever we don't know stays as it was, so that a file from another app loses nothing if
//! something in it is changed here.

/// A line such as `DTSTART;TZID=Europe/Berlin:20261224T180000`
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub name: String,
    pub params: Vec<(String, String)>,
    /// As it is in the file, with its escapes
    pub value: String,
}

impl Line {
    pub fn new(name: &str, value: impl Into<String>) -> Self {
        Self {
            name: name.to_owned(),
            params: Vec::new(),
            value: value.into(),
        }
    }

    pub fn text(name: &str, text: &str) -> Self {
        Self::new(name, escape(text))
    }

    pub fn with(mut self, name: &str, value: &str) -> Self {
        self.params.push((name.to_owned(), value.to_owned()));
        self
    }

    pub fn param(&self, name: &str) -> Option<&str> {
        let mut params = self.params.iter();
        params.find(|p| p.0 == name).map(|p| p.1.as_str())
    }

    fn parse(line: &str) -> Option<Self> {
        // A colon in quotes is part of a parameter.
        let mut is_quoted = false;
        let mut ends = Vec::new();
        let mut colon = None;
        for (i, c) in line.char_indices() {
            match c {
                '"' => is_quoted = !is_quoted,
                ';' if !is_quoted => ends.push(i),
                ':' if !is_quoted => {
                    colon = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let colon = colon?;
        ends.push(colon);
        let name = line[..ends[0]].trim().to_ascii_uppercase();
        let params = ends.windows(2).filter_map(|w| {
            let (name, value) = line[w[0] + 1..w[1]].split_once('=')?;
            let value = value.trim_matches('"').to_owned();
            Some((name.to_ascii_uppercase(), value))
        });
        Some(Self {
            params: params.collect(),
            value: line[colon + 1..].to_owned(),
            name,
        })
        .filter(|l| !l.name.is_empty())
    }

    fn write(&self, out: &mut String) {
        let mut line = self.name.clone();
        for (name, value) in &self.params {
            let value = value.replace(['"', '\n', '\r'], "");
            match value.contains([':', ';', ',']) {
                true => line.push_str(&format!(";{name}=\"{value}\"")),
                false => line.push_str(&format!(";{name}={value}")),
            }
        }
        line.push(':');
        line.extend(self.value.chars().filter(|c| !matches!(c, '\n' | '\r')));
        // No more than 75 bytes each, and the rest after a space
        let mut length = 0;
        for c in line.chars() {
            if length + c.len_utf8() > 75 {
                out.push_str("\r\n ");
                length = 1;
            }
            out.push(c);
            length += c.len_utf8();
        }
        out.push_str("\r\n");
    }
}

/// What is between `BEGIN` and `END`
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Component {
    pub name: String,
    pub lines: Vec<Line>,
    pub children: Vec<Component>,
}

impl Component {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Self::default()
        }
    }

    pub fn line(&self, name: &str) -> Option<&Line> {
        self.lines.iter().find(|l| l.name == name)
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Line> {
        self.lines.iter().filter(move |l| l.name == name)
    }

    pub fn text(&self, name: &str) -> String {
        self.line(name)
            .map(|l| unescape(&l.value))
            .unwrap_or_default()
    }

    /// Have this line instead of those of its name.
    pub fn set(&mut self, line: Line) {
        match self.lines.iter().position(|l| l.name == line.name) {
            Some(at) => {
                let name = line.name.clone();
                self.lines[at] = line;
                let mut i = 0;
                self.lines.retain(|l| {
                    i += 1;
                    i <= at + 1 || l.name != name
                });
            }
            None => self.lines.push(line),
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.lines.retain(|l| l.name != name);
    }

    /// Set a text, or remove it if there is none.
    pub fn set_text(&mut self, name: &str, text: &str) {
        match text.is_empty() {
            true => self.remove(name),
            false => self.set(Line::text(name, text)),
        }
    }

    fn write_to(&self, out: &mut String) {
        out.push_str(&format!("BEGIN:{}\r\n", self.name));
        self.lines.iter().for_each(|l| l.write(out));
        self.children.iter().for_each(|c| c.write_to(out));
        out.push_str(&format!("END:{}\r\n", self.name));
    }

    pub fn write(&self) -> String {
        let mut out = String::new();
        self.write_to(&mut out);
        out
    }
}

/// How many can be in each other. Real files have three.
const DEEPEST: usize = 16;

/// The text of a file. Lines can be cut in the middle of a letter, so this also joins them.
pub fn decode(data: &[u8]) -> String {
    let mut text = Vec::with_capacity(data.len());
    let mut rest = data;
    while let Some((byte, after)) = rest.split_first() {
        if *byte == b'\n' && matches!(after.first(), Some(b' ' | b'\t')) {
            text.pop_if(|b| *b == b'\r');
            rest = &after[1..];
            continue;
        }
        text.push(*byte);
        rest = after;
    }
    // Old programs write Latin-1.
    String::from_utf8(text)
        .unwrap_or_else(|e| e.as_bytes().iter().map(|b| char::from(*b)).collect())
}

/// All components at the top, which are calendars in a proper file.
pub fn parse(text: &str) -> Vec<Component> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(more), Some(last)) => last.push_str(more),
            _ => lines.push(line.to_owned()),
        }
    }
    let mut done = Vec::new();
    let mut open: Vec<Component> = Vec::new();
    for line in lines.iter().filter_map(|l| Line::parse(l)) {
        let kind = line.value.trim().to_ascii_uppercase();
        match line.name.as_str() {
            "BEGIN" if open.len() < DEEPEST => open.push(Component::new(&kind)),
            "END" => {
                // Those that were forgotten end with what they are in.
                if !open.iter().any(|c| c.name == kind) {
                    continue;
                }
                while let Some(last) = open.pop() {
                    let is_it = last.name == kind;
                    match open.last_mut() {
                        Some(parent) => parent.children.push(last),
                        None => done.push(last),
                    }
                    if is_it {
                        break;
                    }
                }
            }
            _ => {
                if let Some(last) = open.last_mut() {
                    last.lines.push(line);
                }
            }
        }
    }
    done
}

pub fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' | ';' | ',' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

pub fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            },
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_read_can_be_written() {
        let text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nSUMMARY:Lunch\\, with \r\n \
                    Ana\r\nX-OTHER;A=\"x:y;z\";B=2:kept: as it is\r\nBEGIN:VALARM\r\nTRIGGER:-PT5M\r\n\
                    END:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let all = parse(text);
        let event = &all[0].children[0];
        assert_eq!(event.text("SUMMARY"), "Lunch, with Ana");
        let other = event.line("X-OTHER").unwrap();
        assert_eq!(
            (other.param("A"), other.param("B")),
            (Some("x:y;z"), Some("2"))
        );
        assert_eq!(event.children[0].name, "VALARM");
        assert_eq!(parse(&all[0].write()), all);

        let mut event = event.clone();
        let long = "ä".repeat(100) + "; a\nb\\";
        event.set_text("SUMMARY", &long);
        let text = event.write();
        assert!(text.split("\r\n").all(|l| l.len() <= 75), "{text}");
        assert_eq!(parse(&text)[0].text("SUMMARY"), long);
        event.set_text("SUMMARY", "");
        assert!(event.line("SUMMARY").is_none());
    }

    #[test]
    fn broken_files() {
        assert!(parse("END:VEVENT\nnothing\n:x\nBEGIN:VEVENT").is_empty());
        let all = parse("BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:a\nEND:VCALENDAR\n");
        assert_eq!(all[0].children[0].text("SUMMARY"), "a");
        parse(&"BEGIN:X\n".repeat(100_000));
    }
}
