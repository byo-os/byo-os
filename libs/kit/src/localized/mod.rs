//! What apps say, in the language of whoever reads it.
//!
//! ```ignore
//! use byo_kit::{tr, trc, trn};
//! tr!("Save");
//! tr!("Delete “{name}”?", name);                  // or name = file.name()
//! trn!("{count} note", "{count} notes", number);   // the right form for the number
//! trc!("verb", "Open");                            // if the same word can mean several things
//! ```
//!
//! Without arguments, these are `&'static str`, as translations stay in memory. Otherwise, they are a `String`. The translations are in `assets/locale/<language>/<crate>.po`, which `byo-strings` keeps up to date with
//! the source. Words in `common.po` don't have to be in others. See `LOCALIZATION.md`.
//!
//! A table with words as constants has [`tr_later!`](crate::tr_later) around each, which does nothing but to have them found, and
//! [`tr_now!`](crate::tr_now) where they are shown.

mod cldr;
pub mod dates;
pub mod message;
mod mongolian;
pub mod names;
pub mod numbers;
pub mod plural;
pub mod po;
mod pseudo;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, RwLock};

use crate::alphabet::Alphabet;
use crate::formats;
use crate::language::{is_rtl, main_part, with_instead};
use crate::mirror::Writing;
use message::{Filling, fill};
use numbers::Numbers;
use po::Po;

pub use pseudo::{ACCENTS, MIRRORED};

/// The name of the catalog with words that all programs use
pub const COMMON: &str = "common";

/// The largest file that is read, in bytes
const LARGEST: u64 = 16 << 20;

/// What there is for one language. The files are only read when something in them is needed.
#[derive(PartialEq)]
struct Language {
    /// As people want it, such as `pt-BR`
    code: String,
    /// The folder with the files, unless it is the language of the source
    folder: Option<PathBuf>,
    /// Where texts that it doesn't have come from, in this order, before those in the source
    others: Vec<(String, PathBuf)>,
}

/// A translation, and the language that it is in
struct Found<'a> {
    text: &'static str,
    code: &'a str,
}

/// All files that were read, which are never forgotten, so that texts can be used like those in the source. There are only as many
/// as someone has chosen languages.
static READ: LazyLock<RwLock<HashMap<PathBuf, Option<&'static Po>>>> =
    LazyLock::new(RwLock::default);

fn read_once(path: PathBuf) -> Option<&'static Po> {
    if let Some(known) = READ.read().ok()?.get(&path) {
        return *known;
    }
    let po = read(&path);
    let mut all = READ.write().ok()?;
    // Another thread may have been faster.
    *all.entry(path)
        .or_insert_with(|| po.map(|po| &*Box::leak(Box::new(po))))
}

/// The same for texts that aren't in a file as they are shown
fn keep(text: String) -> &'static str {
    static KEPT: LazyLock<RwLock<HashSet<&'static str>>> = LazyLock::new(RwLock::default);
    if let Ok(all) = KEPT.read()
        && let Some(known) = all.get(&*text)
    {
        return known;
    }
    let text: &'static str = Box::leak(text.into_boxed_str());
    if let Ok(mut all) = KEPT.write() {
        all.insert(text);
    }
    text
}

/// The one that is used
static CURRENT: LazyLock<RwLock<Arc<Language>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Language::source("en"))));

thread_local! {
    static HERE: RefCell<Option<Arc<Language>>> = const { RefCell::new(None) };
}

/// Where our translations are
pub fn folder() -> PathBuf {
    let set = std::env::var_os("BYO_ASSETS").map(PathBuf::from);
    let assets = set.filter(|a| a.is_absolute()).unwrap_or_else(|| {
        // When it runs from the folder with the sources
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets").into()
    });
    assets.join("locale")
}

/// The languages that there are translations for, such as `pt-BR`, in the order of their codes
pub fn languages() -> Vec<String> {
    in_folder(&folder())
}

