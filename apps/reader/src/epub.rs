//! EPUB 2 and 3: a ZIP archive with pages of XHTML, and files that say in which order they are.
//!
//! See <https://www.w3.org/TR/epub-33/>. Everything in it is only data: `content.rs` takes the text out of the pages, and
//! nothing in a book can start a script or ask a server. Books with DRM can't be read, and we say so.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use byo_feeds::address;
use byo_feeds::markup::{self, Element};
use byo_kit::tr;
use byo_kit::uri;
use zip::ZipArchive;

use byo_kit::mirror::Writing;

use crate::content::{self, Block, Places, Sheet};

/// How large a file in it can be, also once it is unpacked
const LARGEST: u64 = 64 << 20;
const LARGEST_SHEET: u64 = 2 << 20;
const MOST_PAGES: usize = 5_000;
const MOST_CONTENTS: usize = 10_000;
const DEEPEST: u8 = 6;

/// The fonts of some books are hidden in this way, which has nothing to do with DRM.
const FONTS: [&str; 2] = [
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#rc",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// The file can't be read at all.
    File,
    /// It is something else.
    NotBook,
    Protected,
    /// There is nothing to read in it.
    Empty,
}

impl Trouble {
    /// A title and a sentence for people
    pub fn text(self) -> (&'static str, &'static str) {
        match self {
            Self::File => (
                tr!("The book couldn’t be opened"),
                tr!("The file couldn’t be read. It may have been moved or deleted."),
            ),
            Self::NotBook => (
                tr!("The book couldn’t be opened"),
                tr!("The file is damaged or isn’t an EPUB book."),
            ),
            Self::Protected => (
                tr!("This book is protected"),
                tr!(
                    "Books with copy protection (DRM) can only be read in the apps of the store they are from."
                ),
            ),
            Self::Empty => (
                tr!("The book couldn’t be opened"),
                tr!("There are no pages in this file."),
            ),
        }
    }
}

/// A line of the table of contents
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub label: String,
    pub level: u8,
    /// Which page file it is in, from 0
    pub page: usize,
    /// The `id` in it, which can be empty
    pub anchor: String,
}

/// What is known without reading the pages
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub title: String,
    pub authors: Vec<String>,
    pub language: String,
    /// Such as an ISBN. It is the same for all copies.
    pub identifier: String,
    /// The path of the picture
    pub cover: Option<String>,
}

type Archive = ZipArchive<BufReader<File>>;

pub struct Book {
    archive: Archive,
    /// Names as they are in the archive, by those in lower case, as many books write them differently
    names: HashMap<String, String>,
    pub about: About,
    /// The files with the pages, in their order, and how large they are
    pub pages: Vec<(String, u64)>,
    pub contents: Vec<Entry>,
    /// Text goes from right to left, and so do pages.
    pub is_reversed: bool,
    /// It says that they go from left to right.
    pub is_forward: bool,
    /// How the page that was read last is written, if it says so
    pub writing: Option<Writing>,
    sheets: HashMap<String, Sheet>,
}

fn read(archive: &mut Archive, name: &str, most: u64) -> Option<Vec<u8>> {
    let file = archive.by_name(name).ok()?;
    if file.size() > most {
        return None;
    }
    let mut data = Vec::new();
    // What the archive says about the size can be wrong.
    let count = file.take(most + 1).read_to_end(&mut data).ok()?;
    (count as u64 <= most).then_some(data)
}

/// The path in the archive, without what comes after a `#`
fn path(base: &str, to: &str) -> String {
    let to = uri::decode(to.split(['#', '?']).next().unwrap_or_default());
    address::relative(base, &to)
        .trim_start_matches('/')
        .to_owned()
}

fn anchor(to: &str) -> String {
    to.split_once('#')
        .map(|(_, a)| uri::decode(a))
        .unwrap_or_default()
}

impl Book {
    pub fn open(path: &Path) -> Result<Self, Trouble> {
        let file = File::open(path).map_err(|_| Trouble::File)?;
        let archive = ZipArchive::new(BufReader::new(file)).map_err(|_| Trouble::NotBook)?;
        let names = archive
            .file_names()
            .filter_map(Result::ok)
            .map(|n| n.into_owned());
        let names = names.map(|n| (n.to_lowercase(), n)).collect();
        let mut book = Self {
            archive,
            names,
            about: About::default(),
            pages: Vec::new(),
            contents: Vec::new(),
            is_reversed: false,
            is_forward: false,
            writing: None,
            sheets: HashMap::new(),
        };
        if book.is_protected() {
            return Err(Trouble::Protected);
        }
        let start = book.xml("META-INF/container.xml").ok_or(Trouble::NotBook)?;
        let root = start.find("rootfile").and_then(|r| r.value("full-path"));
        let root = root.map(|r| self::path("", r)).ok_or(Trouble::NotBook)?;
        let package = book.xml(&root).ok_or(Trouble::NotBook)?;
        let package = package.find("package").ok_or(Trouble::NotBook)?;
        book.read_package(package, &root);
        match book.pages.is_empty() {
            true => Err(Trouble::Empty),
            false => Ok(book),
        }
    }

