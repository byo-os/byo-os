//! Which words are wrong, by the dictionaries of Hunspell, which most systems have.

use std::cell::{Ref, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use spellbook::Dictionary;
use unicode_segmentation::UnicodeSegmentation;

/// How many corrections are offered
const MAX_SUGGESTIONS: usize = 5;

/// How many words are remembered
const MAX_KNOWN: usize = 100_000;

/// And how many lines, which is more than what a field has
const MAX_LINES: usize = 20_000;

struct Language {
    dictionary: Dictionary,
    /// Words in others aren't wrong, but in another language.
    scripts: Vec<u32>,
}

type Languages = Arc<OnceLock<Vec<Language>>>;

/// When something in each of the folders came or went, if they are there
type Times = Vec<Option<SystemTime>>;

/// It is empty until the dictionaries have been read.
#[derive(Default)]
pub struct Spelling {
    languages: RefCell<Languages>,
    /// Which words are right. Looking for one takes a while.
    known: RefCell<HashMap<String, bool>>,
    /// Where the wrong words are in lines, as long texts are looked at again for each key
    lines: RefCell<HashMap<String, Vec<Range<usize>>>>,
    /// What someone has added
    learned: RefCell<BTreeSet<String>>,
    /// The setting, once it is known
    wanted: RefCell<Option<String>>,
    /// What the folders were like when they were looked into
    times: RefCell<Times>,
}

/// Some number for the letters that belong together
fn script(c: char) -> u32 {
    match u32::from(c) {
        0..0x250 | 0x1e00..0x1f00 => 0,
        0x370..0x400 | 0x1f00..0x2000 => 1,
        0x400..0x530 => 2,
        other => 16 + (other >> 8),
    }
}

/// Where dictionaries are, the most important first
fn folders() -> Vec<PathBuf> {
    let all = crate::types::data_folders().into_iter().rev();
    // Ours are those that the settings have downloaded.
    let names = ["hunspell", "myspell/dicts", "myspell", "byo/dictionaries"];
    all.flat_map(|dir| names.map(|name| dir.join(name)))
        .collect()
}

fn times(folders: &[PathBuf]) -> Times {
    let time = |f: &PathBuf| f.metadata().and_then(|m| m.modified()).ok();
    folders.iter().map(time).collect()
}

/// Names of those that there are, such as `en_US`
fn installed(folders: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let mut all: Vec<(String, PathBuf)> = Vec::new();
    for entry in folders.iter().filter_map(|f| f.read_dir().ok()).flatten() {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let name = path.file_stem().and_then(|s| s.to_str());
        let Some(name) = name.filter(|_| path.extension().is_some_and(|e| e == "dic")) else {
            continue;
        };
        // Those for hyphens are called `hyph_en_US`, and look the same.
        let is_known = all.iter().any(|(n, _)| n == name);
        if !is_known && !name.starts_with("hyph") && path.with_extension("aff").exists() {
            all.push((name.to_owned(), path));
        }
    }
    all.sort();
    all
}

/// The languages that the system is in
fn system_languages() -> Vec<String> {
    let vars = ["LANGUAGE", "LC_ALL", "LC_CTYPE", "LANG"];
    let all = vars.iter().filter_map(|v| std::env::var(v).ok());
    let all = all.collect::<Vec<_>>().join(":");
    let name = |n: &str| n.split(['.', '@']).next().unwrap_or(n).to_owned();
    let mut all: Vec<String> = all.split(':').map(name).collect();
    all.retain(|n| !matches!(n.as_str(), "" | "C" | "POSIX"));
    if all.is_empty() {
        all.push("en_US".into());
    }
    all
}

/// The dictionaries for languages: those for exactly that country, or else for another one
fn choose(wanted: &[String], installed: &[(String, PathBuf)]) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for name in wanted {
        let name = name.replace('-', "_");
        let language = name.split('_').next().unwrap_or(&name);
        let exact = installed.iter().find(|(n, _)| *n == name);
        let close = || installed.iter().find(|(n, _)| n.starts_with(&name));
        let other = || {
            let is_same = |n: &str| n.split('_').next() == Some(language);
            installed.iter().find(|(n, _)| is_same(n))
        };
        if let Some((_, path)) = exact.or_else(close).or_else(other)
            && !paths.contains(path)
        {
            paths.push(path.clone());
        }
    }
    paths
}

/// Old ones aren't in UTF-8, but the `.aff` file says in what.
fn decode(aff: &[u8], dic: &[u8]) -> (String, String) {
    let name = aff
        .split(|b| *b == b'\n')
        .find_map(|line| line.trim_ascii().strip_prefix(b"SET "))
        .map(|name| String::from_utf8_lossy(name).trim().to_lowercase())
        .map(|name| name.replace("microsoft-cp", "windows-"));
    let encoding = name.and_then(|n| encoding_rs::Encoding::for_label(n.as_bytes()));
    let encoding = encoding.unwrap_or(encoding_rs::UTF_8);
    let text = |bytes| encoding.decode(bytes).0.into_owned();
    (text(aff), text(dic))
}

