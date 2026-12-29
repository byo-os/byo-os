//! What is in a mail: who it is from, its text, and the files that came with it (RFC 5322 and 2045).
//!
//! A mail can be made by anyone to be as confusing as possible. So everything here has a limit, and names
//! of files are only names.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;

use jiff::Timestamp;
use jiff::fmt::rfc2822::DateTimeParser;
use serde::{Deserialize, Serialize};

use crate::{codec, html};

const MOST_HEADERS: usize = 1000;
const LARGEST_HEADER: usize = 256 * 1024;
const DEEPEST: usize = 20;
const MOST_PARTS: usize = 400;
/// People in a header. Lists with more are shown without the rest.
const MOST_PEOPLE: usize = 500;
/// Mails that an answer belongs to
const MOST_REFERENCES: usize = 60;
/// More text than that isn't shown, but still in the file.
const LONGEST_TEXT: usize = 2 << 20;
const LONGEST_HTML: usize = 4 << 20;
/// Pictures that are put into a page
const MOST_PICTURES: usize = 12 << 20;

/// Someone that a mail is from or to
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    #[serde(rename = "n", default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "a", default)]
    pub address: String,
}

impl Person {
    /// What to call them
    pub fn title(&self) -> &str {
        match self.name.is_empty() {
            true => &self.address,
            false => &self.name,
        }
    }

    pub fn domain(&self) -> &str {
        self.address.rsplit_once('@').map_or("", |(_, d)| d)
    }

    pub fn is(&self, address: &str) -> bool {
        self.address.eq_ignore_ascii_case(address)
    }