fn in_folder(folder: &Path) -> Vec<String> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let has_common = |f: &std::fs::DirEntry| f.path().join("common.po").is_file();
    let names = all
        .filter(has_common)
        .filter_map(|f| f.file_name().into_string().ok());
    let mut all: Vec<String> = names.collect();
    all.sort();
    all
}

/// The best of these for someone who wants `wanted`: the same, one that is less specific, or else another kind of the
/// same language
pub fn closest<'a>(wanted: &str, all: impl Iterator<Item = &'a str> + Clone) -> Option<&'a str> {
    let find = |code: &str| all.clone().find(|l| l.eq_ignore_ascii_case(code));
    if let Some(found) = find(wanted) {
        return Some(found);
    }
    // Who reads one of both doesn't read the other. Nobody has these scripts mixed by accident.
    let is_down = crate::language::is_vertical(wanted);
    let all = all
        .clone()
        .filter(move |l| crate::language::is_vertical(l) == is_down);
    let find = |code: &str| all.clone().find(|l| l.eq_ignore_ascii_case(code));
    let main = main_part(wanted);
    let has = |parts: &[&str]| {
        let mut all = wanted.split('-').skip(1);
        all.any(|p| parts.iter().any(|o| o.eq_ignore_ascii_case(p)))
    };
    // Kinds of a language that are for several countries
    let similar = match &*main {
        "zh" if has(&["Hant"]) || (has(&["TW", "HK", "MO"]) && !has(&["Hans"])) => "zh-Hant",
        "zh" => "zh-Hans",
        "es" if wanted.contains('-') && !has(&["ES", "GQ"]) => "es-419",
        "en" if has(&["AU", "NZ", "IE", "ZA", "IN", "SG", "HK", "MT"]) => "en-GB",
        "pt" if has(&["AO", "MZ", "CV", "GW", "ST", "TL", "MO", "CH", "LU"]) => "pt-PT",
        "pt" => "pt-BR",
        _ => "",
    };
    if let Some(found) = find(similar) {
        return Some(found);
    }
    let mut part = wanted;
    while let Some((start, _)) = part.rsplit_once('-') {
        if let Some(found) = find(start) {
            return Some(found);
        }
        part = start;
    }
    // Someone who reads American English doesn't want British English instead of that.
    if main == "en" {
        return None;
    }
    all.clone().find(|l| main_part(l) == main)
}

/// A file with translations, if it is one that can be read
pub fn read(path: &Path) -> Option<Po> {
    let size = path.metadata().ok().filter(|m| m.is_file())?.len();
    if size > LARGEST {
        tracing::warn!("{} is too large", path.display());
        return None;
    }
    let text = std::fs::read(path).ok()?;
    Some(Po::read(&String::from_utf8_lossy(&text)))
}

/// Words that are the same in all programs, such as “Cancel”, for programs that bring their own translations
pub fn common(language: &str) -> Option<&'static Po> {
    let folder = folder();
    let all = in_folder(&folder);
    let found = closest(language, all.iter().map(String::as_str))?;
    read_once(folder.join(found).join("common.po"))
}

impl Language {
    fn source(code: &str) -> Self {
        Self {
            code: code.to_owned(),
            folder: None,
            others: Vec::new(),
        }
    }

    /// The first of these that there is something for. What it doesn't have comes from the next ones, until one is the language
    /// of the source.
    fn choose(wanted: &[String], folder: &Path) -> Self {
        let all = in_folder(folder);
        let wanted = with_instead(wanted.to_vec(), "");
        for (i, code) in wanted.iter().enumerate() {
            if [ACCENTS, MIRRORED].contains(&&**code) {
                return Self::source(code);
            }
            let find = |code: &str| closest(code, all.iter().map(String::as_str));
            if let Some(found) = find(code) {
                let next = wanted[i + 1..].iter();
                let next = next.take_while(|l| main_part(l) != "en");
                let others = next.filter_map(|l| Some((l.clone(), folder.join(find(l)?))));
                return Self {
                    code: code.clone(),
                    folder: Some(folder.join(found)),
                    others: others.collect(),
                };
            }
            if main_part(code) == "en" {
                return Self::source(code);
            }
        }
        Self::source("en")
    }

