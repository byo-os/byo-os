//! Plain text: how it is written in files, and where things are in it.

use crate::pages::Page;
use byo_kit::tr_later;

/// The code page of Windows in Western Europe, of which Latin-1 is a part
const WESTERN: u32 = 1252;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    #[default]
    Utf8,
    Utf16Le,
    Utf16Be,
    Western,
}

impl Encoding {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Utf8, "UTF-8"),
        (Self::Utf16Le, "UTF-16 LE"),
        (Self::Utf16Be, "UTF-16 BE"),
        (Self::Western, "Windows-1252"),
    ];

    pub fn name(self) -> &'static str {
        let found = Self::ALL.iter().find(|(e, _)| *e == self);
        found.map_or("", |(_, name)| name)
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let found = Self::ALL.iter().find(|(_, n)| *n == name);
        found.map(|(encoding, _)| *encoding)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnd {
    #[default]
    Lf,
    CrLf,
    Cr,
}

impl LineEnd {
    pub fn text(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
            Self::Cr => "CR",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let all = [Self::Lf, Self::CrLf, Self::Cr];
        all.into_iter().find(|e| e.name() == name)
    }
}

/// How text is written in a file
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Format {
    pub encoding: Encoding,
    /// Whether there is a mark at the start that says which one it is
    pub has_mark: bool,
    pub line_end: LineEnd,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Decoded {
    /// With `\n` at the end of lines
    pub text: String,
    pub format: Format,
    /// What wouldn't be there any more after saving it
    pub loses: Vec<String>,
}

/// `None` if it isn't text.
pub fn decode(bytes: &[u8]) -> Option<Decoded> {
    let mut loses = Vec::new();
    let is_broken = tr_later!("unreadable characters");
    let utf16 = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let units = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| read([pair[0], pair[1]]));
        let mut has_all = bytes.len() % 2 == 0;
        let chars = char::decode_utf16(units).map(|c| {
            has_all &= c.is_ok();
            c.unwrap_or('\u{fffd}')
        });
        let text: String = chars.collect();
        (text, has_all)
    };
    let (text, encoding, has_mark) = if let Some(rest) = bytes.strip_prefix(b"\xff\xfe") {
        let (text, has_all) = utf16(rest, u16::from_le_bytes);
        loses.extend((!has_all).then(|| is_broken.to_owned()));
        (text, Encoding::Utf16Le, true)
    } else if let Some(rest) = bytes.strip_prefix(b"\xfe\xff") {
        let (text, has_all) = utf16(rest, u16::from_be_bytes);
        loses.extend((!has_all).then(|| is_broken.to_owned()));
        (text, Encoding::Utf16Be, true)
    } else {
        let rest = bytes.strip_prefix(b"\xef\xbb\xbf");
        let has_mark = rest.is_some();
        let rest = rest.unwrap_or(bytes);
        match std::str::from_utf8(rest) {
            Ok(text) => (text.to_owned(), Encoding::Utf8, has_mark),
            Err(_) => {
                let page = Page::new(WESTERN)?;
                let text: String = bytes.iter().map(|b| page.decode(*b)).collect();
                // Every file can be read like that, but most that aren't text have many of these.
                let is_odd = |c: &char| *c == '\u{fffd}' || is_hidden(*c);
                let odd = text.chars().filter(is_odd).count();
                if odd * 20 > bytes.len() {
                    return None;
                }
                loses.extend(text.contains('\u{fffd}').then(|| is_broken.to_owned()));
                (text, Encoding::Western, false)
            }
        }
    };
    if text.contains('\0') {
        return None;
    }
    let windows = text.matches("\r\n").count();
    let old = text.matches('\r').count() - windows;
    let unix = text.matches('\n').count() - windows;
    let line_end = match () {
        () if windows > 0 && windows >= old.max(unix) => LineEnd::CrLf,
        () if old > unix => LineEnd::Cr,
        () => LineEnd::Lf,
    };
    if [windows, old, unix].iter().filter(|n| **n > 0).count() > 1 {
        loses.push(tr_later!("mixed line endings").into());
    }
    let mut text = match windows + old {
        0 => text,
        _ => text.replace("\r\n", "\n").replace('\r', "\n"),
    };
    // The field has spaces instead of them.
    if text.contains(is_hidden) {
        text = text.replace(is_hidden, " ");
        loses.push(tr_later!("control characters").into());
    }
    let format = Format {
        encoding,
        has_mark,
        line_end,
    };
    Some(Decoded {
        text,
        format,
        loses,
    })
}