    /// A file of the book, by its path
    pub fn file(&mut self, name: &str) -> Option<Vec<u8>> {
        self.file_up_to(name, LARGEST)
    }

    fn file_up_to(&mut self, name: &str, most: u64) -> Option<Vec<u8>> {
        let name = self.names.get(&name.to_lowercase())?.clone();
        read(&mut self.archive, &name, most)
    }

    fn xml(&mut self, name: &str) -> Option<Element> {
        let data = self.file(name)?;
        Some(markup::xml(&markup::text_of(&data, "")))
    }

    fn is_protected(&mut self) -> bool {
        if self.names.contains_key("meta-inf/license.lcpl") {
            return true;
        }
        let Some(list) = self.xml("META-INF/encryption.xml") else {
            return false;
        };
        let mut is_protected = false;
        list.each(&mut |e| {
            // The prefix is whatever the file calls it.
            let name = e.name.rsplit(':').next().unwrap_or_default();
            if name == "encrypteddata" {
                let mut is_font = false;
                e.each(&mut |method| {
                    let how = method
                        .get("algorithm")
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    is_font |= FONTS.contains(&how.as_str());
                });
                is_protected |= !is_font;
            }
        });
        is_protected
    }

    fn read_package(&mut self, package: &Element, root: &str) {
        let empty = Element::default();
        let about = package.child("metadata").unwrap_or(&empty);
        // EPUB 2 has these in `dc-metadata` in some files.
        let about = about.child("dc-metadata").unwrap_or(about);
        let line = |name: &str| {
            about
                .text_of(name)
                .map(|t| markup::line(&t))
                .unwrap_or_default()
        };
        let authors = about.all("dc:creator").map(|c| markup::line(&c.text()));
        let mut authors: Vec<_> = authors.filter(|a| !a.is_empty()).take(20).collect();
        authors.dedup();

        struct File<'a> {
            path: String,
            kind: &'a str,
            properties: &'a str,
        }
        let mut files = HashMap::new();
        for item in package
            .child("manifest")
            .into_iter()
            .flat_map(|m| m.all("item"))
        {
            let (Some(id), Some(to)) = (item.value("id"), item.value("href")) else {
                continue;
            };
            let file = File {
                path: path(root, to),
                kind: item.value("media-type").unwrap_or_default(),
                properties: item.get("properties").unwrap_or_default(),
            };
            files.insert(id, file);
        }
        let has = |file: &File, what: &str| file.properties.split_whitespace().any(|p| p == what);

        let is_picture = |f: &&File| f.kind.starts_with("image/");
        let metas = package
            .child("metadata")
            .into_iter()
            .flat_map(|m| m.all("meta"));
        let mut metas = metas.filter(|m| m.get("name") == Some("cover"));
        let cover = files.values().find(|f| has(f, "cover-image"));
        let cover = cover.or_else(|| {
            files
                .get(metas.next()?.value("content")?)
                .filter(is_picture)
        });
        // Some only have a name that says so.
        let cover = cover.or_else(|| {
            files
                .values()
                .filter(is_picture)
                .find(|f| f.path.to_lowercase().contains("cover"))
        });
        self.about = About {
            title: line("dc:title"),
            authors,
            language: line("dc:language"),
            identifier: line("dc:identifier"),
            cover: cover.map(|f| f.path.clone()),
        };

        let spine = package.child("spine");
        let direction = spine.and_then(|s| s.get("page-progression-direction"));
        self.is_reversed = direction == Some("rtl");
        self.is_forward = direction == Some("ltr");
        for item in spine.into_iter().flat_map(|s| s.all("itemref")) {
            let file = item.value("idref").and_then(|id| files.get(id));
            // Those that aren't in the order of reading are notes and the like, which links lead to.
            let Some(file) = file
                .filter(|f| f.kind.contains("html") || f.kind.is_empty() || f.kind.contains("svg"))
            else {
                continue;
            };
            let name = self.names.get(&file.path.to_lowercase()).cloned();
            let size = name.and_then(|n| Some(self.archive.by_name(&n).ok()?.size()));
            if let Some(size) = size.filter(|_| self.pages.len() < MOST_PAGES) {
                self.pages.push((file.path.clone(), size.max(1)));
            }
        }

