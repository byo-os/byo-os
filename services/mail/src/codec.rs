//! How letters and files are packed into mail: base64, quoted-printable, charsets, and words in headers.
//!
//! What comes from others can be broken in any way. There is always some result, and never more than
//! what was there before.

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};

/// Longer ones aren't words that anyone's program has made.
const LONGEST_WORD: usize = 2000;

/// Names that some programs use, but the standard doesn't have
const ALIASES: [(&str, &str); 9] = [
    ("cp932", "shift_jis"),
    ("ms932", "shift_jis"),
    ("cp936", "gbk"),
    ("cp949", "euc-kr"),
    ("cp950", "big5"),
    ("cp850", "windows-1252"),
    ("ansi_x3.110-1983", "windows-1252"),
    ("unicode-1-1-utf-8", "utf-8"),
    ("utf8mb4", "utf-8"),
];

/// Text in some charset. If it says none, or one that nobody knows, it is what it looks like.
pub fn decode_text(data: &[u8], charset: &str) -> String {
    let name = charset
        .trim()
        .trim_matches(['"', '\''])
        .to_ascii_lowercase();
    let alias = ALIASES.iter().find(|(from, _)| *from == name);
    let name = alias.map_or(&*name, |(_, to)| to);
    // Many say this and write UTF-8 anyway.
    let is_unsure = matches!(
        name,
        "" | "us-ascii" | "ascii" | "x-unknown" | "unknown-8bit"
    );
    let known = Encoding::for_label(name.as_bytes()).filter(|_| !is_unsure);
    let encoding = known.unwrap_or(match std::str::from_utf8(data) {
        Ok(_) => UTF_8,
        Err(_) => WINDOWS_1252,
    });
    encoding.decode(data).0.into_owned()
}

/// Without what could change how the rest looks: control characters, and those that turn text around
pub fn is_harmless(c: char) -> bool {
    !(c.is_control()
        || matches!(
            c,
            '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fffe}'
        ))
}

/// A single line without any of that, and not longer than `most` letters
pub fn line(text: &str, most: usize) -> String {
    let text = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c });
    let text: String = text.filter(|c| is_harmless(*c)).take(most * 4).collect();
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").chars().take(most).collect()
}

/// Several lines, where only line breaks and tabs stay of what can't be seen
pub fn lines(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let is_fine = |c: &char| matches!(c, '\n' | '\t') || !c.is_control();
    text.chars().filter(is_fine).collect()
}

pub fn decode_base64(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 4 * 3);
    let (mut bits, mut count) = (0_u32, 0);
    for byte in data {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            // Some put several of them after each other.
            b'=' => {
                (bits, count) = (0, 0);
                continue;
            }
            _ => continue,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    out
}

fn hex(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|d| d as u8)
}

/// In words of headers, a space is written as `_`.
pub fn decode_quoted(data: &[u8], is_word: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    // The line goes on in the next one.
    let mut is_open = false;
    for (i, line) in data.split(|b| *b == b'\n').enumerate() {
        if i > 0 && !is_open {
            out.push(b'\n');
        }
        is_open = false;
        let has_return = line.ends_with(b"\r");
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        // Spaces at the end were added on the way.
        let mut rest = if is_word { line } else { line.trim_ascii_end() };
        while let Some((byte, after)) = rest.split_first() {
            rest = after;
            match byte {
                b'=' if after.is_empty() => is_open = true,
                b'=' => match (hex(after[0]), after.get(1).copied().and_then(hex)) {
                    (Some(a), Some(b)) => {
                        out.push(a << 4 | b);
                        rest = &after[2..];
                    }
                    _ => out.push(b'='),
                },
                b'_' if is_word => out.push(b' '),
                byte => out.push(*byte),
            }
        }
        if has_return && !is_open {
            out.push(b'\r');
        }
    }
    out
}

