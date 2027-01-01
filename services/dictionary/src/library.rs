//! Which dictionaries there are, and looking for words in all of them.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use byo_kit::dictionary::{Article, Entry};
use serde::Deserialize;

use crate::dictd::Dictd;
use crate::index::{Index, LONGEST, Place, key};
use crate::thesaurus::Thesaurus;
use crate::wordnet::WordNet;

/// What is in a file of a dictionary
pub trait Source: Send {
    fn index(&self) -> &Index;

    /// All about a word, or what it may be a form of
    fn lookup(&self, word: &str) -> io::Result<Vec<Entry>>;

    /// How a word from the index is really written, such as `Paris`
    fn title(&self, word: &str, place: Place) -> Option<String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    WordNet,
    /// The path is that of the index.
    Dictd,
    /// The path is that of the `.dat` file.
    Thesaurus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dictionary {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// The language of its words, such as `en`, and of what it says about them. They are empty if nobody knows.
    pub from: String,
    pub to: String,
    pub license: String,
    pub website: String,
    pub path: PathBuf,
    /// It is in the folder of the user, who can remove it.
    pub is_own: bool,
    /// In bytes, with everything that is next to it if it is one of the user
    pub size: u64,
}

/// `about.toml` next to a dictionary. Everything in it can be missing.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct About {
    name: String,
    from: String,
    to: String,
    license: String,
    website: String,
}

/// Languages with their codes of two and three letters
const LANGUAGES: [(&str, &str, &str); 40] = [
    ("af", "afr", "Afrikaans"),
    ("ar", "ara", "Arabic"),
    ("bg", "bul", "Bulgarian"),
    ("br", "bre", "Breton"),
    ("ca", "cat", "Catalan"),
    ("cs", "ces", "Czech"),
    ("cy", "cym", "Welsh"),
    ("da", "dan", "Danish"),
    ("de", "deu", "German"),
    ("el", "ell", "Greek"),
    ("en", "eng", "English"),
    ("eo", "epo", "Esperanto"),
    ("es", "spa", "Spanish"),
    ("et", "est", "Estonian"),
    ("fi", "fin", "Finnish"),
    ("fr", "fra", "French"),
    ("ga", "gle", "Irish"),
    ("hi", "hin", "Hindi"),
    ("hr", "hrv", "Croatian"),
    ("hu", "hun", "Hungarian"),
    ("id", "ind", "Indonesian"),
    ("is", "isl", "Icelandic"),
    ("it", "ita", "Italian"),
    ("ja", "jpn", "Japanese"),
    ("ku", "kur", "Kurdish"),
    ("la", "lat", "Latin"),
    ("lt", "lit", "Lithuanian"),
    ("nb", "nob", "Norwegian"),
    ("nl", "nld", "Dutch"),
    ("no", "nor", "Norwegian"),
    ("pl", "pol", "Polish"),
    ("pt", "por", "Portuguese"),
    ("ro", "ron", "Romanian"),
    ("ru", "rus", "Russian"),
    ("sk", "slk", "Slovak"),
    ("sl", "slv", "Slovenian"),
    ("sv", "swe", "Swedish"),
    ("tr", "tur", "Turkish"),
    ("uk", "ukr", "Ukrainian"),
    ("zh", "zho", "Chinese"),
];

/// The short code and the name of a language
fn language(code: &str) -> Option<(&'static str, &'static str)> {
    let mut all = LANGUAGES.iter();
    let found = all.find(|(short, long, _)| *short == code || *long == code)?;
    Some((found.0, found.2))
}

/// `eng-deu`, which can have something before it, such as `freedict-`: the languages from and to
fn pair(name: &str) -> Option<[(&'static str, &'static str); 2]> {
    let mut parts = name.rsplit('-');
    let (to, from) = (parts.next()?, parts.next()?);
    let is_long = from.len() == 3 && to.len() == 3;
    Some([language(from)?, language(to)?]).filter(|_| is_long)
}

/// Whether an ID can be the name of a folder of ours
pub fn is_id(id: &str) -> bool {
    let is_right = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    !id.is_empty() && id.len() <= 64 && id.chars().all(is_right)
}

