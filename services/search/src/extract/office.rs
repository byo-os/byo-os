//! Documents that are a zip file with XML in it: those of Microsoft Office and LibreOffice, and EPUB books.

use std::fs::File;
use std::io::{BufReader, Read as _};

use byo_feeds::markup;
use quick_xml::events::Event;
use zip::ZipArchive;

use super::{Extract, MOST_TEXT, of_html};

/// Files in one document
const MOST_FILES: usize = 2000;
/// Unpacked. It is counted while reading, as what the file says about it can be wrong.
const MOST_BYTES: u64 = 64 << 20;

struct Archive<'a> {
    zip: ZipArchive<BufReader<&'a mut File>>,
    left: u64,
}

impl<'a> Archive<'a> {
    fn open(file: &'a mut File) -> Result<Self, String> {
        let zip = ZipArchive::new(BufReader::new(file)).map_err(|e| e.to_string())?;
        if zip.len() > MOST_FILES {
            return Err("too many files".into());
        }
        Ok(Self {
            zip,
            left: MOST_BYTES,
        })
    }

    /// The names of what is in it, in their order
    fn names(&self) -> Vec<String> {
        let names = self.zip.file_names().filter_map(Result::ok);
        names.map(|n| n.into_owned()).collect()
    }

    fn read(&mut self, name: &str) -> Option<String> {
        let entry = self.zip.by_name(name).ok()?;
        let mut data = Vec::new();
        entry.take(self.left).read_to_end(&mut data).ok()?;
        self.left = self.left.saturating_sub(data.len() as u64);
        Some(markup::text_of(&data, "").into_owned())
    }

    fn is_used_up(&self) -> bool {
        self.left == 0
    }
}

/// Calls `f` for all text with the names of the tags that it is in, and at the ends of tags with `None`. It stops at what
/// isn't XML any more, and doesn't know any entities but the usual ones, so a file can't make them grow.
fn walk(xml: &str, mut f: impl FnMut(&[String], Option<&str>) -> bool) {
    let mut reader = quick_xml::Reader::from_str(xml);
    let config = reader.config_mut();
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    config.allow_dangling_amp = true;
    let mut tags: Vec<String> = Vec::new();
    loop {
        let goes_on = match reader.read_event() {
            Ok(Event::Start(tag)) => {
                if tags.len() >= 200 {
                    return;
                }
                tags.push(String::from_utf8_lossy(tag.local_name().as_ref()).into_owned());
                true
            }
            Ok(Event::Empty(tag)) => {
                tags.push(String::from_utf8_lossy(tag.local_name().as_ref()).into_owned());
                let goes_on = f(&tags, None);
                tags.pop();
                goes_on
            }
            Ok(Event::End(_)) => {
                let goes_on = f(&tags, None);
                tags.pop();
                goes_on
            }
            Ok(Event::Text(text)) => text.decode().is_ok_and(|t| f(&tags, Some(&t))),
            Ok(Event::CData(text)) => text.decode().is_ok_and(|t| f(&tags, Some(&t))),
            Ok(Event::GeneralRef(name)) => {
                let letter = match name.resolve_char_ref() {
                    Ok(Some(letter)) => letter.to_string(),
                    _ => match name.decode().as_deref() {
                        Ok("amp") => "&".into(),
                        Ok("lt") => "<".into(),
                        Ok("gt") => ">".into(),
                        Ok("quot") => "\"".into(),
                        Ok("apos") => "'".into(),
                        _ => String::new(),
                    },
                };
                f(&tags, Some(&letter))
            }
            Ok(Event::Eof) | Err(_) => false,
            Ok(_) => true,
        };
        if !goes_on {
            return;
        }
    }
}

/// Title and author, which both kinds of offices and books write in the same way
fn facts(xml: &str, found: &mut Extract) {
    walk(xml, |tags, text| {
        let (Some(tag), Some(text)) = (tags.last(), text) else {
            return true;
        };
        match tag.as_str() {
            "title" => found.title += text,
            "creator" | "initial-creator" if found.author.len() < 1000 => {
                found.author += text;
                found.author.push(' ');
            }
            _ => {}
        }
        true
    });
}

/// Adds the text of a part. `is_text` says for the name of a tag whether text in it counts, as the rest are codes.
fn add(xml: &str, out: &mut String, is_text: impl Fn(&str) -> bool) {
    walk(xml, |tags, text| {
        match (tags.last(), text) {
            (Some(tag), Some(text)) if is_text(tag) => *out += text,
            (Some(tag), None) => match tag.as_str() {
                // Paragraphs, headings, rows and cells
                "p" | "h" | "br" | "tr" | "row" | "si" | "table-cell" => out.push('\n'),
                "tab" | "s" | "tc" => out.push(' '),
                _ => {}
            },
            _ => {}
        }
        out.len() < MOST_TEXT
    });
}

/// The number in `ppt/slides/slide12.xml`
fn number(name: &str) -> u32 {
    let digits: String = name.chars().filter(char::is_ascii_digit).take(9).collect();
    digits.parse().unwrap_or(0)
}

