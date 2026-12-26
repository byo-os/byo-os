//! Makes a mail out of what someone has written. It only has letters of ASCII in it, and lines that aren't
//! too long, so every server on the way can pass it on.

use jiff::Zoned;

use crate::codec::{encode_base64, encode_quoted};
use crate::mime::Person;
use crate::plain;
use crate::rich::Rich;

/// A file that goes along
#[derive(Debug, Clone)]
pub struct File {
    pub name: String,
    pub kind: String,
    pub data: Vec<u8>,
}

/// All that a mail is made of
#[derive(Debug, Clone, Default)]
pub struct Letter {
    pub from: Person,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    pub subject: String,
    pub text: String,
    /// The styles of the text, if it has any
    pub looks: Option<(String, String)>,
    pub files: Vec<File>,
    /// The one that it is an answer to, and those before
    pub answers: Option<String>,
    pub references: Vec<String>,
    pub id: String,
}

/// Something that nobody else has made
pub fn random() -> String {
    let mut bytes = [0; 16];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| {
        use std::io::Read;
        f.read_exact(&mut bytes)
    });
    if read.is_err() {
        bytes = jiff::Timestamp::now().as_nanosecond().to_le_bytes();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An ID for a mail. It only says which domain it is from.
pub fn new_id(address: &str) -> String {
    let domain = address.rsplit_once('@').map_or("", |(_, d)| d);
    let is_fine = !domain.is_empty() && domain.is_ascii();
    format!(
        "{}@{}",
        random(),
        if is_fine { domain } else { "localhost" }
    )
}

/// `=?utf-8?B?…?=`, as many as it takes
fn words(text: &str) -> String {
    let mut all = Vec::new();
    let mut part = String::new();
    for c in text.chars() {
        // With all around it, a word can have 75 letters.
        if part.len() + c.len_utf8() > 45 {
            all.push(std::mem::take(&mut part));
        }
        part.push(c);
    }
    all.push(part);
    let encode = |part: &String| format!("=?utf-8?B?{}?=", byo_kit::out::base64(part.as_bytes()));
    all.iter().map(encode).collect::<Vec<_>>().join("\r\n ")
}

fn is_plain(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b' '..=b'~')) && !text.contains("=?")
}

/// Without line breaks, which would begin another header
fn single(text: &str) -> String {
    crate::codec::line(text, 2000)
}

/// Break it between words, so that lines aren't too long.
fn fold(name: &str, text: &str) -> String {
    let mut out = format!("{name}:");
    let mut width = out.len();
    for word in text.split(' ') {
        // The first word stays, as some programs don't like it otherwise.
        if width + 1 + word.len() > 76 && width > name.len() + 1 {
            out += "\r\n";
            width = 0;
        }
        out.push(' ');
        out += word;
        width += 1 + word.len();
    }
    out + "\r\n"
}

fn text_header(name: &str, text: &str) -> String {
    let text = single(text);
    // A word that is longer than a line can only be broken like this.
    match is_plain(&text) && text.split(' ').all(|w| w.len() < 500) {
        true => fold(name, &text),
        false => format!("{name}: {}\r\n", words(&text)),
    }
}

fn person(person: &Person) -> String {
    let name = single(&person.name);
    let address = single(&person.address).replace(['<', '>', ' '], "");
    if name.is_empty() {
        return address;
    }
    let is_simple = |c: char| c.is_ascii_alphanumeric() || " -_'!#$&*+/{}|~^`".contains(c);
    let name = match is_plain(&name) {
        true if name.chars().all(is_simple) => name,
        true => format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\"")),
        false => words(&name),
    };
    format!("{name} <{address}>")
}

fn people_header(name: &str, all: &[Person]) -> String {
    if all.is_empty() {
        return String::new();
    }
    let all: Vec<_> = all.iter().map(person).collect();
    format!("{name}: {}\r\n", all.join(",\r\n "))
}

/// A text part, with its headers
fn text_part(kind: &str, text: &str) -> String {
    let is_simple = text.is_ascii()
        && text
            .split('\n')
            .all(|l| l.len() < 900 && !l.starts_with("From "))
        && !text.contains(|c: char| c.is_control() && !matches!(c, '\n' | '\t'));
    let (how, text) = match is_simple {
        true => ("7bit", text.replace('\n', "\r\n")),
        false => ("quoted-printable", encode_quoted(text)),
    };
    format!("Content-Type: {kind}\r\nContent-Transfer-Encoding: {how}\r\n\r\n{text}\r\n")
}

