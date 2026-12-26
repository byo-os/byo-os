//! vCard files (RFC 6350, RFC 2426, and what phones wrote before those), as lines.
//!
//! Whatever we don't know stays as it was, so that a file from another app loses nothing if
//! something in it is changed here.

use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

/// A line such as `item1.TEL;type=CELL:+351 912 345 678`
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    /// Lines with the same one belong together, such as a number and its label.
    pub group: String,
    /// Empty for something that isn't a line of a vCard at all, which is in the value then
    pub name: String,
    /// As they are in the file, with quotes. Old files have some without a name.
    pub params: Vec<(String, String)>,
    /// As it is in the file, with its escapes
    pub value: String,
}

/// What is between `BEGIN` and `END`
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Card {
    pub lines: Vec<Line>,
}

/// Where the value starts, and where each parameter does. A colon in quotes is part of one.
fn ends(line: &str) -> Option<Vec<usize>> {
    let mut is_quoted = false;
    let mut ends = Vec::new();
    for (i, c) in line.char_indices() {
        match c {
            '"' => is_quoted = !is_quoted,
            ';' if !is_quoted => ends.push(i),
            ':' if !is_quoted => {
                ends.push(i);
                return Some(ends);
            }
            _ => {}
        }
    }
    // Someone forgot the other quote.
    let end = line.find(':').filter(|_| is_quoted)?;
    let first = line.find(';').filter(|i| *i < end);
    Some(first.into_iter().chain([end]).collect())
}

impl Line {
    pub fn new(name: &str, value: impl Into<String>) -> Self {
        Self {
            name: name.to_owned(),
            value: value.into(),
            ..Self::default()
        }
    }

    pub fn text(name: &str, text: &str) -> Self {
        Self::new(name, escape(text))
    }

    pub fn with(mut self, name: &str, value: &str) -> Self {
        self.params.push((name.to_owned(), value.to_owned()));
        self
    }

    fn parse(line: &str) -> Self {
        let strange = || Self::new("", line);
        let Some(ends) = ends(line) else {
            return strange();
        };
        let first = line[..ends[0]].trim();
        let (group, name) = first.rsplit_once('.').unwrap_or(("", first));
        if name.is_empty() {
            return strange();
        }
        let params = ends.windows(2).map(|w| {
            let param = line[w[0] + 1..w[1]].trim();
            match param.split_once('=') {
                Some((name, value)) => (name.trim().to_ascii_uppercase(), value.to_owned()),
                None => (String::new(), param.to_owned()),
            }
        });
        Self {
            group: group.to_owned(),
            name: name.to_ascii_uppercase(),
            params: params.filter(|p| !p.1.is_empty()).collect(),
            value: line[ends[ends.len() - 1] + 1..].to_owned(),
        }
    }

    pub fn param(&self, name: &str) -> Option<&str> {
        let mut params = self.params.iter();
        params.find(|p| p.0 == name).map(|p| p.1.trim_matches('"'))
    }

    /// `home`, `cell`, `pref` and so on, in small letters
    pub fn types(&self) -> Vec<String> {
        let is_type = |p: &&(String, String)| p.0 == "TYPE" || p.0.is_empty();
        let values = self.params.iter().filter(is_type);
        let values = values.flat_map(|p| p.1.trim_matches('"').split(','));
        let mut types: Vec<_> = values.map(|t| t.trim().to_ascii_lowercase()).collect();
        types.extend(self.param("PREF").map(|_| "pref".to_owned()));
        types
    }

    /// Have these types instead of those that `is_old` knows.
    pub fn set_types(&mut self, is_old: impl Fn(&str) -> bool, new: &[&str]) {
        let mut params = Vec::new();
        for (name, value) in std::mem::take(&mut self.params) {
            if name != "TYPE" && !name.is_empty() {
                params.push((name, value));
                continue;
            }
            let kept = value.trim_matches('"').split(',').map(str::trim);
            let kept = kept.filter(|t| !is_old(&t.to_ascii_lowercase()));
            params.extend(kept.map(|t| ("TYPE".to_owned(), t.to_owned())));
        }
        params.extend(new.iter().map(|t| ("TYPE".to_owned(), t.to_uppercase())));
        self.params = params;
    }