pub fn office(file: &mut File) -> Result<Extract, String> {
    let mut archive = Archive::open(file)?;
    let names = archive.names();
    let mut found = Extract::default();
    if names.iter().any(|n| n == "content.xml") {
        if let Some(xml) = archive.read("meta.xml") {
            facts(&xml, &mut found);
        }
        let xml = archive.read("content.xml").ok_or("damaged")?;
        // Text can be in any tag there, but there are also styles and scripts.
        add(&xml, &mut found.text, |tag| {
            !matches!(tag, "script" | "binary-data" | "event-listener")
        });
        return Ok(found);
    }
    if let Some(xml) = archive.read("docProps/core.xml") {
        facts(&xml, &mut found);
    }
    let is_part = |name: &str| {
        name.ends_with(".xml")
            && (name == "word/document.xml"
                || name.starts_with("word/footnotes")
                || name.starts_with("word/header")
                || name == "xl/sharedStrings.xml"
                || name.starts_with("ppt/slides/slide")
                || name.starts_with("ppt/notesSlides/notesSlide"))
    };
    let mut parts: Vec<&String> = names.iter().filter(|n| is_part(n)).collect();
    if parts.is_empty() {
        return Err("not a document".into());
    }
    // What was written comes before headers, and slides before notes.
    parts.sort_by_key(|n| {
        let is_main = n.as_str() == "word/document.xml" || n.starts_with("ppt/slides");
        (!is_main, number(n))
    });
    for name in parts {
        if found.text.len() >= MOST_TEXT || archive.is_used_up() {
            break;
        }
        if let Some(xml) = archive.read(name) {
            add(&xml, &mut found.text, |tag| tag == "t");
            found.text.push('\n');
        }
    }
    Ok(found)
}

pub fn book(file: &mut File) -> Result<Extract, String> {
    let mut archive = Archive::open(file)?;
    let names = archive.names();
    let mut found = Extract::default();
    if let Some(name) = names.iter().find(|n| n.ends_with(".opf"))
        && let Some(xml) = archive.read(name)
    {
        facts(&xml, &mut found);
    }
    // The order of the files is nearly always that of the chapters, and doesn't matter for finding something.
    let is_page = |n: &&String| [".xhtml", ".html", ".htm"].iter().any(|e| n.ends_with(e));
    for name in names.iter().filter(is_page) {
        if found.text.len() >= MOST_TEXT || archive.is_used_up() {
            break;
        }
        if let Some(page) = archive.read(name) {
            found.text += &of_html(&page).text;
            found.text.push('\n');
        }
    }
    if found == Extract::default() {
        return Err("not a book".into());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write as _};

    use zip::write::SimpleFileOptions;

    use super::*;
    use crate::extract::tests::file;

    fn archive(all: &[(&str, &str)]) -> File {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in all {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        file(&zip.finish().unwrap().into_inner())
    }

    #[test]
    fn documents() {
        let core = "<cp:coreProperties xmlns:dc='x'><dc:title>Plan</dc:title><dc:creator>Ana</dc:creator></cp:coreProperties>";
        let text = "<w:document><w:p><w:r><w:t>Tom &amp; J&#101;rry</w:t></w:r></w:p><w:p><w:instrText>no</w:instrText>
            <w:r><w:t>two</w:t></w:r></w:p></w:document>";
        let found = office(&mut archive(&[
            ("docProps/core.xml", core),
            ("word/document.xml", text),
        ]))
        .unwrap();
        assert_eq!((found.title.as_str(), found.author.trim()), ("Plan", "Ana"));
        assert_eq!(
            found.text.split_whitespace().collect::<Vec<_>>(),
            ["Tom", "&", "Jerry", "two"]
        );

        let slides = [
            ("ppt/slides/slide10.xml", "<a:t>ten</a:t>"),
            ("ppt/slides/slide2.xml", "<a:t>two</a:t>"),
        ];
        let found = office(&mut archive(&slides)).unwrap();
        assert_eq!(found.text, "two\nten\n");

        let content =
            "<office:text><text:p>one<text:s/>line</text:p><text:h>two</text:h></office:text>";
        let found = office(&mut archive(&[("content.xml", content)])).unwrap();
        assert_eq!(found.text, "one line\ntwo\n");

        assert!(office(&mut archive(&[("a.txt", "x")])).is_err());
        assert!(office(&mut file(b"PK\x03\x04 nothing")).is_err());
    }

    #[test]
    fn books() {
        let opf = "<package><metadata><dc:title>Tales</dc:title><dc:creator>Ana</dc:creator></metadata></package>";
        let page = "<html><head><title>1</title></head><body><p>Once</p></body></html>";
        let found = book(&mut archive(&[("a/b.opf", opf), ("a/1.xhtml", page)])).unwrap();
        assert_eq!((found.title.as_str(), found.text.trim()), ("Tales", "Once"));
    }

    #[test]
    fn files_that_grow() {
        // Entities of its own mean nothing.
        let laughs = "<!DOCTYPE a [<!ENTITY b 'ha'><!ENTITY c '&b;&b;'>]><a:t>&c;x</a:t>";
        let found = office(&mut archive(&[("ppt/slides/slide1.xml", laughs)])).unwrap();
        assert_eq!(found.text, "x\n");
        // 72 MB of the same letter are small as a zip file.
        let long = format!("<a:t>{}</a:t>", "a".repeat(12 << 20));
        let all: Vec<(String, &str)> = (0..6)
            .map(|n| (format!("ppt/slides/slide{n}.xml"), long.as_str()))
            .collect();
        let all: Vec<(&str, &str)> = all.iter().map(|(n, t)| (n.as_str(), *t)).collect();
        let mut file = archive(&all);
        let mut archive = Archive::open(&mut file).unwrap();
        for (name, _) in all {
            archive.read(name);
        }
        assert!(archive.is_used_up());
    }
}