    fn find(
        &self,
        domain: &str,
        context: Option<&str>,
        id: &str,
        count: Option<f64>,
    ) -> Option<Found<'_>> {
        let own = self.folder.iter().map(|f| (&self.code, f));
        let mut all = own.chain(self.others.iter().map(|(l, f)| (l, f)));
        all.find_map(|(code, folder)| {
            let of = |domain: &str| {
                let po = read_once(folder.join(format!("{domain}.po")))?;
                po.find(context, id, count)
            };
            let text = of(domain).or_else(|| of(COMMON))?;
            Some(Found { text, code })
        })
    }
}

fn current() -> Arc<Language> {
    if let Some(here) = HERE.with_borrow(Clone::clone) {
        return here;
    }
    CURRENT
        .read()
        .map_or_else(|e| e.into_inner().clone(), |c| c.clone())
}

/// The language that things are said in, such as `pt-BR`. It is the one that someone wants, so it can be `pt` if that is
/// what they have chosen.
pub fn code() -> String {
    current().code.clone()
}

/// The languages to look for something in, such as the name of a country: that of [`code`], and what is instead of it
fn codes() -> Vec<String> {
    let current = current();
    let others = current.others.iter().map(|(code, _)| code.clone());
    std::iter::once(current.code.clone())
        .chain(others)
        .collect()
}

/// The alphabetical order of the language
pub fn alphabet() -> Arc<Alphabet> {
    static LAST: RwLock<Option<(String, Arc<Alphabet>)>> = RwLock::new(None);
    let current = current();
    if let Ok(last) = LAST.read()
        && let Some((code, alphabet)) = last.as_ref()
        && *code == current.code
    {
        return Arc::clone(alphabet);
    }
    let alphabet = Arc::new(Alphabet::of(&current.code));
    if let Ok(mut last) = LAST.write() {
        *last = Some((current.code.clone(), Arc::clone(&alphabet)));
    }
    alphabet
}

/// Whether windows and so on begin at the right: if the language is written from right to left, or from top to bottom with the first
/// column at the right
pub fn is_mirrored() -> bool {
    match COLUMNS.load(Ordering::Relaxed) {
        0 => is_rtl(&current().code),
        columns => columns == FROM_RIGHT,
    }
}

/// Where the first column is if interfaces go from top to bottom, and 0 if they don't
static COLUMNS: AtomicU8 = AtomicU8::new(0);
const FROM_LEFT: u8 = 1;
const FROM_RIGHT: u8 = 2;

/// Interfaces are written like that from now on. Returns whether it is something else.
pub(crate) fn set_columns(writing: Writing) -> bool {
    let new = match writing {
        Writing::Horizontal => 0,
        Writing::VerticalLr => FROM_LEFT,
        Writing::VerticalRl => FROM_RIGHT,
    };
    COLUMNS.swap(new, Ordering::Relaxed) != new
}

/// Use the best of these languages from now on. Returns whether it is another one.
pub fn set(wanted: &[String]) -> bool {
    let new = Language::choose(wanted, &folder());
    let Ok(mut current) = CURRENT.write() else {
        return false;
    };
    if **current == new {
        return false;
    }
    *current = Arc::new(new);
    true
}

/// Do something in another language, in this thread. That is for tests, which run at the same time.
pub fn within<T>(language: &str, f: impl FnOnce() -> T) -> T {
    let new = Language::choose(&[language.to_owned()], &folder());
    let old = HERE.replace(Some(Arc::new(new)));
    let result = f();
    HERE.set(old);
    result
}

/// What is between the context and the text in a constant from [`tr_later!`](crate::tr_later), as in the files of gettext
const CONTEXT: char = '\u{4}';

