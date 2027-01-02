//! Free books from websites: how to search there, and how to get a book. This asks servers, and only on threads of `work.rs`, after
//! someone has agreed to that one (`free.rs`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use byo_feeds::markup;
use byo_kit::uri::encode_part;
use byo_kit::web::{Fetch, Hosts, Reply, Request, Trouble};
use byo_kit::{files, tr};
use serde::Deserialize;

use crate::{AGENT, library};

const MOST_HITS: usize = 50;
/// Scanned books have a picture for each page.
const LARGEST: u64 = 200 << 20;

/// Where books are from. All of them only have what is free, or at least in the USA.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Gutenberg,
    Wikisource,
    /// Books that libraries have scanned
    Archive,
}

/// A book that one can get
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub source: Source,
    /// What it is called there
    pub id: String,
    pub title: String,
    pub author: String,
}

/// Some that many people read, all from Project Gutenberg: the number, title, author and language of each. Nobody is asked to show
/// them.
// Not translated, as these are names
pub const POPULAR: [(&str, &str, &str, &str); 24] = [
    ("1342", "Pride and Prejudice", "Jane Austen", "en"),
    ("84", "Frankenstein", "Mary Shelley", "en"),
    (
        "11",
        "Alice’s Adventures in Wonderland",
        "Lewis Carroll",
        "en",
    ),
    (
        "1661",
        "The Adventures of Sherlock Holmes",
        "Arthur Conan Doyle",
        "en",
    ),
    ("345", "Dracula", "Bram Stoker", "en"),
    ("2701", "Moby Dick", "Herman Melville", "en"),
    ("174", "The Picture of Dorian Gray", "Oscar Wilde", "en"),
    ("35", "The Time Machine", "H. G. Wells", "en"),
    ("1184", "The Count of Monte Cristo", "Alexandre Dumas", "en"),
    ("120", "Treasure Island", "Robert Louis Stevenson", "en"),
    ("1260", "Jane Eyre", "Charlotte Brontë", "en"),
    ("2554", "Crime and Punishment", "Fyodor Dostoyevsky", "en"),
    (
        "2591",
        "Grimms’ Fairy Tales",
        "Jacob Grimm, Wilhelm Grimm",
        "en",
    ),
    ("2680", "Meditations", "Marcus Aurelius", "en"),
    ("2009", "On the Origin of Species", "Charles Darwin", "en"),
    ("30155", "Relativity", "Albert Einstein", "en"),
    ("2000", "Don Quijote", "Miguel de Cervantes", "es"),
    ("13951", "Les Trois Mousquetaires", "Alexandre Dumas", "fr"),
    ("17489", "Les Misérables I", "Victor Hugo", "fr"),
    ("22367", "Die Verwandlung", "Franz Kafka", "de"),
    ("1012", "La Divina Commedia", "Dante Alighieri", "it"),
    ("55752", "Dom Casmurro", "Machado de Assis", "pt"),
    ("1982", "羅生門", "芥川龍之介", "ja"),
    ("24264", "紅樓夢", "曹雪芹", "zh"),
];

/// Those in the language of the person are first.
pub fn popular(language: &str) -> Vec<Hit> {
    let own = language.split('-').next().unwrap_or_default();
    let mut all = POPULAR.to_vec();
    all.sort_by_key(|(.., language)| *language != own);
    let hit = |(id, title, author, _): (&str, &str, &str, &str)| Hit {
        source: Source::Gutenberg,
        id: id.to_owned(),
        title: title.to_owned(),
        author: author.to_owned(),
    };
    all.into_iter().map(hit).collect()
}

/// Websites that are only opened in the browser. Standard Ebooks wants to be sure that there is a person.
// Not translated, as these are names
pub const WEBSITES: [(&str, &str); 2] = [
    ("Standard Ebooks", "https://standardebooks.org/ebooks"),
    ("青空文庫 (Aozora Bunko)", "https://www.aozora.gr.jp/"),
];

/// Why there is no book, or none was found
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Status(u16),
    Slow,
    Offline,
    TooLarge,
    /// It isn't there, or not as an EPUB file.
    Missing,
    /// What came can't be read.
    Broken,
    /// The disk doesn't take it.
    Disk,
}