/// What a dictionary is if nobody has written that down
fn guess(id: String, kind: Kind, path: PathBuf, is_own: bool) -> Dictionary {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let pair = pair(&name).filter(|_| kind == Kind::Dictd);
    // Such as `th_de_DE_v2`
    let own = name
        .strip_prefix("th_")
        .or_else(|| name.strip_prefix("thes_"));
    let own = own.and_then(|n| language(n.split('_').next()?));
    let (name, from, to) = match (kind, pair, own) {
        (Kind::WordNet, ..) => ("WordNet".to_owned(), "en", "en"),
        (_, Some([from, to]), _) => (format!("{} – {}", from.1, to.1), from.0, to.0),
        (Kind::Thesaurus, _, Some(own)) => (format!("{} Thesaurus", own.1), own.0, own.0),
        _ => (name.to_string(), "", ""),
    };
    Dictionary {
        id,
        name,
        kind,
        from: from.to_owned(),
        to: to.to_owned(),
        license: String::new(),
        website: String::new(),
        size: size(&path),
        path,
        is_own,
    }
}

fn size(path: &Path) -> u64 {
    let size = |path: &Path| path.metadata().map_or(0, |m| m.len());
    match path.extension().is_some_and(|e| e == "index") {
        true => {
            let text = ["dict", "dict.dz"].map(|e| size(&path.with_extension(e)));
            size(path) + text.iter().sum::<u64>()
        }
        false => size(path),
    }
}

/// The files in a folder, in order, without those that are hidden
fn entries(folder: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let is_hidden = |p: &Path| {
        let name = p.file_name().unwrap_or_default();
        name.as_encoded_bytes().starts_with(b".")
    };
    let mut all: Vec<_> = all.map(|e| e.path()).filter(|p| !is_hidden(p)).collect();
    all.sort();
    all
}

/// What a file is, if a dictionary starts with it
fn kind_of(path: &Path) -> Option<Kind> {
    let has = |ending| path.with_extension(ending).exists();
    match path.extension()?.to_str()? {
        "index" if has("dict") || has("dict.dz") => Some(Kind::Dictd),
        "dat" => Some(Kind::Thesaurus),
        "noun" if path.file_stem()? == "index" => Some(Kind::WordNet),
        _ => None,
    }
}

/// The dictionary in a folder of its own
fn own(folder: &Path) -> Option<Dictionary> {
    let id = folder.file_name()?.to_str().filter(|id| is_id(id))?;
    let files = entries(folder);
    let (path, kind) = files.iter().find_map(|p| Some((p.clone(), kind_of(p)?)))?;
    // WordNet is the whole folder.
    let path = match kind {
        Kind::WordNet => folder.to_owned(),
        _ => path,
    };
    let mut dictionary = guess(id.to_owned(), kind, path, true);
    let text = std::fs::read_to_string(folder.join("about.toml")).unwrap_or_default();
    let about: About = toml::from_str(&text).unwrap_or_else(|e| {
        tracing::warn!("about.toml of {id} makes no sense: {e}");
        About::default()
    });
    let fields = [
        (about.name, &mut dictionary.name),
        (about.from, &mut dictionary.from),
        (about.to, &mut dictionary.to),
        (about.license, &mut dictionary.license),
        (about.website, &mut dictionary.website),
    ];
    for (new, field) in fields {
        if !new.trim().is_empty() {
            *field = new.trim().to_owned();
        }
    }
    let sizes = files.iter().filter_map(|p| p.metadata().ok());
    dictionary.size = sizes.filter(|m| m.is_file()).map(|m| m.len()).sum();
    Some(dictionary)
}

/// Where dictionaries are
#[derive(Debug, Clone)]
pub struct Folders {
    /// One folder for each, which we have downloaded, or someone has put there
    pub own: PathBuf,
    /// The same for everyone, which came with the system
    pub shared: Vec<PathBuf>,
    /// Those with folders of the system in them, such as `/usr/share`
    pub system: Vec<PathBuf>,
}