/// Control characters other than those that every text has
pub fn is_hidden(c: char) -> bool {
    c.is_control() && !matches!(c, '\n' | '\t' | '\r')
}

/// The error is the first character that can't be written like that.
pub fn encode(text: &str, format: Format) -> Result<Vec<u8>, char> {
    let replaced;
    let text = match format.line_end {
        LineEnd::Lf => text,
        end => {
            replaced = text.replace('\n', end.text());
            &replaced
        }
    };
    let mark = |bytes: &'static [u8]| if format.has_mark { bytes } else { &[] };
    Ok(match format.encoding {
        Encoding::Utf8 => [mark(b"\xef\xbb\xbf"), text.as_bytes()].concat(),
        Encoding::Utf16Le => {
            let units = text.encode_utf16().flat_map(u16::to_le_bytes);
            mark(b"\xff\xfe").iter().copied().chain(units).collect()
        }
        Encoding::Utf16Be => {
            let units = text.encode_utf16().flat_map(u16::to_be_bytes);
            mark(b"\xfe\xff").iter().copied().chain(units).collect()
        }
        Encoding::Western => {
            let page = Page::new(WESTERN).ok_or('?')?;
            let bytes = text.chars().map(|c| page.encode(c).ok_or(c));
            bytes.collect::<Result<_, _>>()?
        }
    })
}

/// The line and column of a character, both from 1
pub fn place(text: &str, at: usize) -> (usize, usize) {
    let (mut line, mut column) = (1, 1);
    for c in text.chars().take(at) {
        match c {
            '\n' => (line, column) = (line + 1, 1),
            _ => column += 1,
        }
    }
    (line, column)
}

/// The characters of a line, which is counted from 1. The last one if there aren't as many.
pub fn line(text: &str, number: usize) -> (usize, usize) {
    let mut start = 0;
    let mut lines = text.split('\n').peekable();
    let mut at = 1;
    while let Some(line) = lines.next() {
        let count = line.chars().count();
        if at >= number || lines.peek().is_none() {
            return (start, start + count);
        }
        start += count + 1;
        at += 1;
    }
    (start, start)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub lines: usize,
    pub words: usize,
    pub characters: usize,
}

/// Line breaks aren't characters to most people.
pub fn counts(text: &str) -> Counts {
    let mut counts = Counts {
        lines: 1,
        ..Counts::default()
    };
    let mut is_inside = false;
    for c in text.chars() {
        match c {
            '\n' => counts.lines += 1,
            _ => counts.characters += 1,
        }
        // Not every dash is a word.
        let is_word = c.is_alphanumeric() || (is_inside && !c.is_whitespace());
        counts.words += usize::from(is_word && !is_inside);
        is_inside = is_word;
    }
    counts
}

/// What has to be replaced with what for one text to become the other, in characters. There is at least one in the range, as the
/// field can't replace nothing. `None` if there is nothing to replace, or nothing to do.
pub fn difference(old: &str, new: &str) -> Option<(usize, usize, String)> {
    let old: Vec<char> = old.chars().collect();
    let new: Vec<char> = new.chars().collect();
    if old.is_empty() || old == new {
        return None;
    }
    let same = |(a, b): &(&char, &char)| a == b;
    let mut start = old.iter().zip(&new).take_while(same).count();
    let (old_rest, new_rest) = (&old[start..], &new[start..]);
    let ends = old_rest.iter().rev().zip(new_rest.iter().rev());
    let mut end = ends.take_while(same).count();
    if start + end == old.len() {
        match start {
            0 => end -= 1,
            _ => start -= 1,
        }
    }
    let text = new[start..new.len() - end].iter().collect();
    Some((start, old.len() - end, text))
}

/// Where a place is after such a replacement
pub fn moved(at: usize, (from, to, text): &(usize, usize, String)) -> usize {
    match at {
        _ if at <= *from => at,
        _ if at >= *to => at - (to - from) + text.chars().count(),
        _ => at.min(from + text.chars().count()),
    }
}