/// The English text that was marked with [`tr_later!`](crate::tr_later), without its context
pub fn source(text: &str) -> &str {
    text.split_once(CONTEXT).map_or(text, |(_, text)| text)
}

/// What a message is filled with, by name
pub type Arguments<'a> = &'a [(&'a str, &'a dyn Display)];

/// The translations of one program, by the name of its crate. [`here!`](crate::here) is the one that one is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Domain(pub &'static str);

impl Domain {
    /// A text that was marked with [`tr_later!`](crate::tr_later), with its context if it has one
    pub fn of(self, text: &str) -> &str {
        match text.split_once(CONTEXT) {
            Some((context, text)) => self.plain(Some(context), text),
            None => self.plain(None, text),
        }
    }

    /// A text without arguments
    pub fn plain<'a>(self, context: Option<&str>, text: &'a str) -> &'a str {
        let language = current();
        let found = language.find(self.0, context, text, None);
        // In quotes, braces are only text.
        let is_plain = |t: &str| !t.contains('{') && !t.contains("''");
        match found {
            Some(Found { text, .. }) if is_plain(text) => text,
            None if is_plain(text) && !pseudo::is_one(&language.code) => text,
            _ => keep(self.say(context, text, &[])),
        }
    }

    pub fn say(self, context: Option<&str>, text: &str, arguments: Arguments) -> String {
        self.write(context, text, None, arguments)
    }

    /// The right form for a number, which is `{count}` in the text
    pub fn count(
        self,
        context: Option<&str>,
        (one, many): (&str, &str),
        count: f64,
        arguments: Arguments,
    ) -> String {
        self.write(context, one, Some((many, count)), arguments)
    }

    fn write(
        self,
        context: Option<&str>,
        text: &str,
        several: Option<(&str, f64)>,
        arguments: Arguments,
    ) -> String {
        let language = current();
        let count = several.map(|(_, n)| n);
        let found = language.find(self.0, context, text, count);
        let source = match several {
            Some((many, n)) if n != 1.0 => many,
            _ => text,
        };
        let numbers = numbers_of(&language.code);
        let mut all: Vec<(&str, String)> = Vec::with_capacity(arguments.len() + 1);
        all.extend(arguments.iter().map(|(n, v)| (*n, v.to_string())));
        all.extend(count.map(|n| ("count", n.to_string())));
        let argument = |name: &str| {
            let found = all.iter().find(|(n, _)| *n == name);
            debug_assert!(found.is_some(), "{text}: nothing says what {{{name}}} is");
            found.map(|(_, v)| &**v)
        };
        let fill = |message: &str, code: &str| {
            fill(
                message,
                &Filling {
                    language: code,
                    numbers,
                    arguments: &argument,
                },
            )
        };
        if let Some(found) = found {
            let Found { text, code } = found;
            if let Some(said) = fill(text, code) {
                return said;
            }
            let domain = self.0;
            tracing::warn!("{domain}: there is a mistake in the translation for {code}: {text}");
        }
        if let Some(pretended) = pseudo::pretend(&language.code, source)
            && let Some(said) = fill(&pretended, &language.code)
        {
            return said;
        }
        let said = fill(source, "en");
        debug_assert!(said.is_some(), "there is a mistake in {source}");
        said.unwrap_or_else(|| source.to_owned())
    }
}

/// How numbers are written in a language, unless someone has chosen something else
fn numbers_of(language: &str) -> Numbers {
    let heard = formats::heard().filter(|_| HERE.with_borrow(Option::is_none));
    heard.map_or_else(|| Numbers::of(language), |f| f.numbers)
}

/// The numbers of the language that things are said in, or as someone has chosen
pub fn numbers() -> Numbers {
    numbers_of(&current().code)
}

/// The catalog of the crate that this is in
#[macro_export]
macro_rules! here {
    () => {
        $crate::localized::Domain(env!("CARGO_PKG_NAME"))
    };
}