impl Problem {
    pub fn text(&self, source: Source) -> String {
        let name = source.name();
        match self {
            Self::Status(429) => tr!("{name} received too many requests. Try again later.", name),
            Self::Missing => tr!("{name} doesn’t have this book as an EPUB file.", name),
            Self::Status(number) => tr!("{name} couldn’t answer (error {number}).", name, number),
            Self::Slow => tr!("{name} took too long to answer.", name),
            Self::Offline => tr!("{name} couldn’t be reached.", name),
            Self::TooLarge => tr!("The book is too large.").to_owned(),
            Self::Broken => tr!("The answer of {name} couldn’t be read.", name),
            Self::Disk => tr!("The book couldn’t be saved to the disk.").to_owned(),
        }
    }
}

impl Source {
    pub const ALL: [Self; 3] = [Self::Gutenberg, Self::Wikisource, Self::Archive];

    /// For the program
    pub fn id(self) -> &'static str {
        match self {
            Self::Gutenberg => "gutenberg",
            Self::Wikisource => "wikisource",
            Self::Archive => "archive",
        }
    }

    pub fn named(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }

    // Not translated, as these are names
    pub fn name(self) -> &'static str {
        match self {
            Self::Gutenberg => "Project Gutenberg",
            Self::Wikisource => "Wikisource",
            Self::Archive => "Internet Archive",
        }
    }

    /// The servers, as people agree to them
    pub fn hosts(self) -> &'static str {
        match self {
            Self::Gutenberg => "www.gutenberg.org",
            Self::Wikisource => "wikisource.org, ws-export.wmcloud.org",
            Self::Archive => "archive.org",
        }
    }

    /// The setting that says whether it may be asked
    pub fn setting(self) -> &'static str {
        match self {
            Self::Gutenberg => "gutenberg-allowed",
            Self::Wikisource => "wikisource-allowed",
            Self::Archive => "archive-allowed",
        }
    }

    /// Find books. `language` is that of the person, as each language has its own Wikisource.
    pub fn search(self, web: &dyn Fetch, text: &str, language: &str) -> Result<Vec<Hit>, Problem> {
        let mut hits = match self {
            Self::Gutenberg => gutenberg(web, text),
            Self::Wikisource => wikisource(web, text, language),
            Self::Archive => archive(web, text),
        }?;
        hits.retain(|h| !h.title.is_empty());
        hits.truncate(MOST_HITS);
        Ok(hits)
    }
}

/// It stays with the servers that people have agreed to.
fn ask(web: &dyn Fetch, url: String, hosts: Hosts) -> Result<Reply, Problem> {
    let request = Request {
        hosts,
        moves: 4,
        largest: LARGEST,
        time: Duration::from_secs(300),
        ..Request::new(url, AGENT)
    };
    match web.get(&request) {
        Ok(reply) if reply.status == 200 => Ok(reply),
        Ok(reply) => Err(Problem::Status(reply.status)),
        Err(Trouble::Slow) => Err(Problem::Slow),
        Err(Trouble::TooLarge) => Err(Problem::TooLarge),
        Err(_) => Err(Problem::Offline),
    }
}

fn read<'a, T: Deserialize<'a>>(reply: &'a Reply) -> Result<T, Problem> {
    serde_json::from_slice(&reply.body).map_err(|_| Problem::Broken)
}

// -- Project Gutenberg ----------------------------------------------------------------

fn gutenberg(web: &dyn Fetch, text: &str) -> Result<Vec<Hit>, Problem> {
    let text = encode_part(text);
    let url = format!("https://www.gutenberg.org/ebooks/search.opds/?query={text}");
    let reply = ask(web, url, Hosts::Same)?;
    let root = markup::xml(&markup::text_of(&reply.body, ""));
    let feed = root.find("atom:feed").ok_or(Problem::Broken)?;
    let hits = feed.all("atom:entry").filter_map(|entry| {
        let text = |name: &str| {
            entry
                .child(&format!("atom:{name}"))
                .map_or(String::new(), |e| markup::line(&e.text()))
        };
        // Others are lists, such as of subjects.
        let id = text("id");
        let id = id.strip_suffix(".opds")?.rsplit('/').next()?;
        id.bytes().all(|b| b.is_ascii_digit()).then(|| Hit {
            source: Source::Gutenberg,
            id: id.to_owned(),
            title: text("title"),
            author: text("content"),
        })
    });
    Ok(hits.collect())
}