/// The part from one character to another
pub fn slice(text: &str, from: usize, to: usize) -> &str {
    let mut places = text.char_indices().map(|(i, _)| i);
    let start = places.nth(from).unwrap_or(text.len());
    let end = match to.checked_sub(from + 1) {
        Some(more) => places.nth(more).unwrap_or(text.len()),
        None => start,
    };
    &text[start..end.max(start)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn same(bytes: &[u8], text: &str, encoding: Encoding, line_end: LineEnd) {
        let decoded = decode(bytes).unwrap();
        assert_eq!(decoded.text, text);
        assert_eq!(decoded.format.encoding, encoding);
        assert_eq!(decoded.format.line_end, line_end);
        assert!(decoded.loses.is_empty(), "{:?}", decoded.loses);
        assert_eq!(encode(text, decoded.format).unwrap(), bytes);
    }

    #[test]
    fn files_stay_as_they_are() {
        same(b"", "", Encoding::Utf8, LineEnd::Lf);
        same(
            "é\n日本\n".as_bytes(),
            "é\n日本\n",
            Encoding::Utf8,
            LineEnd::Lf,
        );
        same(b"\xef\xbb\xbfa\r\nb", "a\nb", Encoding::Utf8, LineEnd::CrLf);
        same(b"a\rb\r", "a\nb\n", Encoding::Utf8, LineEnd::Cr);
        same(
            b"caf\xe9 \x80\r\n",
            "café €\n",
            Encoding::Western,
            LineEnd::CrLf,
        );
        let little = b"\xff\xfea\0\r\0\n\0\x3d\xd8\x00\xde";
        same(little, "a\n😀", Encoding::Utf16Le, LineEnd::CrLf);
        same(b"\xfe\xff\0a\0\n", "a\n", Encoding::Utf16Be, LineEnd::Lf);
    }

    #[test]
    fn what_would_be_lost() {
        assert_eq!(decode(b"a\nb\r\nc\r\n").unwrap().loses.len(), 1);
        let decoded = decode(b"a\x0cb\x1b[0m").unwrap();
        assert_eq!(decoded.text, "a b [0m");
        assert_eq!(decoded.loses, ["control characters"]);
        let broken = decode(b"\xff\xfe\x00\xd8a").unwrap();
        assert_eq!(broken.text, "\u{fffd}");
        assert_eq!(broken.loses.len(), 1);
        assert_eq!(decode(b"\x89PNG\0\0\x01\xff"), None);
        assert_eq!(decode(b"\x01\x02\x03\xff\x05"), None);
        let western = Format {
            encoding: Encoding::Western,
            ..Format::default()
        };
        assert_eq!(encode("a日", western), Err('日'));
    }

    #[test]
    fn places() {
        let text = "é\nzwei\n\nx";
        assert_eq!(place(text, 0), (1, 1));
        assert_eq!(place(text, 4), (2, 3));
        assert_eq!(place(text, 99), (4, 2));
        assert_eq!(line(text, 2), (2, 6));
        assert_eq!(line(text, 3), (7, 7));
        assert_eq!(line(text, 9), (8, 9));
        assert_eq!(line("", 1), (0, 0));
        assert_eq!(slice(text, 2, 4), "zw");
        assert_eq!(slice(text, 2, 2), "");
        assert_eq!(slice(text, 8, 99), "x");
        assert_eq!(slice(text, 5, 1), "");
    }

    #[test]
    fn counting() {
        let of = |text| {
            let c = counts(text);
            (c.lines, c.words, c.characters)
        };
        assert_eq!(of(""), (1, 0, 0));
        assert_eq!(of("It’s well-known – yes\n\n2 é"), (3, 5, 24));
    }

    #[test]
    fn differences() {
        let to = |a: usize, b: usize, text: &str| Some((a, b, text.to_owned()));
        assert_eq!(difference("a b c", "a x c"), to(2, 3, "x"));
        assert_eq!(difference("a", "a\nb"), to(0, 1, "a\nb"));
        assert_eq!(difference("b", "ab"), to(0, 1, "ab"));
        assert_eq!(difference("aaa", "aaaa"), to(2, 3, "aa"));
        assert_eq!(difference("aäb", "ab"), to(1, 2, ""));
        assert_eq!(difference("abc", ""), to(0, 3, ""));
        assert_eq!(difference("a", "a"), None);
        assert_eq!(difference("", "a"), None);
        let change = difference("one two", "one and two").unwrap();
        assert_eq!((moved(2, &change), moved(7, &change)), (2, 11));
    }
}