        // EPUB 3 has a page with the contents, and EPUB 2 its own format. Many books have both.
        let new = files
            .values()
            .find(|f| has(f, "nav"))
            .map(|f| f.path.clone());
        let old = spine
            .and_then(|s| s.value("toc"))
            .and_then(|id| files.get(id));
        let old = old.or_else(|| {
            files
                .values()
                .find(|f| f.kind == "application/x-dtbncx+xml")
        });
        let old = old.map(|f| f.path.clone());
        self.contents = new.map(|p| self.contents_of_page(&p)).unwrap_or_default();
        if self.contents.is_empty() {
            self.contents = old.map(|p| self.contents_of_ncx(&p)).unwrap_or_default();
        }
    }

    /// Which page file a path is
    pub fn page_of(&self, path: &str) -> Option<usize> {
        let found = self.pages.iter().position(|(p, _)| p == path);
        found.or_else(|| {
            self.pages
                .iter()
                .position(|(p, _)| p.eq_ignore_ascii_case(path))
        })
    }

    fn contents_of_page(&mut self, name: &str) -> Vec<Entry> {
        let Some(page) = self.xml(name) else {
            return Vec::new();
        };
        let mut navs = Vec::new();
        page.each(&mut |e| {
            if e.name == "nav" {
                navs.push(e);
            }
        });
        let is_contents = |e: &&&Element| {
            e.get("epub:type")
                .is_some_and(|t| t.split_whitespace().any(|t| t == "toc"))
        };
        let nav = navs.iter().find(is_contents).or(navs.first());
        let mut list = Vec::new();
        if let Some(top) = nav.and_then(|n| n.child("ol")) {
            self.add_list(top, name, 0, &mut list);
        }
        list
    }

    fn add_list(&self, list: &Element, base: &str, level: u8, out: &mut Vec<Entry>) {
        for item in list.all("li") {
            // One without an address is only a heading for what is in it.
            let label = item.child("a").or(item.child("span"));
            let to = label.and_then(|l| l.value("href"));
            let inner = item.child("ol");
            let first = || {
                inner
                    .and_then(|i| i.find("a"))
                    .and_then(|a| a.value("href"))
            };
            if let (Some(label), Some(to)) = (label, to.or_else(first)) {
                self.add(&label.text(), base, to, level, out);
            }
            if let Some(inner) = inner.filter(|_| level < DEEPEST) {
                self.add_list(inner, base, level + 1, out);
            }
        }
    }

    fn contents_of_ncx(&mut self, name: &str) -> Vec<Entry> {
        let Some(file) = self.xml(name) else {
            return Vec::new();
        };
        let mut list = Vec::new();
        if let Some(map) = file.find("navmap") {
            self.add_points(map, name, 0, &mut list);
        }
        list
    }

    fn add_points(&self, points: &Element, base: &str, level: u8, out: &mut Vec<Entry>) {
        for point in points.all("navpoint") {
            let label = point
                .child("navlabel")
                .map(Element::text)
                .unwrap_or_default();
            if let Some(to) = point.child("content").and_then(|c| c.value("src")) {
                self.add(&label, base, to, level, out);
            }
            if level < DEEPEST {
                self.add_points(point, base, level + 1, out);
            }
        }
    }

    fn add(&self, label: &str, base: &str, to: &str, level: u8, out: &mut Vec<Entry>) {
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        let page = self.page_of(&path(base, to));
        if let Some(page) = page.filter(|_| !label.is_empty() && out.len() < MOST_CONTENTS) {
            out.push(Entry {
                label,
                level,
                page,
                anchor: anchor(to),
            });
        }
    }

    /// What is in a page file. Links are `#page/anchor` with the number of the page, or addresses of websites.
    pub fn read_page(&mut self, page: usize) -> Vec<Block> {
        let Some((name, _)) = self.pages.get(page).cloned() else {
            return Vec::new();
        };
        let Some(data) = self.file(&name) else {
            return Vec::new();
        };
        let text = markup::text_of(&data, "");
        let root = markup::xml(&text);
        let mut sheet = Sheet::default();
        let mut linked = Vec::new();
        root.each(&mut |e| match e.name.as_str() {
            "link" if e.get("rel").is_some_and(|r| r.contains("stylesheet")) => {
                linked.extend(e.value("href").map(|to| path(&name, to)));
            }
            "style" => sheet.add(&e.text()),
            _ => {}
        });
        for path in linked.into_iter().take(20) {
            sheet.join(self.sheet(&path));
        }
        let link = |to: &str| {
            if let Some(scheme) = address::scheme(to) {
                return matches!(scheme.as_str(), "http" | "https").then(|| to.to_owned());
            }
            let page = self.page_of(&match to.starts_with('#') {
                true => name.clone(),
                false => path(&name, to),
            })?;
            Some(format!("#{page}/{}", anchor(to)))
        };
        let picture = |to: &str| address::scheme(to).is_none().then(|| path(&name, to));
        let places = Places {
            link: &link,
            picture: &picture,
        };
        let writing = content::writing(&root, &sheet);
        // Broken ones can be without a `body`, or be a drawing.
        let body = root.find("body").unwrap_or(&root);
        let blocks = content::read(body, &places, &sheet);
        self.writing = writing;
        blocks
    }

    /// How a book like this is usually written. That is about all of it, as titles and notes can be in another language, so we look
    /// at the longest files.
    pub fn usual_writing(&mut self) -> Option<Writing> {
        let mut longest: Vec<_> = (0..self.pages.len()).collect();
        longest.sort_by_key(|i| std::cmp::Reverse(self.pages[*i].1));
        let mut text = String::new();
        for page in longest.into_iter().take(3) {
            let blocks = self.read_page(page);
            // Not its start, which can be a preface
            let some = blocks.iter().skip(blocks.len() / 4).take(40);
            some.for_each(|b| text.push_str(&b.rich.text));
        }
        // Japanese is from right to left if it is vertical, so one that says otherwise isn't.
        let usual = Writing::usual_for(&text);
        usual.filter(|w| !(self.is_forward && *w == Writing::VerticalRl))
    }

    fn sheet(&mut self, path: &str) -> &Sheet {
        if !self.sheets.contains_key(path) {
            let data = self.file_up_to(path, LARGEST_SHEET).unwrap_or_default();
            let mut sheet = Sheet::default();
            sheet.add(&markup::text_of(&data, ""));
            self.sheets.insert(path.to_owned(), sheet);
        }
        &self.sheets[path]
    }
}