/// What is in the `.aff` and `.dic` files of a dictionary
fn texts(path: &PathBuf) -> Option<(String, String)> {
    let files =
        std::fs::read(path.with_extension("aff")).and_then(|a| Ok((a, std::fs::read(path)?)));
    match files {
        Ok((aff, dic)) => Some(decode(&aff, &dic)),
        Err(e) => {
            tracing::warn!("can't read {}: {e}", path.display());
            None
        }
    }
}

/// The same for the first of some languages that there is a dictionary for, such as `en_US`. This takes a while.
pub fn files_of(languages: &[String]) -> Option<(String, String)> {
    texts(choose(languages, &installed(&folders())).first()?)
}

fn read(path: &PathBuf) -> Option<Language> {
    let (aff, dic) = texts(path)?;
    let mut counts: HashMap<u32, usize> = HashMap::new();
    let mut total = 0;
    for c in dic.lines().skip(1).filter_map(|l| l.chars().next()) {
        *counts.entry(script(c)).or_default() += 1;
        total += 1;
    }
    counts.retain(|_, n| *n > total / 50);
    match Dictionary::new(&aff, &dic) {
        Ok(dictionary) => Some(Language {
            dictionary,
            scripts: counts.into_keys().collect(),
        }),
        Err(e) => {
            tracing::warn!("can't use {}: {e}", path.display());
            None
        }
    }
}

impl Spelling {
    /// `auto` is for the languages of the system, and `off` for none. Reading them takes a while, so
    /// that happens elsewhere.
    pub fn set_languages(&self, value: &str) {
        self.wanted.replace(Some(value.to_owned()));
        let folders = folders();
        self.times.replace(times(&folders));
        let languages = Languages::default();
        self.languages.replace(languages.clone());
        self.forget();
        let wanted = match value {
            "off" | "false" => return,
            "auto" | "true" | "" => system_languages(),
            _ => value.split_whitespace().map(str::to_owned).collect(),
        };
        std::thread::spawn(move || {
            let paths = choose(&wanted, &installed(&folders));
            if paths.is_empty() {
                tracing::info!("there is no dictionary for {}", wanted.join(", "));
            }
            languages.set(paths.iter().filter_map(read).collect()).ok();
        });
    }

    /// Read them again if one was installed or removed since then.
    pub fn look_again(&self) {
        let wanted = self.wanted.borrow().clone();
        let Some(wanted) = wanted.filter(|w| !matches!(w.as_str(), "off" | "false")) else {
            return;
        };
        if times(&folders()) != *self.times.borrow() {
            self.set_languages(&wanted);
        }
    }

    /// With a dictionary that isn't in a file, for tests
    pub fn with(aff: &str, dic: &str) -> Self {
        let spelling = Self::default();
        let language = Dictionary::new(aff, dic).ok().map(|dictionary| Language {
            dictionary,
            scripts: vec![0],
        });
        let languages = language.into_iter().collect();
        spelling.languages.borrow().set(languages).ok();
        spelling
    }

    /// With one in each line
    pub fn set_learned(&self, words: &str) {
        let words = words.lines().filter(|w| !w.is_empty());
        self.learned.replace(words.map(str::to_owned).collect());
        self.forget();
    }

    pub fn learn(&self, word: &str) {
        self.learned.borrow_mut().insert(word.to_owned());
        self.forget();
    }

    /// What is right can be something else now.
    fn forget(&self) {
        self.known.borrow_mut().clear();
        self.lines.borrow_mut().clear();
    }

    pub fn learned(&self) -> Ref<'_, BTreeSet<String>> {
        self.learned.borrow()
    }

    fn is_right(&self, languages: &[Language], word: &str) -> bool {
        if let Some(is_right) = self.known.borrow().get(word) {
            return *is_right;
        }
        let script = word.chars().next().map(script);
        let mut own = languages
            .iter()
            .filter(|l| script.is_some_and(|s| l.scripts.contains(&s)))
            .peekable();
        let learned = self.learned.borrow();
        let is_right = own.peek().is_none()
            || own.any(|l| l.dictionary.check(word))
            || learned.contains(word)
            || learned.contains(&word.to_lowercase());
        let mut known = self.known.borrow_mut();
        if known.len() >= MAX_KNOWN {
            known.clear();
        }
        known.insert(word.to_owned(), is_right);
        is_right
    }

    /// Where the wrong words are, in bytes
    pub fn wrong(&self, text: &str) -> Vec<Range<usize>> {
        let languages = self.languages.borrow();
        let Some(languages) = languages.get().filter(|l| !l.is_empty()) else {
            return Vec::new();
        };
        if let Some(known) = self.lines.borrow().get(text) {
            return known.clone();
        }
        let mut wrong = Vec::new();
        let mut at = 0;
        for part in text.split_inclusive(char::is_whitespace) {
            let start = at;
            at += part.len();
            if !is_prose(part) {
                continue;
            }
            for (i, word) in part.unicode_word_indices() {
                if can_check(word) && !self.is_right(languages, &word.replace('’', "'")) {
                    wrong.push(start + i..start + i + word.len());
                }
            }
        }
        let mut lines = self.lines.borrow_mut();
        if lines.len() >= MAX_LINES {
            lines.clear();
        }
        lines.insert(text.to_owned(), wrong.clone());
        wrong
    }

    /// What could be meant with a word
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let languages = self.languages.borrow();
        let mut all: Vec<String> = Vec::new();
        for language in languages.get().map_or(&[][..], |l| l) {
            let mut some = Vec::new();
            language
                .dictionary
                .suggest(&word.replace('’', "'"), &mut some);
            some.truncate(MAX_SUGGESTIONS);
            some.retain(|s| !all.contains(s));
            all.extend(some);
        }
        // Most likely, only that is missing.
        all.sort_by_key(|s| s.replace('\'', "") != word);
        all.truncate(MAX_SUGGESTIONS);
        all
    }
}