/// `=?utf-8?Q?=C3=A9?=` at the start of a text: the charset, what is in it, and the rest
fn word(text: &str) -> Option<(&str, Vec<u8>, &str)> {
    let window = &text[..text.floor_char_boundary(LONGEST_WORD)];
    let inside = window.strip_prefix("=?")?;
    let (charset, inside) = inside.split_once('?')?;
    let (how, inside) = inside.split_once('?')?;
    let (data, rest) = inside.split_once("?=")?;
    if charset.is_empty() || charset.contains(char::is_whitespace) {
        return None;
    }
    let data = match how {
        "B" | "b" => decode_base64(data.as_bytes()),
        "Q" | "q" => decode_quoted(data.as_bytes(), true),
        _ => return None,
    };
    // A language can be after the charset.
    let charset = charset.split('*').next().unwrap_or(charset);
    Some((charset, data, &text[window.len() - rest.len()..]))
}

/// A header with such words in it
pub fn decode_words(text: &str) -> String {
    let mut out = String::new();
    // Words next to each other can share a letter, half of which is in each.
    let mut open: Option<(String, Vec<u8>)> = None;
    let mut rest = text;
    let flush = |open: &mut Option<(String, Vec<u8>)>, out: &mut String| {
        if let Some((charset, data)) = open.take() {
            *out += &decode_text(&data, &charset);
        }
    };
    while let Some(at) = rest.find("=?") {
        let (before, from) = rest.split_at(at);
        let Some((charset, data, after)) = word(from) else {
            flush(&mut open, &mut out);
            out += before;
            out += "=?";
            rest = &from[2..];
            continue;
        };
        let is_next = open.is_some() && before.chars().all(char::is_whitespace);
        match &mut open {
            Some((old, all)) if is_next && old.eq_ignore_ascii_case(charset) => all.extend(data),
            _ => {
                flush(&mut open, &mut out);
                if !is_next {
                    out += before;
                }
                open = Some((charset.to_owned(), data));
            }
        }
        rest = after;
    }
    flush(&mut open, &mut out);
    out + rest
}

/// `%20` and so on, as in names of files
pub fn decode_percent(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((byte, after)) = rest.split_first() {
        rest = after;
        let code = match (byte, after) {
            (b'%', [a, b, ..]) => hex(*a).zip(hex(*b)),
            _ => None,
        };
        match code {
            Some((a, b)) => {
                out.push(a << 4 | b);
                rest = &after[2..];
            }
            None => out.push(*byte),
        }
    }
    out
}

/// Bytes as lines of base64
pub fn encode_base64(data: &[u8]) -> String {
    let all = byo_kit::out::base64(data);
    let mut out = String::with_capacity(all.len() + all.len() / 38);
    // It only has letters of a single byte.
    for line in all.as_bytes().chunks(76) {
        out.extend(line.iter().map(|b| char::from(*b)));
        out += "\r\n";
    }
    out
}

/// Text with line breaks as `\n`, as quoted-printable
pub fn encode_quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 4);
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out += "\r\n";
        }
        let bytes = line.as_bytes();
        let mut width = 0;
        for (at, byte) in bytes.iter().enumerate() {
            let is_last = at + 1 == bytes.len();
            let is_plain = match byte {
                b' ' | b'\t' => !is_last,
                b'=' => false,
                // Some programs on the way change lines that begin with these.
                b'.' | b'F' if width == 0 => false,
                _ => byte.is_ascii_graphic(),
            };
            let size = if is_plain { 1 } else { 3 };
            if width + size > 75 {
                out += "=\r\n";
                width = 0;
            }
            match is_plain {
                true => out.push(char::from(*byte)),
                false => out += &format!("={byte:02X}"),
            }
            width += size;
        }
    }
    out
}