/// A text in the language of whoever reads it: `tr!("Delete “{name}”?", name)`. See [`crate::localized`].
#[macro_export]
macro_rules! tr {
    ($text:literal $(,)?) => {
        $crate::here!().plain(None, $text)
    };
    ($text:literal $(, $name:ident $(= $value:expr)?)* $(,)?) => {
        $crate::here!().say(None, $text, &[$((stringify!($name), &$crate::tr!(@ $name $($value)?))),*])
    };
    (@ $name:ident) => { $name };
    (@ $name:ident $value:expr) => { $value };
}

/// The same, with a word about what it means, if the same text can mean several things: `trc!("verb", "Open")`
#[macro_export]
macro_rules! trc {
    ($context:literal, $text:literal $(,)?) => {
        $crate::here!().plain(Some($context), $text)
    };
    ($context:literal, $text:literal $(, $name:ident $(= $value:expr)?)* $(,)?) => {
        $crate::here!().say(Some($context), $text, &[$((stringify!($name), &$crate::tr!(@ $name $($value)?))),*])
    };
}

/// The right form for a number: `trn!("{count} note in {folder}", "{count} notes in {folder}", number, folder)`
#[macro_export]
macro_rules! trn {
    ($one:literal, $many:literal, $count:expr $(, $name:ident $(= $value:expr)?)* $(,)?) => {
        $crate::here!().count(
            None,
            ($one, $many),
            $count as f64,
            &[$((stringify!($name), &$crate::tr!(@ $name $($value)?))),*],
        )
    };
}

/// A text that is translated later, with [`tr_now!`]. It stays as it is, and can be in a constant. With a context, such as
/// `tr_later!("noun", "Archive")`, it may only be used with [`tr_now!`], as the context is in there as well.
#[macro_export]
macro_rules! tr_later {
    ($text:literal) => {
        $text
    };
    ($context:literal, $text:literal) => {
        concat!($context, "\u{4}", $text)
    };
}

/// A text whose context is known to whoever shows it, such as the titles of menus: `trc_later!("menu", "Format")`. The
/// constant is only the text. If nobody else knows the context, [`tr_later!`] can have one.
#[macro_export]
macro_rules! trc_later {
    ($context:literal, $text:literal) => {
        $text
    };
}