impl Folders {
    pub fn new() -> Self {
        let var = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
        let own = byo_kit::folders::data();
        let all = var("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        // Homebrew isn't in there on a Mac.
        let all = all.split(':').chain(["/opt/homebrew/share"]);
        let mut system: Vec<PathBuf> = Vec::new();
        for path in all.map(PathBuf::from) {
            if path.is_absolute() && !system.contains(&path) {
                system.push(path);
            }
        }
        Self {
            own: own.join("byo/lexicon"),
            shared: byo_kit::component::list::shared_folders()
                .into_iter()
                .map(|f| f.join("lexicon"))
                .collect(),
            system,
        }
    }

    /// All that are there: those of the user first
    pub fn scan(&self) -> Vec<Dictionary> {
        let mut all: Vec<Dictionary> = entries(&self.own).iter().filter_map(|f| own(f)).collect();
        for dictionary in self
            .shared
            .iter()
            .flat_map(|f| entries(f))
            .filter_map(|f| own(&f))
        {
            if all.iter().all(|d| d.id != dictionary.id) {
                all.push(dictionary);
            }
        }
        let mut add = |kind: Kind, path: PathBuf| {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let id: String = name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect();
            let id = format!("system-{id}");
            if is_id(&id) && all.iter().all(|d| d.id != id) {
                all.push(guess(id, kind, path, false));
            }
        };
        for folder in &self.system {
            for path in entries(&folder.join("dictd")) {
                if kind_of(&path) == Some(Kind::Dictd) {
                    add(Kind::Dictd, path);
                }
            }
            for path in entries(&folder.join("mythes")) {
                if kind_of(&path) == Some(Kind::Thesaurus) {
                    add(Kind::Thesaurus, path);
                }
            }
            let net = folder.join("wordnet");
            if net.join("index.noun").exists() {
                add(Kind::WordNet, net);
            }
        }
        all
    }

    /// Delete one of the user. What it is a link to stays.
    pub fn remove(&self, id: &str) -> io::Result<()> {
        if !is_id(id) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let path = self.own.join(id);
        match path.symlink_metadata()?.is_symlink() {
            true => std::fs::remove_file(path),
            false => std::fs::remove_dir_all(path),
        }
    }
}

fn open(of: &Dictionary) -> io::Result<Box<dyn Source>> {
    Ok(match of.kind {
        Kind::WordNet => Box::new(WordNet::open(&of.path)?),
        Kind::Dictd => {
            let name = of.path.file_stem().unwrap_or_default().to_string_lossy();
            let is_freedict = pair(&name).is_some();
            Box::new(Dictd::open(&of.path, of.from == "en", is_freedict)?)
        }
        Kind::Thesaurus => Box::new(Thesaurus::open(&of.path)?),
    })
}

/// What someone wants to know
#[derive(Debug, Clone, PartialEq)]
pub enum Task {
    Define(String),
    /// Words that start with this, up to so many
    Words(String, usize),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Definition {
        articles: Vec<Article>,
        /// What could have been meant, if there is nothing about it
        near: Vec<String>,
    },
    Words(Vec<String>),
}

/// Dictionaries that were needed so far. Opening one can take a second.
#[derive(Default)]
pub struct Library {
    all: Vec<Dictionary>,
    /// It has nothing for those that can't be opened.
    open: HashMap<String, Option<Box<dyn Source>>>,
}

/// How many words are offered if there is nothing
const NEAR: usize = 8;

impl Library {
    /// The dictionaries that count, in this order
    pub fn set(&mut self, all: Vec<Dictionary>) {
        self.open.retain(|id, _| {
            let of = |all: &[Dictionary]| all.iter().find(|d| d.id == *id).cloned();
            of(&all).is_some_and(|new| of(&self.all) == Some(new))
        });
        self.all = all;
    }

    /// They take some memory, which isn't needed while nobody looks for words.
    pub fn close(&mut self) {
        self.open.clear();
    }

    pub fn is_open(&self) -> bool {
        !self.open.is_empty()
    }