/// Names of folders are in a UTF-7 of their own in IMAP.
pub fn decode_folder(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some((before, after)) = rest.split_once('&') {
        out += before;
        let Some((code, end)) = after.split_once('-') else {
            return out + "&" + after;
        };
        if code.is_empty() {
            out.push('&');
        } else {
            let data = decode_base64(code.replace(',', "/").as_bytes());
            let pairs = data.chunks_exact(2);
            let units: Vec<u16> = pairs.map(|p| u16::from_be_bytes([p[0], p[1]])).collect();
            out += &String::from_utf16_lossy(&units);
        }
        rest = end;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        let all = [
            (
                "=?iso-8859-1?q?this=20is=20some=20text?=",
                "this is some text",
            ),
            ("=?utf-8?B?SMOpbMOobmU=?= <x>", "Hélène <x>"),
            // Only spaces between words are left out.
            ("a =?utf-8?Q?b?= =?utf-8?Q?_c?= d", "a b c d"),
            ("a =?utf-8?Q?b?= x =?utf-8?Q?c?=", "a b x c"),
            // Half of a letter in each
            ("=?utf-8?Q?=C3?= =?UTF-8?Q?=A9?=", "é"),
            ("=?utf-8?Q??=x", "x"),
            ("=?utf-8*en?Q?=41?=", "A"),
            ("=?nonsense?X?a?= b", "=?nonsense?X?a?= b"),
            ("=?utf-8?Q?no end", "=?utf-8?Q?no end"),
            ("=?iso-2022-jp?B?GyRCRnxLXBsoQg==?=", "日本"),
            ("=?ks_c_5601-1987?B?x9GxuQ==?=", "한국"),
            ("=? =?=?", "=? =?=?"),
        ];
        for (text, wanted) in all {
            assert_eq!(decode_words(text), wanted, "{text}");
        }
    }

    #[test]
    fn long_nonsense_takes_no_time() {
        let text = "=?a?Q?x".repeat(40_000);
        assert_eq!(decode_words(&text), text);
        let text = "=?é".repeat(40_000);
        assert_eq!(decode_words(&text), text);
    }

    #[test]
    fn quoted() {
        let decode = |t: &str| String::from_utf8(decode_quoted(t.as_bytes(), false)).unwrap();
        assert_eq!(decode("a=3Db=\r\nc  \r\nd"), "a=bc\r\nd");
        assert_eq!(decode("a=\r\n"), "a");
        assert_eq!(decode("a=\nb=\nc"), "abc");
        assert_eq!(decode("100=% =ZZ ="), "100=% =ZZ ");
        assert_eq!(decode_quoted(b"=00\nx\0y", false), b"\0\nx\0y");
        let text = "ü".repeat(60) + " end \n.\nFrom me\n=\n\n";
        let encoded = encode_quoted(&text);
        assert!(encoded.lines().all(|l| l.len() <= 76), "{encoded}");
        assert!(encoded.contains("\r\n=2E\r\n=46rom"), "{encoded}");
        assert_eq!(decode(&encoded).replace("\r\n", "\n"), text);
    }

    #[test]
    fn base64() {
        assert_eq!(decode_base64(b"aGVs\r\nbG8="), b"hello");
        assert_eq!(decode_base64(b"aGk=aGk="), b"hihi");
        assert_eq!(decode_base64(b"!a!G!k"), b"hi");
        let data: Vec<u8> = (0..=255).cycle().take(1000).collect();
        let encoded = encode_base64(&data);
        assert!(encoded.lines().all(|l| l.len() <= 76));
        assert_eq!(decode_base64(encoded.as_bytes()), data);
    }

    #[test]
    fn charsets() {
        assert_eq!(decode_text(b"\xe9", "ISO-8859-1"), "é");
        assert_eq!(decode_text("é".as_bytes(), "us-ascii"), "é");
        assert_eq!(decode_text(b"\xe9", ""), "é");
        assert_eq!(decode_text(b"\x93\xfa", "\"CP932\""), "日");
        assert_eq!(decode_text(b"\x80", "no-such-thing"), "€");
    }

    #[test]
    fn folders() {
        assert_eq!(decode_folder("Entw&APw-rfe"), "Entwürfe");
        assert_eq!(decode_folder("A &- B"), "A & B");
        assert_eq!(decode_folder("&U,BTFw-"), "台北");
        assert_eq!(decode_folder("&broken"), "&broken");
    }

    #[test]
    fn what_cant_be_seen() {
        assert_eq!(line(" a\r\n b\u{202e}c\u{200b}\x1b ", 80), "a bc");
        assert_eq!(line("abcdef", 3), "abc");
        assert_eq!(lines("a\r\nb\rc\x07"), "a\nb\nc");
    }
}