/// The name of a file, for old and new programs
fn named(name: &str) -> String {
    let name = single(name);
    let plain: String = name
        .chars()
        .map(|c| match c {
            '"' | '\\' => '_',
            ' '..='~' => c,
            _ => '_',
        })
        .collect();
    let mut out = format!("filename=\"{plain}\"");
    if plain != name {
        let encoded = byo_kit::uri::encode(name.as_bytes()).replace('/', "%2F");
        out += &format!(";\r\n filename*=utf-8''{encoded}");
    }
    out
}

/// Parts with a line between them that is in none of them
fn several(kind: &str, parts: &[String]) -> String {
    let line = format!("=_{}", random());
    let mut out = format!("Content-Type: multipart/{kind};\r\n boundary=\"{line}\"\r\n\r\n");
    for part in parts {
        out += &format!("--{line}\r\n{part}");
    }
    out + &format!("--{line}--\r\n")
}

fn is_kind(kind: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "/.+-".contains(c);
    kind.split('/').filter(|p| !p.is_empty()).count() == 2 && kind.chars().all(is_fine)
}

fn body(letter: &Letter) -> String {
    let rich = letter.looks.as_ref();
    let rich = rich.map(|(spans, blocks)| Rich::new(&letter.text, spans, blocks));
    let plain = match &rich {
        Some(rich) => rich.to_plain(),
        None => letter.text.clone(),
    };
    let flowed = plain::flow(&plain);
    let text = text_part("text/plain; charset=utf-8; format=flowed", &flowed);
    match rich.filter(|r| !r.is_plain()) {
        Some(rich) => {
            let page = text_part("text/html; charset=utf-8", &rich.to_html());
            several("alternative", &[text, page])
        }
        None => text,
    }
}