    /// Do something with each of them, and return what comes out of it. What goes wrong is only logged.
    fn each<T>(&mut self, f: impl Fn(&Dictionary, &dyn Source) -> io::Result<T>) -> Vec<T> {
        let mut out = Vec::new();
        for dictionary in &self.all {
            let warn =
                |e: io::Error| tracing::warn!("can't read {}: {e}", dictionary.path.display());
            let source = self.open.entry(dictionary.id.clone());
            let source = source.or_insert_with(|| open(dictionary).map_err(warn).ok());
            if let Some(source) = source {
                out.extend(f(dictionary, &**source).map_err(warn));
            }
        }
        out
    }

    pub fn answer(&mut self, task: &Task) -> Answer {
        match task {
            Task::Define(text) => self.define(text),
            Task::Words(start, most) => Answer::Words(self.words(start, *most)),
        }
    }

    fn define(&mut self, text: &str) -> Answer {
        let none = Answer::Definition {
            articles: Vec::new(),
            near: Vec::new(),
        };
        if text.chars().count() > LONGEST {
            return none;
        }
        for word in ways(text) {
            let mut articles = self.each(|dictionary, source| {
                Ok(Article {
                    dictionary: dictionary.id.clone(),
                    name: dictionary.name.clone(),
                    entries: source.lookup(&word)?,
                })
            });
            articles.retain(|a| !a.entries.is_empty());
            if !articles.is_empty() {
                return Answer::Definition {
                    articles,
                    near: Vec::new(),
                };
            }
        }
        let Some(word) = ways(text).pop().map(|w| key(&w)) else {
            return none;
        };
        let near = self.each(|_, source| {
            let near = source.index().near(&word, NEAR).into_iter();
            let title = |(distance, key, place): (usize, &str, Place)| {
                let title = source.title(key, place);
                (distance, title.unwrap_or_else(|| key.to_owned()))
            };
            Ok(near.map(title).collect::<Vec<_>>())
        });
        let mut near: Vec<_> = near.into_iter().flatten().collect();
        near.sort_by_key(|(distance, _)| *distance);
        Answer::Definition {
            articles: Vec::new(),
            near: unique(near.into_iter().map(|(_, word)| word), NEAR),
        }
    }