    fn is_encoded_as(&self, names: &[&str]) -> bool {
        let is_encoding = |p: &&(String, String)| p.0 == "ENCODING" || p.0.is_empty();
        let mut encodings = self.params.iter().filter(is_encoding);
        encodings.any(|p| names.iter().any(|n| p.1.eq_ignore_ascii_case(n)))
    }

    /// The value with its escapes, but without the encoding that old files have.
    pub fn plain(&self) -> String {
        if !self.is_encoded_as(&["QUOTED-PRINTABLE"]) {
            return self.value.clone();
        }
        let bytes = from_quoted_printable(&self.value);
        let charset = self.param("CHARSET").unwrap_or("UTF-8");
        let encoding = encoding_rs::Encoding::for_label(charset.as_bytes());
        let text = encoding.unwrap_or(encoding_rs::UTF_8).decode(&bytes).0;
        text.replace("\r\n", "\n")
    }

    /// The text that it is about
    pub fn content(&self) -> String {
        unescape(&self.plain())
    }

    /// What is between semicolons, for names and addresses
    pub fn parts(&self) -> Vec<String> {
        split(&self.plain(), ';')
            .iter()
            .map(|p| unescape(p).trim().to_owned())
            .collect()
    }

    /// What is in it if that isn't text, such as a picture
    pub fn data(&self) -> Option<Vec<u8>> {
        let text = match self.value.strip_prefix("data:") {
            Some(uri) => uri.split_once(',').filter(|u| u.0.ends_with(";base64"))?.1,
            None if self.is_encoded_as(&["B", "BASE64"]) => &self.value,
            None => return None,
        };
        // Some leave out the end, or have the escapes of texts in it.
        let padding =
            GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent);
        let engine = GeneralPurpose::new(&alphabet::STANDARD, padding);
        let text: String = text
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '\\')
            .collect();
        engine.decode(text).ok().filter(|d| !d.is_empty())
    }

    fn write(&self, out: &mut String) {
        let mut line = String::new();
        if !self.name.is_empty() {
            if !self.group.is_empty() {
                line += &format!("{}.", self.group);
            }
            line += &self.name;
            for (name, value) in &self.params {
                line += &match name.as_str() {
                    "" => format!(";{value}"),
                    name => format!(";{name}={value}"),
                };
            }
            line.push(':');
        }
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

impl Card {
    /// One with nothing in it. More programs know this version than the newer one.
    pub fn new(id: &str) -> Self {
        let lines = vec![
            Line::new("VERSION", "3.0"),
            Line::new("PRODID", "-//BYO/OS//Contacts//EN"),
            Line::text("UID", id),
        ];
        Self { lines }
    }

    pub fn line(&self, name: &str) -> Option<&Line> {
        self.lines.iter().find(|l| l.name == name)
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Line> {
        self.lines.iter().filter(move |l| l.name == name)
    }

    pub fn content(&self, name: &str) -> String {
        self.line(name).map(Line::content).unwrap_or_default()
    }

    pub fn remove(&mut self, name: &str) {
        self.lines.retain(|l| l.name != name);
    }

    /// Have this line instead of the first one of its name, and of the others.
    pub fn set(&mut self, line: Line) {
        let at = self.lines.iter().position(|l| l.name == line.name);
        self.remove(&line.name);
        self.lines.insert(at.unwrap_or(self.lines.len()), line);
    }

    /// Set a text, or remove it if there is none.
    pub fn set_text(&mut self, name: &str, text: &str) {
        match text.is_empty() {
            true => self.remove(name),
            false => self.set(Line::text(name, text)),
        }
    }

    pub fn is_new(&self) -> bool {
        self.content("VERSION").trim().starts_with('4')
    }

    /// Phones have written version 2.1 for a long time, but it has other escapes and encodings, and
    /// many programs don't know it any more.
    pub fn upgrade(&mut self) {
        let version = self.content("VERSION");
        if matches!(version.trim(), "3.0" | "4.0") {
            return;
        }
        for line in &mut self.lines {
            let is_binary = line.is_encoded_as(&["B", "BASE64"]);
            let is_quoted = line.is_encoded_as(&["QUOTED-PRINTABLE"]);
            line.value = match line.name.as_str() {
                "" => continue,
                _ if is_binary => line.value.split_whitespace().collect(),
                "N" | "ADR" | "ORG" => {
                    let parts = line.parts();
                    let parts: Vec<_> = parts.iter().map(|p| escape(p)).collect();
                    parts.join(";")
                }
                "FN" | "TITLE" | "ROLE" | "NOTE" | "NICKNAME" | "EMAIL" => escape(&line.content()),
                _ if is_quoted => line.plain().replace('\n', "\\n"),
                _ => continue,
            };
            line.params.retain_mut(|(name, value)| {
                if name == "CHARSET" {
                    return false;
                }
                if name != "ENCODING" && !name.is_empty() {
                    return true;
                }
                match value.to_ascii_uppercase().as_str() {
                    "QUOTED-PRINTABLE" | "8BIT" | "7BIT" => false,
                    "B" | "BASE64" => {
                        (*name, *value) = ("ENCODING".to_owned(), "b".to_owned());
                        true
                    }
                    _ => true,
                }
            });
        }
        for line in &mut self.lines {
            for (name, _) in line.params.iter_mut().filter(|p| p.0.is_empty()) {
                "TYPE".clone_into(name);
            }
        }
        self.set(Line::new("VERSION", "3.0"));
        // It has to be the first.
        let at = self.lines.iter().position(|l| l.name == "VERSION");
        let version = self.lines.remove(at.unwrap_or(0));
        self.lines.insert(0, version);
    }

    pub fn write(&self) -> String {
        let mut out = String::from("BEGIN:VCARD\r\n");
        self.lines.iter().for_each(|l| l.write(&mut out));
        out.push_str("END:VCARD\r\n");
        out
    }
}

fn from_quoted_printable(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = (*first == b'=').then(|| std::str::from_utf8(after.get(..2)?).ok());
        let code = code.flatten().and_then(|c| u8::from_str_radix(c, 16).ok());
        rest = if code.is_some() { &after[2..] } else { after };
        out.push(code.unwrap_or(*first));
    }
    out
}

/// What comes before the value, in capital letters
fn head(line: &[u8]) -> String {
    let end = line.iter().position(|b| *b == b':').unwrap_or(0);
    String::from_utf8_lossy(&line[..end.min(1000)]).to_ascii_uppercase()
}

/// Whether the next line belongs to this one, although it doesn't begin with a space
fn goes_on(last: &[u8], next: &[u8]) -> bool {
    if last.ends_with(b"=") && head(last).contains("QUOTED-PRINTABLE") {
        return true;
    }
    let is_base64 = |b: &u8| b.is_ascii_alphanumeric() || b"+/=".contains(b);
    if next.is_empty() || !next.iter().all(is_base64) {
        return false;
    }
    let head = head(last);
    head.contains("BASE64") || head.contains("ENCODING=B")
}

/// Lines can be cut in the middle of a letter, so this has to come before anything is a text.
fn unfold(data: &[u8]) -> Vec<Vec<u8>> {
    // As on old Macs
    let end = if data.contains(&b'\n') { b'\n' } else { b'\r' };
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for line in data.split(|b| *b == end) {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let Some(last) = lines.last_mut() else {
            lines.push(line.to_vec());
            continue;
        };
        if goes_on(last, line) {
            // The sign that there is more isn't part of it.
            if head(last).contains("QUOTED-PRINTABLE") {
                last.pop();
            }
            last.extend(line);
        } else if let [b' ' | b'\t', rest @ ..] = line {
            last.extend(rest);
        } else {
            lines.push(line.to_vec());
        }
    }
    lines
}

/// All cards in a file, in any of the encodings that there are
pub fn parse(data: &[u8]) -> Vec<Card> {
    let wide = match data {
        [0xff, 0xfe, ..] => Some(encoding_rs::UTF_16LE),
        [0xfe, 0xff, ..] => Some(encoding_rs::UTF_16BE),
        // An older address book of Apple leaves the mark out.
        [0, b'B' | b'b', ..] => Some(encoding_rs::UTF_16BE),
        [b'B' | b'b', 0, ..] => Some(encoding_rs::UTF_16LE),
        _ => None,
    };
    let text = wide.map(|w| w.decode(data).0.into_owned().into_bytes());
    let data = text.as_deref().unwrap_or(data);
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let mut cards = Vec::new();
    let mut open: Option<Card> = None;
    let mut depth = 0;
    for line in unfold(data) {
        let line = match String::from_utf8(line) {
            Ok(line) => line,
            Err(e) => encoding_rs::WINDOWS_1252
                .decode(e.as_bytes())
                .0
                .into_owned(),
        };
        if line.trim().is_empty() {
            continue;
        }
        let line = Line::parse(&line);
        let is_card = line.value.trim().eq_ignore_ascii_case("VCARD");
        match (line.name.as_str(), &mut open) {
            ("BEGIN", None) if is_card => open = Some(Card::default()),
            (_, None) => {}
            // In old files, one can be in another.
            ("END", Some(_)) if is_card && depth == 0 => cards.extend(open.take()),
            (name, Some(card)) => {
                match name {
                    "BEGIN" if is_card => depth += 1,
                    "END" if is_card => depth -= 1,
                    _ => {}
                }
                card.lines.push(line);
            }
        }
    }
    cards
}

/// What is between separators that aren't escaped, with the escapes
pub fn split(text: &str, separator: char) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == separator {
            parts.push(String::new());
            continue;
        }
        let last = parts.last_mut().expect("there is one");
        last.push(c);
        if c == '\\' {
            last.extend(chars.next());
        }
    }
    parts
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
                // Some escape colons, too.
                Some(other) => out.push(other),
                None => out.push('\\'),
            },
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> Card {
        let all = parse(format!("BEGIN:VCARD\r\n{text}\r\nEND:VCARD\r\n").as_bytes());
        assert_eq!(all.len(), 1, "{text}");
        all.into_iter().next().unwrap()
    }

    #[test]
    fn what_is_read_can_be_written() {
        let card = one(
            "VERSION:3.0\r\nN:Silva;Ana;;;\r\nitem1.TEL;type=CELL;type=pref:+351 91\r\n\
             TEL;TYPE=WORK,VOICE:1\r\nX-ODD;A=\"x:y;z\":kept\\, as it is\r\nnothing of a card\r\n\
             NOTE:a long\r\n  one",
        );
        assert_eq!(card.content("NOTE"), "a long one");
        let phone = card.line("TEL").unwrap();
        assert_eq!(phone.group, "item1");
        assert_eq!(phone.types(), ["cell", "pref"]);
        let text = card.write();
        assert!(text.contains("\r\nTEL;TYPE=WORK,VOICE:1\r\n"), "{text}");
        assert!(text.contains("\r\nX-ODD;A=\"x:y;z\":kept\\, as it is\r\nnothing of a card\r\n"));
        assert_eq!(parse(text.as_bytes()), [card.clone()]);

        let mut card = card;
        let long = "ä".repeat(100) + "; a\nb\\";
        card.set_text("NOTE", &long);
        let text = card.write();
        assert!(text.split("\r\n").all(|l| l.len() <= 75), "{text}");
        assert_eq!(parse(text.as_bytes())[0].content("NOTE"), long);
    }

    #[test]
    fn encodings() {
        // Cut in the middle of a letter
        let text = b"BEGIN:VCARD\nFN:J\xc3\n \xb6rg\nEND:VCARD";
        assert_eq!(parse(text)[0].content("FN"), "Jörg");
        let latin = b"BEGIN:VCARD\r\nFN:J\xf6rg\r\nEND:VCARD\r\n";
        assert_eq!(parse(latin)[0].content("FN"), "Jörg");
        let old = b"BEGIN:VCARD\rFN:Ana\rEND:VCARD\r";
        assert_eq!(parse(old)[0].content("FN"), "Ana");
        let text = "BEGIN:VCARD\r\nFN:Zoë\r\nEND:VCARD\r\n";
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert_eq!(parse(&wide)[0].content("FN"), "Zoë");
        let marked = [&[0xfe, 0xff], &wide[..]].concat();
        assert_eq!(parse(&marked)[0].content("FN"), "Zoë");
        let marked = [b"\xef\xbb\xbf", text.as_bytes()].concat();
        assert_eq!(parse(&marked)[0].content("FN"), "Zoë");
    }

    #[test]
    fn from_old_phones() {
        let mut card = one("VERSION:2.1\r\n\
             N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=4D=C3=BC=6C=6C=65=72;=4A=C3=B6=\r\n=72=67;;;\r\n\
             FN;CHARSET=ISO-8859-1;ENCODING=QUOTED-PRINTABLE:J=F6rg, M=FCller\r\n\
             TEL;CELL;PREF:123\r\n\
             NOTE;ENCODING=QUOTED-PRINTABLE:one=0D=0Atwo\r\n\
             PHOTO;ENCODING=BASE64;JPEG:/9j/\r\n 4AAQ\r\n\r\n\
             X-ANDROID-CUSTOM;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:a/nickname;=C3=9F;1");
        assert_eq!(card.line("N").unwrap().parts()[..2], ["Müller", "Jörg"]);
        assert_eq!(card.content("FN"), "Jörg, Müller");
        assert_eq!(card.line("TEL").unwrap().types(), ["cell", "pref"]);
        let photo = Some(vec![0xff, 0xd8, 0xff, 0xe0, 0, 0x10]);
        assert_eq!(card.line("PHOTO").unwrap().data(), photo);
        card.upgrade();
        let text = card.write();
        for line in [
            "BEGIN:VCARD\r\nVERSION:3.0",
            "N:Müller;Jörg;;;",
            "FN:Jörg\\, Müller",
            "TEL;TYPE=CELL;TYPE=PREF:123",
            "NOTE:one\\ntwo",
            "PHOTO;ENCODING=b;TYPE=JPEG:/9j/4AAQ",
            "X-ANDROID-CUSTOM:a/nickname;ß;1",
        ] {
            assert!(text.contains(&format!("{line}\r\n")), "{line}: {text}");
        }
        // The rest of a picture without spaces before it
        let card = one("VERSION:2.1\nPHOTO;JPEG;BASE64:/9j/\n4AAQ\n\nTEL:1");
        assert_eq!(card.line("PHOTO").unwrap().data(), photo);
        assert_eq!(card.content("TEL"), "1");
    }

    #[test]
    fn broken_files() {
        assert!(parse(b"").is_empty() && parse(b"END:VCARD\nx\nBEGIN:VCARD\nFN:a").is_empty());
        let inner = "FN:a\nAGENT:\nBEGIN:VCARD\nFN:b\nEND:VCARD\nTEL:1";
        assert_eq!(one(inner).content("TEL"), "1");
        assert_eq!(one("FN;X=\"a:b").content("FN"), "b");
        assert!(
            one("PHOTO;ENCODING=b:!")
                .line("PHOTO")
                .unwrap()
                .data()
                .is_none()
        );
        assert!(
            one("PHOTO:https://x.org/a.jpg")
                .line("PHOTO")
                .unwrap()
                .data()
                .is_none()
        );
        assert_eq!(split("a\\;b;c\\", ';'), ["a\\;b", "c\\"]);
    }
}
