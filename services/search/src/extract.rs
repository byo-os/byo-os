//! Reads the text in files. This runs in a program of its own that can't do anything else, see `worker.rs`. What it
//! reads can be from anyone, so nothing here trusts a number in a file.

use std::fs::File;
use std::io::{Read, Seek as _, SeekFrom};

use byo_feeds::markup::{self, Element, Node};
use serde::{Deserialize, Serialize};

use crate::kinds::Reader;

mod exif;
pub use exif::number_of as day_number;
mod media;
mod office;

/// How much text of one file is worth it
pub const MOST_TEXT: usize = 256 * 1024;
const MOST_TITLE: usize = 500;

/// What was in a file
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Extract {
    pub title: String,
    pub author: String,
    pub text: String,
    /// How long it is
    pub seconds: Option<i64>,
    /// The day of a photo, in days since 1970
    pub taken: Option<i64>,
    pub camera: String,
}

impl Extract {
    pub fn has_facts(&self) -> bool {
        let is_empty = self.title.is_empty() && self.author.is_empty() && self.camera.is_empty();
        !is_empty || self.seconds.is_some() || self.taken.is_some()
    }

    /// Only what can be shown and isn't too long, whatever the worker says
    pub fn cleaned(mut self) -> Self {
        self.title = clean(&self.title, MOST_TITLE);
        self.author = clean(&self.author, MOST_TITLE);
        self.camera = clean(&self.camera, MOST_TITLE);
        self.text = clean(&self.text, MOST_TEXT);
        self.seconds = self.seconds.filter(|s| (0..=100_000_000).contains(s));
        self.taken = self.taken.filter(|d| (-200_000..=200_000).contains(d));
        self
    }
}

/// Without control characters, except for new lines
pub fn clean(text: &str, most: usize) -> String {
    let mut out = String::with_capacity(text.len().min(most));
    for c in text.trim().chars() {
        if out.len() + c.len_utf8() > most {
            break;
        }
        match c {
            '\n' => out.push('\n'),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// The text of what a file has, or for [`Reader::Pdf`] and [`Reader::Media`], of what the program for it has written
pub fn read(reader: Reader, file: &mut File) -> Result<Extract, String> {
    let found = match reader {
        Reader::Plain => plain(file),
        Reader::Html | Reader::Pdf => html(file),
        Reader::Office => office::office(file),
        Reader::Book => office::book(file),
        Reader::Image => Ok(exif::read(file)),
        Reader::Media => media::read(&start(file, 1 << 20)?),
    };
    found.map(Extract::cleaned)
}

fn start(file: &mut File, most: u64) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    file.take(most)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    Ok(data)
}

fn plain(file: &mut File) -> Result<Extract, String> {
    let mut data = start(file, MOST_TEXT as u64)?;
    let has_mark = data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]);
    if !has_mark && data.iter().take(8192).any(|b| *b == 0) {
        // Its name was wrong, which isn't a problem that anyone has to know about.
        return Ok(Extract::default());
    }
    // The last letter may have been cut, and would make all of it look like something else.
    if let Err(e) = std::str::from_utf8(&data)
        && e.error_len().is_none()
    {
        data.truncate(e.valid_up_to());
    }
    Ok(Extract {
        text: markup::text_of(&data, "").into_owned(),
        ..Extract::default()
    })
}

fn html(file: &mut File) -> Result<Extract, String> {
    let data = start(file, 4 << 20)?;
    Ok(of_html(&markup::text_of(&data, "")))
}

fn of_html(text: &str) -> Extract {
    let page = markup::html(text);
    let mut found = Extract::default();
    page.each(&mut |e| match e.name.as_str() {
        "title" if found.title.is_empty() => found.title = e.text(),
        "meta" => {
            let name = e.get("name").unwrap_or_default();
            if name.eq_ignore_ascii_case("author") {
                found.author = e.get("content").unwrap_or_default().to_owned();
            }
        }
        _ => {}
    });
    add_text(&page, &mut found.text, 0);
    found
}

/// What people would see of a page
fn add_text(element: &Element, out: &mut String, depth: usize) {
    if depth > 256 {
        return;
    }
    for node in &element.children {
        if out.len() >= MOST_TEXT {
            return;
        }
        match node {
            Node::Text(text) => *out += text,
            Node::Element(e) if markup::is_hidden(&e.name) => {}
            Node::Element(e) => {
                let is_apart = markup::is_block(&e.name)
                    || matches!(e.name.as_str(), "br" | "td" | "th" | "li");
                add_text(e, out, depth + 1);
                if is_apart {
                    out.push('\n');
                }
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use std::io::Write as _;

    use super::*;

    /// A file that is gone from its folder already
    pub fn file(data: &[u8]) -> File {
        let mut file = byo::memory::anonymous().unwrap();
        file.write_all(data).unwrap();
        file.rewind().unwrap();
        file
    }

    #[test]
    fn plain_text() {
        let read = |data: &[u8]| read(Reader::Plain, &mut file(data));
        assert_eq!(read("grüße\u{7}\nx".as_bytes()).unwrap().text, "grüße \nx");
        assert_eq!(read(b"gr\xfc\xdfe").unwrap().text, "grüße");
        assert_eq!(read(b"\xff\xfea\0b\0").unwrap().text, "ab");
        assert_eq!(read(b"a\0b").unwrap(), Extract::default());
        assert_eq!(read(b"").unwrap(), Extract::default());
        // The end is in the middle of a letter.
        let long = "é".repeat(MOST_TEXT);
        let found = read(format!("a{long}").as_bytes()).unwrap().text;
        assert!(found.len() <= MOST_TEXT && found.ends_with('é'));
    }

    #[test]
    fn pages() {
        let page = "<html><head><title>A &amp; B</title><meta name=Author content='Ana'><style>x</style></head>
            <body><script>no</script><p>one<p>two <b>three</b></body>";
        let found = read(Reader::Html, &mut file(page.as_bytes())).unwrap();
        assert_eq!(
            (found.title.as_str(), found.author.as_str()),
            ("A & B", "Ana")
        );
        assert!(found.text.contains("one") && found.text.contains("two three"));
        assert!(!found.text.contains("no") && !found.text.contains('x'));
        let deep = "<div>".repeat(100_000);
        assert!(read(Reader::Html, &mut file(deep.as_bytes())).is_ok());
    }
}