    fn words(&mut self, start: &str, most: usize) -> Vec<String> {
        let start = key(start);
        if start.is_empty() || start.chars().count() > LONGEST {
            return Vec::new();
        }
        let all = self.each(|_, source| {
            let found = source.index().starting(&start, most).into_iter();
            let title = |(key, place): (&str, Place)| {
                let title = source.title(key, place);
                title.unwrap_or_else(|| key.to_owned())
            };
            Ok(found.map(title).collect::<Vec<_>>())
        });
        let mut all: Vec<_> = all.into_iter().flatten().collect();
        all.sort_by_cached_key(|word| key(word));
        unique(all.into_iter(), most)
    }
}

/// Only the first of each, whatever letters are large
fn unique(all: impl Iterator<Item = String>, most: usize) -> Vec<String> {
    let mut keys = std::collections::HashSet::new();
    all.filter(|word| keys.insert(key(word)))
        .take(most)
        .collect()
}

/// What to look for: the text without quotes and so on around it, as it is, and without remarks in brackets, as thesauri
/// have them
fn ways(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut without = String::new();
    let mut depth = 0_u32;
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            c if depth == 0 => without.push(c),
            _ => {}
        }
    }
    // As in “C++” and “C#”
    let around = |c: char| !c.is_alphanumeric() && !"+#".contains(c);
    for way in [
        text.trim_matches(around),
        text,
        without.trim_matches(around),
    ] {
        let way = way.split_whitespace().collect::<Vec<_>>().join(" ");
        if !way.is_empty() && !all.contains(&way) {
            all.push(way);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("byo-library-{name}-{}", std::process::id()))
    }

    fn words(answer: Answer) -> String {
        match answer {
            Answer::Words(words) => words.join("|"),
            Answer::Definition { articles, near } => {
                let articles = articles
                    .iter()
                    .map(|a| format!("{}:{}", a.name, a.entries[0].word));
                articles.chain(near).collect::<Vec<_>>().join("|")
            }
        }
    }

    #[test]
    fn all_kinds_of_them() {
        let folder = folder("kinds");
        let folders = Folders {
            own: folder.join("own"),
            shared: Vec::new(),
            system: vec![folder.join("usr")],
        };
        crate::wordnet::tests::write(&folders.own.join("english"));
        let about = "name = \"English\"\nlicense = \"CC BY 4.0\"\n";
        std::fs::write(folders.own.join("english/about.toml"), about).unwrap();
        // Someone still downloads it.
        crate::wordnet::tests::write(&folders.own.join(".new.x"));
        let entries = [
            ("dog", "dog /d/\nHund <masc>\n"),
            ("doggy", "Doggy\nHündchen\n"),
        ];
        let place = folder.join("usr/dictd");
        crate::dictd::tests::write(&place, "freedict-eng-deu", &entries, 40);
        let place = folder.join("usr/mythes");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(place.join("th_de_DE_v2.dat"), "UTF-8\nHund|1\n-|Köter\n").unwrap();

        let all = folders.scan();
        let shown: Vec<_> = all.iter().map(|d| (&*d.id, &*d.name, &*d.from)).collect();
        assert_eq!(
            shown,
            [
                ("english", "English", "en"),
                ("system-freedict-eng-deu", "English – German", "en"),
                ("system-th-de-DE-v2", "German Thesaurus", "de"),
            ]
        );
        assert_eq!(all[0].license, "CC BY 4.0");
        assert!(all.iter().all(|d| d.size > 0));
        assert!(all[0].is_own && !all[1].is_own);

        let mut library = Library::default();
        library.set(all.clone());
        let define = |library: &mut Library, text: &str| {
            words(library.answer(&Task::Define(text.to_owned())))
        };
        let both = "English:dog|English – German:dog";
        assert_eq!(define(&mut library, "dogs"), both);
        assert_eq!(define(&mut library, " “Dog”,"), both);
        assert_eq!(define(&mut library, "Hund (ugs.)"), "German Thesaurus:Hund");
        assert_eq!(define(&mut library, "Humd"), "Hund");
        assert_eq!(define(&mut library, ""), "");
        assert_eq!(define(&mut library, &"a".repeat(200)), "");
        let start = |library: &mut Library, text: &str, most| {
            words(library.answer(&Task::Words(text.to_owned(), most)))
        };
        assert_eq!(start(&mut library, "Do", 9), "dog|Doggy|doglike");
        assert_eq!(start(&mut library, "do", 2), "dog|Doggy");
        assert_eq!(start(&mut library, "p", 9), "Paris");
        assert_eq!(start(&mut library, "", 9), "");
        assert!(library.is_open());

        library.set(all[1..].to_vec());
        assert_eq!(define(&mut library, "dog"), "English – German:dog");
        library.close();
        assert!(!library.is_open());

        folders.remove("english").unwrap();
        assert!(folders.remove("system-freedict-eng-deu").is_err());
        assert!(folders.remove("../usr").is_err());
        assert_eq!(folders.scan().len(), 2);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_damaged_one_doesnt_matter() {
        let folder = folder("damaged");
        let own = folder.join("bad");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("a.dat"), "KOI8\n").unwrap();
        std::fs::write(own.join("about.toml"), "name = ").unwrap();
        let folders = Folders {
            own: folder.clone(),
            shared: Vec::new(),
            system: Vec::new(),
        };
        let all = folders.scan();
        assert_eq!((all.len(), &*all[0].name), (1, "a"));
        let mut library = Library::default();
        library.set(all);
        assert_eq!(words(library.answer(&Task::Define("dog".into()))), "");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn names() {
        assert_eq!(pair("eng-deu").map(|p| p[0].0), Some("en"));
        assert!(pair("freedict-eng-xyz").is_none());
        assert!(pair("en-de").is_none());
        assert!(is_id("deu-eng") && !is_id("..") && !is_id("a/b") && !is_id(""));
        assert_eq!(ways("a (b) c"), ["a (b) c", "a c"]);
        assert_eq!(ways("“dog”"), ["dog", "“dog”"]);
    }
}