/// What a link of [`Book::read_page`] leads to in the book
pub fn place(link: &str) -> Option<(usize, &str)> {
    let (page, anchor) = link.strip_prefix('#')?.split_once('/')?;
    Some((page.parse().ok()?, anchor))
}

#[cfg(test)]
pub mod tests {
    use std::io::Write;

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;
    use crate::content::Kind;
    use crate::tests::Folder;

    pub const CONTAINER: &str = "<container xmlns='urn:oasis:names:tc:opendocument:xmlns:container'><rootfiles>\
        <rootfile full-path='OEBPS/book.opf'/></rootfiles></container>";

    const PACKAGE: &str = "<package xmlns='http://www.idpf.org/2007/opf' xmlns:dc='http://purl.org/dc/elements/1.1/'>\
        <metadata><dc:title>A &amp; B</dc:title><dc:creator>Ana</dc:creator><dc:creator>Ben</dc:creator><dc:language>en</dc:language>\
        <dc:identifier>isbn:1</dc:identifier><meta name='cover' content='c'/></metadata>\
        <manifest><item id='one' href='text/one.xhtml' media-type='application/xhtml+xml'/>\
        <item id='two' href='text/two%20b.xhtml' media-type='application/xhtml+xml'/><item id='c' href='c.png' media-type='image/png'/>\
        <item id='toc' href='toc.ncx' media-type='application/x-dtbncx+xml'/>\
        <item id='nav' href='nav.xhtml' media-type='application/xhtml+xml' properties='nav'/></manifest>\
        <spine toc='toc'><itemref idref='one'/><itemref idref='two'/><itemref idref='gone'/></spine></package>";

    const NAV: &str = "<html xmlns='http://www.w3.org/1999/xhtml' xmlns:epub='http://www.idpf.org/2007/ops'><body>\
        <nav epub:type='landmarks'><ol><li><a href='text/two%20b.xhtml'>x</a></li></ol></nav>\
        <nav epub:type='toc'><ol><li><a href='text/one.xhtml'>One</a><ol><li><a href='text/one.xhtml#s'>Part</a></li></ol></li>\
        <li><span>More</span><ol><li><a href='text/two%20b.xhtml'>Two</a></li></ol></li></ol></nav></body></html>";