/// A text from a constant that was marked with [`tr_later!`]
#[macro_export]
macro_rules! tr_now {
    ($text:expr $(,)?) => {
        $crate::here!().of($text)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_languages() {
        let all = [
            "pt-BR", "pt-PT", "zh-Hans", "zh-Hant", "de", "es", "es-419", "en-GB",
        ];
        let of = |wanted| closest(wanted, all.into_iter());
        assert_eq!(of("pt"), Some("pt-BR"));
        assert_eq!(of("pt-AO"), Some("pt-PT"));
        assert_eq!(of("zh-TW"), Some("zh-Hant"));
        assert_eq!(of("zh-Hant-HK"), Some("zh-Hant"));
        assert_eq!(of("zh-CN"), Some("zh-Hans"));
        assert_eq!(of("zh"), Some("zh-Hans"));
        assert_eq!(of("de-AT"), Some("de"));
        assert_eq!(of("es-MX"), Some("es-419"));
        assert_eq!(of("es-ES"), Some("es"));
        assert_eq!(of("en-AU"), Some("en-GB"));
        assert_eq!(of("en-US"), None);
        assert_eq!(of("fr"), None);
        assert_eq!(closest("mn-Mong", ["mn"].into_iter()), None);
        assert_eq!(closest("mn", ["mn-Mong"].into_iter()), None);
        let both = ["mn", "mn-Mong"];
        assert_eq!(
            closest("mn-Mong-CN", both.into_iter()),
            Some("mn-Mong"),
            "the script counts more than the country"
        );
        assert_eq!(closest("pt", ["pt-PT"].into_iter()), Some("pt-PT"));
        assert_eq!(
            closest("sr-Latn-RS", ["sr", "sr-Latn"].into_iter()),
            Some("sr-Latn")
        );
    }

    #[test]
    fn the_source() {
        let name = "a.txt";
        assert_eq!(tr!("Delete “{name}”?", name), "Delete “a.txt”?");
        assert_eq!(tr!("{a} of {b}", a = 1 + 1, b = "x"), "2 of x");
        let of = |n: usize| trn!("{count} note in {name}", "{count} notes in {name}", n, name);
        assert_eq!(of(1), "1 note in a.txt");
        assert_eq!(of(1200), "1,200 notes in a.txt");
        const WORDS: [&str; 2] = [tr_later!("Later"), tr_later!("noun", "Archive")];
        assert_eq!(tr_now!(WORDS[0]), "Later");
        assert_eq!(tr_now!(WORDS[1]), "Archive");
        assert_eq!(trc!("verb", "Open"), "Open");
    }

    /// So that one sees what isn't translated, and what is too narrow
    #[test]
    fn languages_that_are_not_there() {
        within(ACCENTS, || {
            let text = tr!("Delete {name}", name = "Ana");
            assert!(
                text.starts_with('[') && text.contains("Ana") && !text.contains("Delete"),
                "{text}"
            );
            assert!(!is_mirrored());
        });
        assert!(within(MIRRORED, is_mirrored));
        assert_eq!(tr!("Delete"), "Delete");
    }

    #[test]
    fn a_folder() {
        let folder = crate::folders::temporary("byo-locale").unwrap();
        let path = folder.join("de");
        std::fs::create_dir(&path).unwrap();
        let common = "msgid \"Cancel\"\nmsgstr \"Abbrechen\"\n";
        std::fs::write(path.join("common.po"), common).unwrap();
        let own = "msgid \"Hi {name}\"\nmsgstr \"Hallo {name}\"\n\nmsgid \"Bad\"\nmsgstr \"{\"\n\n\
                   msgctxt \"noun\"\nmsgid \"Archive\"\nmsgstr \"Archiv\"\n\nmsgid \"Archive\"\nmsgstr \"Archivieren\"\n";
        std::fs::write(path.join("byo-kit.po"), own).unwrap();
        let wanted = ["xx".to_owned(), "de-AT".to_owned()];
        HERE.set(Some(Arc::new(Language::choose(&wanted, &folder))));
        assert_eq!(tr!("Cancel"), "Abbrechen");
        assert_eq!(tr!("Hi {name}", name = "Ana"), "Hallo Ana");
        assert_eq!(tr!("Bad"), "Bad");
        assert_eq!(tr!("Archive"), "Archivieren");
        assert_eq!(tr_now!(tr_later!("noun", "Archive")), "Archiv");
        assert_eq!(tr!("Unknown"), "Unknown");
        assert_eq!(code(), "de-AT");

        // What one doesn't have comes from the next ones, each text by itself.
        let next = folder.join("ja");
        std::fs::create_dir(&next).unwrap();
        let more = "msgid \"Cancel\"\nmsgstr \"キャンセル\"\n\nmsgid \"Save\"\nmsgstr \"保存\"\n";
        std::fs::write(next.join("common.po"), more).unwrap();
        let said = |wanted: &[&str]| {
            let wanted: Vec<String> = wanted.iter().map(|l| (*l).to_owned()).collect();
            HERE.set(Some(Arc::new(Language::choose(&wanted, &folder))));
            [tr!("Cancel"), tr!("Save")]
        };
        assert_eq!(said(&["de", "ja"]), ["Abbrechen", "保存"]);
        assert_eq!(said(&["ja", "de"]), ["キャンセル", "保存"]);
        assert_eq!(said(&["de", "en", "ja"]), ["Abbrechen", "Save"]);
        HERE.set(None);
    }
}