// -- Wikisource -------------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(default)]
struct Wiki {
    query: Found,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Found {
    search: Vec<Page>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Page {
    title: String,
}

/// Those to ask: that of the language of the person, unless the text is in Japanese or Chinese. Without kana, it can be either.
fn wikis_of(text: &str, language: &str) -> Vec<String> {
    let own = language.split('-').next().unwrap_or_default();
    let is_code = (2..=3).contains(&own.len()) && own.bytes().all(|b| b.is_ascii_lowercase());
    let has_kana = text.contains(|c| matches!(c, '\u{3041}'..='\u{30ff}'));
    let has_han = text.contains(|c| matches!(c, '\u{3400}'..='\u{9fff}'));
    let wikis = match own {
        _ if has_kana => vec!["ja"],
        "ja" | "zh" | "ko" => vec![own],
        _ if has_han => vec!["ja", "zh"],
        _ if is_code => vec![own],
        _ => vec!["en"],
    };
    wikis.into_iter().map(str::to_owned).collect()
}

fn wikisource(web: &dyn Fetch, text: &str, language: &str) -> Result<Vec<Hit>, Problem> {
    let mut hits = Vec::new();
    let mut problem = None;
    for wiki in wikis_of(text, language) {
        let url = format!(
            "https://{wiki}.wikisource.org/w/api.php?action=query&format=json&list=search&srnamespace=0&srlimit={MOST_HITS}\
             &srsearch={}",
            encode_part(text)
        );
        let found = ask(web, url, Hosts::Same).and_then(|reply| read::<Wiki>(&reply));
        let found = match found {
            Ok(found) => found,
            Err(e) => {
                problem = Some(e);
                continue;
            }
        };
        let pages = found.query.search.into_iter();
        // `Book/Chapter` is a part of one.
        let pages = pages.filter(|p| !p.title.contains('/'));
        hits.extend(pages.map(|page| Hit {
            source: Source::Wikisource,
            id: format!("{wiki}:{}", page.title),
            title: markup::line(&page.title),
            author: String::new(),
        }));
    }
    // What one of them has is better than nothing.
    match problem {
        Some(problem) if hits.is_empty() => Err(problem),
        _ => Ok(hits),
    }
}

// -- Internet Archive -------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(default)]
struct Items {
    response: Docs,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Docs {
    docs: Vec<Item>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Item {
    identifier: String,
    title: Names,
    creator: Names,
}

/// It is a list if there are several.
#[derive(Deserialize)]
#[serde(untagged)]
enum Names {
    One(String),
    Several(Vec<String>),
}

impl Default for Names {
    fn default() -> Self {
        Self::Several(Vec::new())
    }
}

impl Names {
    fn first(self) -> String {
        match self {
            Self::One(name) => name,
            Self::Several(all) => all.into_iter().next().unwrap_or_default(),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Files {
    result: Vec<File>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct File {
    name: String,
    format: String,
}

/// “Carroll, Lewis, 1832-1898” the other way around
fn person(name: &str) -> String {
    let mut parts = name.split(',').map(str::trim);
    let (last, first) = (parts.next().unwrap_or_default(), parts.next());
    let first = first.filter(|f| !f.contains(|c: char| c.is_ascii_digit()));
    first.map_or_else(|| last.to_owned(), |first| format!("{first} {last}"))
}

/// Only books that libraries have scanned, and that are old enough to be free in the USA. Anyone can put other things there, whether
/// they may or not.
fn archive(web: &dyn Fetch, text: &str) -> Result<Vec<Hit>, Problem> {
    // These mean something in a search.
    let is_word = |c: char| c.is_alphanumeric() || c == '\'' || !c.is_ascii();
    let words = text.replace(|c| !is_word(c), " ").to_lowercase();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let query = format!(
        "(title:({words}) OR creator:({words})) AND mediatype:texts AND format:EPUB \
         AND collection:(americana OR toronto OR europeanlibraries) AND -collection:(inlibrary OR printdisabled) \
         AND date:[1400-01-01 TO 1930-12-31]"
    );
    let url = format!(
        "https://archive.org/advancedsearch.php?q={}&fl%5B%5D=identifier&fl%5B%5D=title&fl%5B%5D=creator\
         &sort%5B%5D=downloads+desc&rows={MOST_HITS}&output=json",
        encode_part(&query)
    );
    let reply = ask(web, url, Hosts::Within("archive.org"))?;
    let found: Items = read(&reply)?;
    let hit = |item: Item| Hit {
        source: Source::Archive,
        id: item.identifier,
        title: markup::line(&item.title.first()),
        author: person(&markup::line(&item.creator.first())),
    };
    Ok(found.response.docs.into_iter().map(hit).collect())
}

// -- Getting one ------------------------------------------------------------------------

impl Hit {
    fn fetch(&self, web: &dyn Fetch) -> Result<Vec<u8>, Problem> {
        let reply = match self.source {
            Source::Gutenberg => {
                let url = format!("https://www.gutenberg.org/ebooks/{}.epub3.images", self.id);
                match ask(web, url, Hosts::Same) {
                    // Some are only there in the older format.
                    Err(Problem::Status(404)) => {
                        let url =
                            format!("https://www.gutenberg.org/ebooks/{}.epub.noimages", self.id);
                        ask(web, url, Hosts::Same)?
                    }
                    reply => reply?,
                }
            }
            Source::Wikisource => {
                let (wiki, page) = self.id.split_once(':').ok_or(Problem::Broken)?;
                let page = encode_part(page);
                let url =
                    format!("https://ws-export.wmcloud.org/?format=epub-3&lang={wiki}&page={page}");
                ask(web, url, Hosts::Same)?
            }
            Source::Archive => {
                let id = encode_part(&self.id);
                let hosts = || Hosts::Within("archive.org");
                let url = format!("https://archive.org/metadata/{id}/files");
                let reply = ask(web, url, hosts())?;
                let files: Files = read(&reply)?;
                let file = files.result.into_iter().find(|f| f.format == "EPUB");
                let name = encode_part(&file.ok_or(Problem::Missing)?.name);
                ask(
                    web,
                    format!("https://archive.org/download/{id}/{name}"),
                    hosts(),
                )?
            }
        };
        // An error can be a page, too.
        let is_zip = reply.body.starts_with(b"PK");
        is_zip.then_some(reply.body).ok_or(Problem::Broken)
    }

    /// Get it, and put it into the folder for books. Returns where it is.
    pub fn download(&self, web: &dyn Fetch, folder: &Path) -> Result<PathBuf, Problem> {
        let data = self.fetch(web).map_err(|problem| match problem {
            Problem::Status(404) => Problem::Missing,
            other => other,
        })?;
        let title = byo_kit::page::cut(&byo_kit::out::clean(&self.title, 100), 80);
        let name = files::allowed(title.trim_start_matches('.').trim());
        let name = if name.is_empty() {
            self.source.id()
        } else {
            &name
        };
        let save = || {
            // Hidden until it is complete, as whoever looks into the folder takes any book there
            let part = folder.join(format!(".{}.part", byo_kit::random::id()));
            fs::create_dir_all(&part)?;
            let file = part.join(format!("{name}.epub"));
            let added = fs::write(&file, &data).and_then(|()| library::add_new(&file, folder));
            let _ = fs::remove_dir_all(&part);
            added
        };
        save().map_err(|e| {
            tracing::error!("can't save a book: {e}");
            Problem::Disk
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::tests::Folder;

    /// Has an answer for each part of an address, and keeps what it was asked.
    struct Server(Vec<(&'static str, &'static str)>, RefCell<Vec<String>>);

    impl Fetch for Server {
        fn get(&self, request: &Request) -> Result<Reply, Trouble> {
            self.1.borrow_mut().push(request.url.clone());
            let found = self.0.iter().find(|(part, _)| request.url.contains(part));
            let (status, body) = found.map_or((404, ""), |(_, body)| (200, *body));
            Ok(Reply::of(status, &[], body.as_bytes()))
        }
    }

    fn server(answers: &[(&'static str, &'static str)]) -> Server {
        Server(answers.to_vec(), RefCell::default())
    }

    #[test]
    fn searching_project_gutenberg() {
        let web = server(&[(
            "search.opds",
            "<?xml version='1.0'?><feed xmlns='http://www.w3.org/2005/Atom'>\
             <entry><id>https://www.gutenberg.org/ebooks/subjects/search.opds/?query=a</id><title>Subjects</title></entry>\
             <entry><id>https://www.gutenberg.org/ebooks/11.opds</id><title>Alice</title>\
             <content type='text'>Lewis Carroll</content></entry></feed>",
        )]);
        let hits = Source::Gutenberg.search(&web, "a & b", "en").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!((&*hits[0].id, &*hits[0].author), ("11", "Lewis Carroll"));
        assert!(web.1.borrow()[0].ends_with("?query=a%20%26%20b"));
        let nobody = server(&[]);
        let result = Source::Gutenberg.search(&nobody, "a", "en");
        assert_eq!(result, Err(Problem::Status(404)));
    }

    #[test]
    fn searching_wikisource() {
        let web = server(&[(
            "ja.wikisource.org",
            r#"{"query":{"search":[{"title":"羅生門"},{"title":"源氏物語/桐壺"}]}}"#,
        )]);
        let hits = Source::Wikisource
            .search(&web, "らしょうもん", "de")
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "ja:羅生門");
        // The Chinese one doesn't answer.
        assert_eq!(
            Source::Wikisource
                .search(&web, "羅生門", "de")
                .unwrap()
                .len(),
            1
        );
        assert_eq!(wikis_of("Goethe", "de-AT"), ["de"]);
        assert_eq!(wikis_of("羅生門", "pt-BR"), ["ja", "zh"]);
        assert_eq!(wikis_of("羅生門", "zh-Hans"), ["zh"]);
        assert_eq!(wikis_of("x", "../x"), ["en"]);
    }

    #[test]
    fn searching_the_internet_archive() {
        let web = server(&[(
            "advancedsearch",
            r#"{"response":{"docs":[{"identifier":"alice00carr","title":"Alice","creator":["Carroll, Lewis, 1832-1898","X"]},
            {"identifier":"b","title":["B"],"creator":"Plato, 428 BC"}]}}"#,
        )]);
        let hits = Source::Archive.search(&web, "alice) OR (x:", "en").unwrap();
        assert_eq!(hits[0].author, "Lewis Carroll");
        assert_eq!((&*hits[1].title, &*hits[1].author), ("B", "Plato"));
        // Nobody can write another search with it.
        assert!(web.1.borrow()[0].contains("title%3A%28alice%20or%20x%29"));
        assert_eq!(Source::Archive.search(&web, " ( ", "en"), Ok(Vec::new()));
    }

    #[test]
    fn getting_a_book() {
        let folder = Folder::new();
        let web = server(&[
            (
                "metadata/a/files",
                r#"{"result":[{"name":"a b.epub","format":"EPUB"}]}"#,
            ),
            ("download/a/a%20b.epub", "PK!"),
            ("ebooks/12.", "<html>"),
        ]);
        let hit = |source, id: &str| Hit {
            source,
            id: id.into(),
            title: "../A / B".into(),
            author: String::new(),
        };
        let books = folder.file("books");
        let path = hit(Source::Archive, "a").download(&web, &books).unwrap();
        assert_eq!(path.parent(), Some(&*books));
        assert_eq!(fs::read(&path).unwrap(), b"PK!");
        // Nothing else is left there, and it isn't there twice.
        assert_eq!(hit(Source::Archive, "a").download(&web, &books), Ok(path));
        assert_eq!(fs::read_dir(&books).unwrap().count(), 1);
        let page = hit(Source::Gutenberg, "12").download(&web, &books);
        assert_eq!(page, Err(Problem::Broken));
    }

    #[test]
    fn popular_books() {
        assert_eq!(popular("ja")[0].title, "羅生門");
        assert_eq!(popular("pt-BR")[0].id, "55752");
        assert_eq!(popular("ko")[0].id, "1342");
    }
}