    const NCX: &str = "<ncx xmlns='http://www.daisy.org/z3986/2005/ncx/'><navMap><navPoint><navLabel><text>Old One</text></navLabel>\
        <content src='text/one.xhtml'/></navPoint></navMap></ncx>";

    const ONE: &str = "<?xml version='1.0'?><html xmlns='http://www.w3.org/1999/xhtml'><head><title>x</title>\
        <link rel='stylesheet' href='../s.css'/><script>alert(1)</script></head><body><h1>One</h1>\
        <p class='i'>Hello <a href='two%20b.xhtml#n1'>there</a>, <a href='https://a.org/'>web</a> <a href='javascript:x'>y</a></p>\
        <p id='s'/><p><img src='../c.png' alt='C'/></p></body></html>";

    /// A small book with these files
    pub fn write(path: &Path, files: &[(&str, &str)]) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for (name, text) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    pub fn files() -> Vec<(&'static str, &'static str)> {
        vec![
            ("mimetype", "application/epub+zip"),
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/book.opf", PACKAGE),
            ("OEBPS/nav.xhtml", NAV),
            ("OEBPS/toc.ncx", NCX),
            ("OEBPS/s.css", ".i { font-style: italic }"),
            ("OEBPS/text/one.xhtml", ONE),
            (
                "OEBPS/text/Two b.xhtml",
                "<html><body><p id='n1'>The end is a sentence.</p></body></html>",
            ),
        ]
    }

    #[test]
    fn a_book() {
        let folder = Folder::new();
        let path = folder.file("a.epub");
        write(&path, &files());
        let mut book = Book::open(&path).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            (
                book.about.title.as_str(),
                book.about.authors.join("+").as_str()
            ),
            ("A & B", "Ana+Ben")
        );
        assert_eq!(
            (book.about.cover.as_deref(), book.pages.len()),
            (Some("OEBPS/c.png"), 2)
        );
        let entry = |label: &str, level, page, anchor: &str| Entry {
            label: label.into(),
            level,
            page,
            anchor: anchor.into(),
        };
        assert_eq!(
            book.contents,
            [
                entry("One", 0, 0, ""),
                entry("Part", 1, 0, "s"),
                entry("More", 0, 1, ""),
                entry("Two", 1, 1, "")
            ]
        );
        let blocks = book.read_page(0);
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[1].rich.text, "Hello there, web y");
        assert_eq!(blocks[1].rich.spans, [(0..18, content::ITALIC)]);
        assert_eq!(
            blocks[1].rich.links,
            [
                (6..11, "#1/n1".to_owned()),
                (13..16, "https://a.org/".to_owned())
            ]
        );
        assert_eq!(place("#1/n1"), Some((1, "n1")));
        assert!(matches!(&blocks[2].kind, Kind::Picture { key, .. } if key == "OEBPS/c.png"));
        assert_eq!(blocks[2].anchors, ["s"]);
        assert_eq!(book.read_page(1).len(), 1);
        assert_eq!(book.read_page(9).len(), 0);
    }

    #[test]
    fn older_contents() {
        let folder = Folder::new();
        let path = folder.file("a.epub");
        let mut files = files();
        files.retain(|(name, _)| !name.ends_with("nav.xhtml"));
        write(&path, &files);
        let book = Book::open(&path).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(book.contents.len(), 1);
        assert_eq!(book.contents[0].label, "Old One");
    }

    #[test]
    fn what_cannot_be_read() {
        let folder = Folder::new();
        let path = folder.file("a.epub");
        let open = |files: &[(&str, &str)]| {
            write(&path, files);
            Book::open(&path).err()
        };
        assert_eq!(open(&[("a.txt", "x")]), Some(Trouble::NotBook));
        let encrypted = |how: &str| {
            format!(
                "<encryption><enc:EncryptedData xmlns:enc='x'><enc:EncryptionMethod Algorithm='{how}'/></enc:EncryptedData></encryption>"
            )
        };
        let mut all = files();
        let list = encrypted("http://www.w3.org/2001/04/xmlenc#aes128-cbc");
        all.push(("META-INF/encryption.xml", &list));
        assert_eq!(open(&all), Some(Trouble::Protected));
        all.pop();
        let list = encrypted(FONTS[0]);
        all.push(("META-INF/encryption.xml", &list));
        assert_eq!(open(&all), None);
        std::fs::write(&path, "hello").unwrap();
        assert_eq!(Book::open(&path).err(), Some(Trouble::NotBook));
        assert_eq!(Book::open(&folder.file("gone")).err(), Some(Trouble::File));
    }
}