    /// `"Silva, Ana" <ana@example.org>`, as it is written into a field
    pub fn show(&self) -> String {
        if self.name.is_empty() {
            return self.address.clone();
        }
        let is_plain = |c: char| c.is_alphanumeric() || " -_'’".contains(c) || !c.is_ascii();
        match self.name.chars().all(is_plain) {
            true => format!("{} <{}>", self.name, self.address),
            false => {
                let name = self.name.replace('\\', "\\\\").replace('"', "\\\"");
                format!("\"{name}\" <{}>", self.address)
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Headers(Vec<(String, Vec<u8>)>);

impl Headers {
    /// Returns where what comes after them begins.
    pub fn parse(data: &[u8]) -> (Self, usize) {
        let mut all: Vec<(String, Vec<u8>)> = Vec::new();
        let mut at = 0;
        while at < data.len() {
            let end = data[at..].iter().position(|b| *b == b'\n');
            let end = end.map_or(data.len(), |e| at + e + 1);
            let line = data[at..end].trim_ascii_end();
            if line.is_empty() {
                at = end;
                break;
            }
            // Without an empty line before it, this is what is in the mail already.
            if line.starts_with(b"--") {
                break;
            }
            at = end;
            if line[0] == b' ' || line[0] == b'\t' {
                if let Some((_, value)) = all.last_mut()
                    && value.len() + line.len() < LARGEST_HEADER
                {
                    value.extend(line);
                }
                continue;
            }
            let Some(colon) = line.iter().position(|b| *b == b':') else {
                continue;
            };
            if all.len() < MOST_HEADERS {
                let name = String::from_utf8_lossy(line[..colon].trim_ascii());
                let value = line[colon + 1..].trim_ascii_start();
                let value = &value[..value.len().min(LARGEST_HEADER)];
                all.push((name.to_ascii_lowercase(), value.to_vec()));
            }
        }
        (Self(all), at)
    }

    /// The first one with this name, which has small letters. Others are ignored, as most programs do.
    pub fn raw(&self, name: &str) -> String {
        let found = self.0.iter().find(|(n, _)| n == name);
        found.map_or(String::new(), |(_, v)| codec::decode_text(v, ""))
    }

    pub fn text(&self, name: &str, most: usize) -> String {
        codec::line(&codec::decode_words(&self.raw(name)), most)
    }

    pub fn people(&self, name: &str) -> Vec<Person> {
        people(&self.raw(name))
    }

    /// Those in brackets, such as in `References`
    pub fn ids(&self, name: &str) -> Vec<String> {
        let text = self.raw(name);
        let ids = text.split('<').skip(1).filter_map(|p| p.split_once('>'));
        let ids = ids.map(|(id, _)| id.trim());
        let is_fine = |id: &&str| {
            !id.is_empty() && id.len() < 1000 && id.chars().all(|c| c.is_ascii_graphic())
        };
        let mut ids: Vec<_> = ids.filter(is_fine).map(str::to_owned).collect();
        // The first one is where it all began, and the last ones are the closest.
        if ids.len() > MOST_REFERENCES {
            ids.drain(1..ids.len() - MOST_REFERENCES + 1);
        }
        ids
    }

    pub fn date(&self) -> Option<Timestamp> {
        const PARSER: DateTimeParser = DateTimeParser::new().relaxed_weekday(true);
        let text = codec::line(&self.raw("date"), 100);
        // Some write the name of the time zone after it, which isn't always one that is known.
        let bare = text.split('(').next().unwrap_or_default().trim();
        let parsed = PARSER.parse_timestamp(bare);
        parsed.or_else(|_| bare.parse::<Timestamp>()).ok()
    }
}

/// Read a list of addresses, as in `To`.
pub fn people(text: &str) -> Vec<Person> {
    let mut all = Vec::new();
    let (mut name, mut comment) = (String::new(), String::new());
    let mut address: Option<String> = None;
    let mut letters = text.chars();
    loop {
        let letter = letters.next();
        match letter {
            Some('"') => {
                while let Some(c) = letters.next() {
                    match c {
                        '"' => break,
                        '\\' => name.extend(letters.next()),
                        c => name.push(c),
                    }
                }
            }
            Some('(') => {
                let mut depth = 1;
                while let Some(c) = letters.next() {
                    match c {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        '\\' => {
                            comment.extend(letters.next());
                            continue;
                        }
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                    comment.push(c);
                }
            }
            Some('<') => {
                let inside: String = letters.by_ref().take_while(|c| *c != '>').collect();
                // An old way to say how to get there
                let plain = match inside.starts_with('@') {
                    true => inside.rsplit(':').next().unwrap_or_default(),
                    false => &inside,
                };
                // Only the first one is it.
                address.get_or_insert_with(|| plain.to_owned());
            }
            // The name of a group, such as `undisclosed-recipients:;`
            Some(':') if address.is_none() && !name.contains('@') => name.clear(),
            Some(',' | ';') | None => {
                let (name, comment) = (std::mem::take(&mut name), std::mem::take(&mut comment));
                all.extend(person(&name, &comment, address.take()));
                if letter.is_none() || all.len() >= MOST_PEOPLE {
                    return all;
                }
            }
            Some(c) => name.push(c),
        }
    }
}

fn person(name: &str, comment: &str, address: Option<String>) -> Option<Person> {
    // `ana@example.org (Ana)` is how it was done once.
    let (name, address) = match address {
        Some(address) => (name, address),
        None if name.trim().is_empty() => return None,
        None => (comment, name.to_owned()),
    };
    let address: String = address
        .chars()
        .filter(|c| !c.is_whitespace() && !byo_kit::plain::is_odd(*c))
        .take(320)
        .collect();
    let mut name = codec::line(&codec::decode_words(name), 200);
    if let Some(inside) = name.strip_prefix('\'').and_then(|n| n.strip_suffix('\'')) {
        name = inside.to_owned();
    }
    if name.eq_ignore_ascii_case(&address) {
        name.clear();
    }
    (!address.is_empty() || !name.is_empty()).then_some(Person { name, address })
}

/// Whether something can be written to this address, and nothing else can be hidden in it
pub fn is_address(text: &str) -> bool {
    let Some((name, domain)) = text.rsplit_once('@') else {
        return false;
    };
    let is_fine = |c: char| !c.is_whitespace() && !c.is_control() && !"<>()[],;:\\\"".contains(c);
    let is_host = |c: char| c.is_alphanumeric() || c == '-' || c == '.';
    !name.is_empty()
        && text.len() <= 254
        && name.chars().all(|c| is_fine(c) && c != '@')
        && domain.chars().all(is_host)
        && domain.split('.').all(|p| !p.is_empty())
}

/// What is odd about whoever has sent something
pub fn oddities(from: &Person, reply_to: &[Person]) -> Vec<&'static str> {
    let mut all = Vec::new();
    // “ana@bank.example” <x@elsewhere.example>
    let name = from.name.to_lowercase();
    let claimed = name.split(|c: char| c.is_whitespace() || "<>()[],;\"'“”„".contains(c));
    let looks_like_one = |w: &&str| {
        let parts = w.split_once(['@', '＠', '﹫']);
        parts.is_some_and(|(name, domain)| !name.is_empty() && !domain.is_empty())
    };
    let mut claimed = claimed.filter(looks_like_one);
    if claimed.any(|w| !w.eq_ignore_ascii_case(&from.address)) {
        all.push("other-address");
    }
    let domain = from.domain().to_lowercase();
    // Letters of other alphabets can look exactly like Latin ones.
    if !domain.is_ascii() || domain.split('.').any(|p| p.starts_with("xn--")) {
        all.push("odd-domain");
    }
    let is_elsewhere = |p: &Person| !p.domain().eq_ignore_ascii_case(&domain);
    if reply_to.iter().any(is_elsewhere) {
        all.push("other-reply");
    }
    all
}

/// A name for a file that came with a mail. It can't be a path, be hidden, or look like another kind of file.
pub fn file_name(name: &str, kind: &str) -> String {
    let name = codec::line(name, 400);
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.replace([':', '\0'], "-");
    let name = name
        .trim_start_matches(['.', ' ', '~', '-'])
        .trim_end_matches(['.', ' ']);
    // Files can't have longer names, and the end says what it is.
    let (stem, end) = match name.rsplit_once('.') {
        Some((stem, end)) if end.len() <= 16 && !stem.is_empty() => (stem, format!(".{end}")),
        _ => (name, String::new()),
    };
    let stem = &stem[..stem.floor_char_boundary(150)];
    if !stem.is_empty() {
        return format!("{stem}{end}");
    }
    let end = byo_kit::types::patterns_of(kind);
    let end = end.iter().find_map(|p| p.strip_prefix('*'));
    format!("Attachment{}", end.unwrap_or_default())
}

/// `text/plain; charset=utf-8`: what comes first, and the rest by names
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Value {
    pub main: String,
    params: Vec<(String, String)>,
}

impl Value {
    pub fn parse(text: &str) -> Self {
        let mut parts = Vec::new();
        let mut part = String::new();
        let mut is_quoted = false;
        let mut letters = text.chars();
        while let Some(c) = letters.next() {
            match c {
                '"' => is_quoted = !is_quoted,
                '\\' if is_quoted => part.extend(letters.next()),
                ';' if !is_quoted => parts.push(std::mem::take(&mut part)),
                c => part.push(c),
            }
        }
        parts.push(part);
        let mut parts = parts.into_iter();
        let main = parts.next().unwrap_or_default();
        let main = main
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let pairs = parts.filter_map(|p| {
            let (name, value) = p.split_once('=')?;
            Some((name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        });
        let params = join_params(pairs.take(100).collect());
        Self { main, params }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        let mut params = self.params.iter();
        params.find(|(n, _)| n == name).map(|(_, v)| &**v)
    }
}

/// Long ones come in several parts, `name*0*`, `name*1` and so on, which can have a charset (RFC 2231).
fn join_params(all: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut split: Vec<(String, usize, bool, String)> = Vec::new();
    for (name, value) in all {
        let Some((base, rest)) = name.split_once('*') else {
            out.push((name, codec::decode_words(&value)));
            continue;
        };
        let is_encoded = rest.is_empty() || rest.ends_with('*');
        let number = rest.trim_end_matches('*').parse().unwrap_or(0);
        split.push((base.to_owned(), number, is_encoded, value));
    }
    split.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    let mut rest = &split[..];
    while let Some(first) = rest.first() {
        let count = rest.iter().take_while(|p| p.0 == first.0).count();
        let mut charset = String::new();
        let mut data = Vec::new();
        for (i, (_, _, is_encoded, value)) in rest[..count].iter().enumerate() {
            let mut value = &**value;
            if !is_encoded {
                data.extend(value.bytes());
                continue;
            }
            if i == 0 {
                // charset'language'text
                let mut parts = value.splitn(3, '\'');
                if let (Some(set), Some(_), Some(text)) = (parts.next(), parts.next(), parts.next())
                {
                    set.clone_into(&mut charset);
                    value = text;
                }
            }
            data.extend(codec::decode_percent(value));
        }
        let value = codec::decode_text(&data, &charset);
        // Those are better than the ones for old programs.
        out.retain(|(n, _)| *n != first.0);
        out.push((first.0.clone(), value));
        rest = &rest[count..];
    }
    out
}

/// A part of a mail, which can have others in it
#[derive(Debug, Clone)]
pub struct Part {
    pub kind: Value,
    pub headers: Headers,
    body: Range<usize>,
    children: Vec<Part>,
}

impl Part {
    pub fn parse(data: &[u8]) -> Self {
        let mut left = MOST_PARTS;
        Self::parse_in(data, 0..data.len(), 0, "text/plain", &mut left)
    }

    fn parse_in(
        data: &[u8],
        range: Range<usize>,
        depth: usize,
        usual: &str,
        left: &mut usize,
    ) -> Self {
        let (headers, begins) = Headers::parse(&data[range.clone()]);
        let body = range.start + begins..range.end;
        let mut kind = Value::parse(&headers.raw("content-type"));
        if !kind.main.contains('/') {
            kind.main = usual.to_owned();
        }
        let mut children = Vec::new();
        let boundary = kind.get("boundary").filter(|b| !b.is_empty());
        if let Some(boundary) = boundary.filter(|_| kind.main.starts_with("multipart/"))
            && depth < DEEPEST
        {
            let usual = match &*kind.main {
                "multipart/digest" => "message/rfc822",
                _ => "text/plain",
            };
            for child in split(&data[body.clone()], boundary) {
                if *left == 0 {
                    break;
                }
                *left -= 1;
                let child = body.start + child.start..body.start + child.end;
                children.push(Self::parse_in(data, child, depth + 1, usual, left));
            }
        }
        // One that says it has parts, but has none, is a text.
        if kind.main.starts_with("multipart/") && children.is_empty() {
            kind = Value::parse("text/plain");
        }
        Self {
            kind,
            headers,
            body,
            children,
        }
    }

    /// What is in it, as it was before it was packed
    pub fn content(&self, data: &[u8]) -> Vec<u8> {
        let body = &data[self.body.clone()];
        let how = self.headers.raw("content-transfer-encoding");
        match &*how.trim().to_ascii_lowercase() {
            "base64" => codec::decode_base64(body),
            "quoted-printable" => codec::decode_quoted(body, false),
            _ => body.to_vec(),
        }
    }

    fn text(&self, data: &[u8]) -> String {
        let content = self.content(data);
        let charset = self.kind.get("charset").unwrap_or_default();
        // Some write it only into the page itself.
        let charset = match charset.is_empty() && self.kind.main == "text/html" {
            true => charset_of_page(&content),
            false => charset.to_owned(),
        };
        codec::decode_text(&content, &charset)
    }

    /// Whether it is a file, and what that is called
    fn name(&self) -> (bool, Option<String>) {
        let place = Value::parse(&self.headers.raw("content-disposition"));
        let name = place.get("filename").or_else(|| self.kind.get("name"));
        (place.main == "attachment", name.map(str::to_owned))
    }

    fn id(&self) -> Option<String> {
        let id = self.headers.raw("content-id");
        let id = id.trim().trim_matches(['<', '>']).to_owned();
        (!id.is_empty()).then_some(id)
    }
}

fn charset_of_page(content: &[u8]) -> String {
    let start = String::from_utf8_lossy(&content[..content.len().min(2048)]).to_lowercase();
    let Some((_, after)) = start.split_once("charset=") else {
        return String::new();
    };
    let after = after.trim_start_matches(['"', '\'', ' ']);
    let is_name = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
    after.chars().take_while(|c| is_name(*c)).collect()
}

/// Where the parts are that `--boundary` is between
fn split(body: &[u8], boundary: &str) -> Vec<Range<usize>> {
    let line = format!("--{boundary}");
    let line = line.trim_end().as_bytes();
    let mut all = Vec::new();
    let mut start = None;
    let mut at = 0;
    while at < body.len() && all.len() <= MOST_PARTS {
        let end = body[at..].iter().position(|b| *b == b'\n');
        let end = end.map_or(body.len(), |e| at + e + 1);
        let rest = body[at..end].strip_prefix(line).map(<[u8]>::trim_ascii);
        let is_end = rest == Some(b"--");
        if is_end || rest.is_some_and(<[u8]>::is_empty) {
            if let Some(start) = start.take() {
                // The line break before it belongs to the boundary.
                let mut last = at;
                if last > start && body[last - 1] == b'\n' {
                    last -= 1;
                }
                if last > start && body[last - 1] == b'\r' {
                    last -= 1;
                }
                all.push(start..last);
            }
            if is_end {
                return all;
            }
            start = Some(end);
        }
        at = end;
    }
    // It was cut off, or the end is missing.
    all.extend(start.map(|s| s..body.len()));
    all
}

/// Something that came with a mail
#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub kind: String,
    pub size: usize,
    /// It is a picture that is shown in the page.
    pub is_inline: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Message {
    pub text: String,
    /// The page, if there is one. Pictures that came with it are in it.
    pub html: Option<String>,
    pub attachments: Vec<Attachment>,
    /// Nobody can read it here.
    pub is_encrypted: bool,
}

/// What a part of a mail is about: text, or the same as a page
#[derive(Default)]
struct Block {
    text: Option<String>,
    html: Option<String>,
}

/// Which parts are what
#[derive(Default)]
struct Sorted<'a> {
    blocks: Vec<Block>,
    files: Vec<&'a Part>,
}

fn sort<'a>(part: &'a Part, data: &[u8], out: &mut Sorted<'a>) {
    let kind = &*part.kind.main;
    if kind == "multipart/alternative" {
        // All say the same, so it is one block.
        let mut inside = Sorted::default();
        part.children
            .iter()
            .for_each(|c| sort(c, data, &mut inside));
        let mut block = Block::default();
        for other in inside.blocks {
            block.text = block.text.or(other.text);
            // The last one is the best.
            block.html = other.html.or(block.html);
        }
        if block.text.is_some() || block.html.is_some() {
            out.blocks.push(block);
        }
        out.files.extend(inside.files);
        return;
    }
    if kind.starts_with("multipart/") {
        return part.children.iter().for_each(|c| sort(c, data, out));
    }
    let (is_file, name) = part.name();
    // A text with a name after another one is a file, whatever it says.
    let is_text = !is_file && (name.is_none() || out.blocks.is_empty());
    match kind {
        "text/plain" if is_text => {
            let mut text = part.text(data);
            if part
                .kind
                .get("format")
                .is_some_and(|f| f.eq_ignore_ascii_case("flowed"))
            {
                let joins = part
                    .kind
                    .get("delsp")
                    .is_some_and(|d| d.eq_ignore_ascii_case("yes"));
                text = crate::plain::unflow(&text, joins);
            }
            out.blocks.push(Block {
                text: Some(text),
                html: None,
            });
        }
        "text/html" if is_text => out.blocks.push(Block {
            text: None,
            html: Some(part.text(data)),
        }),
        _ => out.files.push(part),
    }
}

/// Signatures of programs are nothing for people.
fn is_signature(kind: &str) -> bool {
    matches!(
        kind,
        "application/pgp-signature"
            | "application/pkcs7-signature"
            | "application/x-pkcs7-signature"
    )
}

fn cut(mut text: String, most: usize) -> String {
    text.truncate(text.floor_char_boundary(most));
    text
}

fn attachment(part: &Part, data: &[u8]) -> Attachment {
    let kind = part.kind.main.clone();
    let name = part.name().1.unwrap_or_default();
    let name = match (&*kind, name.is_empty()) {
        ("message/rfc822", true) => {
            let (headers, _) = Headers::parse(&part.content(data));
            let subject = headers.text("subject", 80).replace(['/', '\\'], "-");
            match subject.is_empty() {
                true => "Mail.eml".to_owned(),
                false => format!("{subject}.eml"),
            }
        }
        ("text/calendar", true) => "Invitation.ics".to_owned(),
        _ => name,
    };
    Attachment {
        name: file_name(&name, &kind),
        size: part.content(data).len(),
        kind,
        is_inline: false,
    }
}

impl Message {
    pub fn read(data: &[u8]) -> Self {
        let root = Part::parse(data);
        let mut sorted = Sorted::default();
        sort(&root, data, &mut sorted);
        let is_encrypted = matches!(
            &*root.kind.main,
            "multipart/encrypted" | "application/pkcs7-mime" | "application/x-pkcs7-mime"
        );
        let has_page = sorted.blocks.iter().any(|b| b.html.is_some());
        let mut text = String::new();
        let mut page = String::new();
        for block in &sorted.blocks {
            let plain = match (&block.text, &block.html) {
                (Some(text), Some(html)) if text.trim().is_empty() => html::to_text(html),
                (Some(text), _) => text.clone(),
                (None, Some(html)) => {
                    html::to_text(&html[..html.floor_char_boundary(LONGEST_HTML)])
                }
                (None, None) => continue,
            };
            let plain = codec::lines(&plain);
            if !text.is_empty() {
                text += "\n\n";
            }
            text += plain.trim_end();
            if has_page {
                match &block.html {
                    Some(html) => page += html,
                    None => page += &html::from_text(&plain),
                }
            }
        }
        let files = files_of(&sorted);
        let mut attachments: Vec<_> = files.iter().map(|p| attachment(p, data)).collect();
        let mut html = has_page.then_some(page);
        if let Some(page) = &mut html {
            *page = cut(std::mem::take(page), LONGEST_HTML);
            embed(page, &files, &mut attachments, data);
        }
        Self {
            text: cut(text, LONGEST_TEXT),
            html,
            attachments,
            is_encrypted,
        }
    }

    /// The content of one of the attachments
    pub fn file(data: &[u8], at: usize) -> Option<(Attachment, Vec<u8>)> {
        let root = Part::parse(data);
        let mut sorted = Sorted::default();
        sort(&root, data, &mut sorted);
        let part = *files_of(&sorted).get(at)?;
        Some((attachment(part, data), part.content(data)))
    }
}

fn files_of<'a>(sorted: &Sorted<'a>) -> Vec<&'a Part> {
    let files = sorted.files.iter().copied();
    files.filter(|p| !is_signature(&p.kind.main)).collect()
}

fn embed(page: &mut String, files: &[&Part], attachments: &mut [Attachment], data: &[u8]) {
    let ids: Vec<_> = files.iter().map(|p| p.id()).collect();
    if ids.iter().all(Option::is_none) {
        return;
    }
    let left = Cell::new(MOST_PICTURES);
    // A page can have the same one a thousand times.
    let used: RefCell<HashMap<usize, String>> = RefCell::default();
    let new = html::embed(page, |id| {
        let at = ids.iter().position(|i| i.as_deref() == Some(id))?;
        let kind = &*attachments[at].kind;
        let is_picture = matches!(
            kind,
            "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/bmp"
        );
        let mut used = used.borrow_mut();
        let picture = is_picture.then(|| {
            used.entry(at).or_insert_with(|| {
                let content = byo_kit::out::base64(&files[at].content(data));
                format!("data:{kind};base64,{content}")
            })
        })?;
        left.set(left.get().checked_sub(picture.len())?);
        Some(picture.clone())
    });
    *page = new;
    for at in used.into_inner().into_keys() {
        attachments[at].is_inline = true;
    }
}

/// Whether a mail has files, as far as one can say from how it begins
pub fn may_have_files(kind: &str) -> bool {
    Value::parse(kind).main == "multipart/mixed"
}

#[cfg(test)]
#[path = "mime_tests.rs"]
mod tests;