/// Whether what is between two spaces may have words, and isn't an address, a path or some code
fn is_prose(part: &str) -> bool {
    if part.contains('`') {
        return false;
    }
    let part = part.trim_matches(|c: char| !c.is_alphanumeric());
    let is_code = |c: char| c.is_ascii_digit() || "/\\@_#=<>{}[]()*+:;~|$%^&\"".contains(c);
    let mut chars = part.chars().peekable();
    let mut has_inner_dot = false;
    while let Some(c) = chars.next() {
        has_inner_dot |= c == '.' && chars.peek().is_some_and(|c| c.is_alphanumeric());
    }
    // Brackets and so on can also be around words, but then nothing is missed that matters.
    !has_inner_dot && !part.contains(is_code)
}

/// Names such as `USB` and `LibreOffice` aren't in dictionaries.
fn can_check(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(char::is_alphabetic)
        && chars.clone().next().is_some()
        && !chars.any(char::is_uppercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFF: &str = "SET UTF-8\nTRY esianrtolcdugmphbyfvkwz\n\nSFX S Y 1\nSFX S 0 s .\n";
    const DIC: &str = "5\nword/S\nthe\nare\ndon't\nwrong\n";

    fn wrong(spelling: &Spelling, text: &str) -> Vec<String> {
        let all = spelling.wrong(text).into_iter();
        all.map(|r| text[r].to_owned()).collect()
    }

    #[test]
    fn words() {
        let s = Spelling::with(AFF, DIC);
        assert_eq!(
            wrong(&s, "The wrds are wrong, dont don’t (wrod)."),
            ["wrds", "dont", "wrod"]
        );
        let others =
            "x USB LibreOffice a.txt /usr/shar foo_bar me@exampel.org v2x `sdf` 你好 слово";
        assert!(
            wrong(&s, others).iter().all(|w| w == "sdf"),
            "{:?}",
            wrong(&s, others)
        );
        assert_eq!(s.suggest("wrod")[0], "word");
        assert_eq!(s.suggest("dont")[0], "don't");
        s.learn("wrod");
        assert!(wrong(&s, "Wrod wrod").is_empty());
        s.set_learned("");
        assert_eq!(wrong(&s, "wrod"), ["wrod"]);
        // Without a dictionary, nothing is wrong.
        assert!(Spelling::default().wrong("wrod").is_empty());
    }

    #[test]
    fn new_ones_are_noticed() {
        let folder = std::env::temp_dir().join(format!("byo-spelling-{}", std::process::id()));
        let folders = [folder.join("byo/dictionaries")];
        let before = times(&folders);
        assert_eq!(before, [None]);
        std::fs::create_dir_all(&folders[0]).unwrap();
        assert_ne!(times(&folders), before);
        std::fs::remove_dir_all(folder).unwrap();
        // Without the setting, nobody wants any.
        let spelling = Spelling::default();
        spelling.look_again();
        assert!(spelling.languages.borrow().get().is_none());
    }

    #[test]
    fn dictionaries() {
        let all = ["de_AT_frami", "de_DE_frami", "en_GB", "en_US"];
        let all: Vec<_> = all.map(|n| (n.to_owned(), PathBuf::from(n))).into();
        let choose = |wanted: &str| {
            let wanted: Vec<_> = wanted.split(' ').map(str::to_owned).collect();
            let paths = choose(&wanted, &all).into_iter();
            paths
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(choose("en-US de_DE"), "en_US de_DE_frami");
        assert_eq!(choose("en_AU de en fr_FR"), "en_GB de_AT_frami");
        let (aff, dic) = decode(b"# x\r\nSET ISO8859-1\r\n", b"1\nsch\xf6n\n");
        assert!(aff.contains("SET") && dic.contains("schön"));
        assert!(decode(b"SET microsoft-cp1251", b"\xf1").1 == "с");
    }
}