pub fn build(letter: &Letter, now: &Zoned) -> Vec<u8> {
    let date = now.strftime("%a, %d %b %Y %H:%M:%S %z");
    let mut out = format!("Date: {date}\r\n");
    out += &people_header("From", std::slice::from_ref(&letter.from));
    out += &people_header("To", &letter.to);
    out += &people_header("Cc", &letter.cc);
    if letter.to.is_empty() && letter.cc.is_empty() {
        out += "To: undisclosed-recipients:;\r\n";
    }
    out += &text_header("Subject", &letter.subject);
    out += &format!("Message-ID: <{}>\r\n", single(&letter.id));
    if let Some(id) = &letter.answers {
        out += &format!("In-Reply-To: <{}>\r\n", single(id));
    }
    if !letter.references.is_empty() {
        let all = letter.references.iter();
        let all: Vec<_> = all.map(|id| format!("<{}>", single(id))).collect();
        out += &fold("References", &all.join(" "));
    }
    out += "MIME-Version: 1.0\r\n";
    let body = body(letter);
    if letter.files.is_empty() {
        out += &body;
        return out.into_bytes();
    }
    let mut parts = vec![body];
    for file in &letter.files {
        // Mails in mails may not be packed, so they go along as any other file.
        let is_mail = file.kind.starts_with("message/") || file.kind.starts_with("multipart/");
        let kind = match is_kind(&file.kind) && !is_mail {
            true => &*file.kind,
            false => "application/octet-stream",
        };
        parts.push(format!(
            "Content-Type: {kind}\r\nContent-Transfer-Encoding: base64\r\n\
             Content-Disposition: attachment;\r\n {}\r\n\r\n{}",
            named(&file.name),
            encode_base64(&file.data)
        ));
    }
    out += &several("mixed", &parts);
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime::{Headers, Message};

    fn letter() -> Letter {
        Letter {
            from: Person {
                name: "Ana Silva".into(),
                address: "ana@x.org".into(),
            },
            to: crate::mime::people("\"Lund, Bo\" <bo@x.org>, Zoë <z@x.org>"),
            subject: "Tea?".into(),
            text: "Hi Bo,\n\ntea at 5?\n".into(),
            id: "1@x.org".into(),
            ..Letter::default()
        }
    }

    fn now() -> Zoned {
        let zone = jiff::tz::TimeZone::fixed(jiff::tz::offset(1));
        let at: jiff::Timestamp = "2026-12-24T17:00:00Z".parse().unwrap();
        at.to_zoned(zone)
    }

    /// Whether every server would take it
    fn check(data: &[u8]) -> String {
        let text = String::from_utf8(data.to_vec()).unwrap();
        assert!(text.is_ascii());
        assert!(text.ends_with("\r\n"));
        assert!(!text.replace("\r\n", "").contains(['\r', '\n']), "{text}");
        assert!(text.split("\r\n").all(|l| l.len() < 998));
        text
    }

    #[test]
    fn a_simple_one() {
        let text = check(&build(&letter(), &now()));
        assert_eq!(
            text,
            "Date: Thu, 24 Dec 2026 18:00:00 +0100\r\nFrom: Ana Silva <ana@x.org>\r\n\
             To: \"Lund, Bo\" <bo@x.org>,\r\n =?utf-8?B?Wm/Dqw==?= <z@x.org>\r\nSubject: Tea?\r\n\
             Message-ID: <1@x.org>\r\nMIME-Version: 1.0\r\n\
             Content-Type: text/plain; charset=utf-8; format=flowed\r\n\
             Content-Transfer-Encoding: 7bit\r\n\r\nHi Bo,\r\n\r\ntea at 5?\r\n\r\n"
        );
    }

    #[test]
    fn it_can_be_read_again() {
        let mut letter = letter();
        letter.subject = "Ein sehr langer Betreff für die Übergabe der Schlüssel ".repeat(3);
        letter.text = format!(
            "{}\n> früher\nFrom here\n.",
            "Wörter ".repeat(60).trim_end()
        );
        letter.answers = Some("a@b".into());
        letter.references = (0..20)
            .map(|i| format!("{i}-long-enough@example.org"))
            .collect();
        letter.files = vec![
            File {
                name: "Größe \"1\".pdf".into(),
                kind: "application/pdf".into(),
                data: (0..=255).cycle().take(5000).collect(),
            },
            File {
                name: "x\r\nBcc: y@x.org".into(),
                kind: "text/x\r\nX: y".into(),
                data: Vec::new(),
            },
        ];
        let data = build(&letter, &now());
        let text = check(&data);
        assert!(!text.contains("\r\nBcc") && !text.contains("\r\nX:"));
        let (headers, _) = Headers::parse(&data);
        assert_eq!(headers.text("subject", 1000), letter.subject.trim());
        assert_eq!(headers.people("to"), letter.to);
        assert_eq!(headers.ids("references"), letter.references);
        assert_eq!(headers.ids("in-reply-to"), ["a@b"]);
        assert_eq!(headers.date(), Some(now().timestamp()));
        let mail = Message::read(&data);
        assert_eq!(mail.text, letter.text);
        assert_eq!(mail.attachments[0].name, "Größe \"1\".pdf");
        assert_eq!(mail.attachments[1].kind, "application/octet-stream");
        let (_, content) = Message::file(&data, 0).unwrap();
        assert_eq!(content, letter.files[0].data);
    }

    #[test]
    fn with_styles() {
        let mut letter = letter();
        letter.looks = Some(("0-2 bold".into(), String::new()));
        let mail = Message::read(&build(&letter, &now()));
        assert_eq!(mail.text, "Hi Bo,\n\ntea at 5?");
        assert!(mail.html.unwrap().contains("<b>Hi</b> Bo,"));
        // Without any, a page would say nothing more.
        letter.looks = Some((String::new(), "0 quote".into()));
        let mail = Message::read(&build(&letter, &now()));
        assert!(mail.html.is_none() && mail.text.starts_with("> Hi Bo,"));
    }

    #[test]
    fn headers_cant_be_added() {
        let mut letter = letter();
        letter.subject = "a\r\nBcc: x@y.org".into();
        letter.to[0].name = "b\nBcc: x@y.org".into();
        letter.to[0].address = "b@x.org>\r\nBcc: <x@y.org".into();
        letter.cc = Vec::new();
        let text = check(&build(&letter, &now()));
        assert!(!text.contains("\r\nBcc"), "{text}");
        letter.to.clear();
        let text = check(&build(&letter, &now()));
        assert!(text.contains("To: undisclosed-recipients:;"));
    }

    #[test]
    fn ids() {
        assert!(new_id("ana@x.org").ends_with("@x.org"));
        assert!(new_id("ana@ü.org").ends_with("@localhost"));
        assert_ne!(new_id("a@b"), new_id("a@b"));
    }
}
