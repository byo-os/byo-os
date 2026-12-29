//! Dictionaries in the format of `dictd`, which FreeDict and many others have: an `.index` with a word, a place and a
//! length in each line, and the text in a `.dict`, or a `.dict.dz`. That is a gzip file in which one can start at many
//! places, see `dictzip(1)`.

use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::Path;

use byo_kit::dictionary::{Entry, Group, Relation, Sense};
use flate2::{Decompress, FlushDecompress};

use crate::file::{self, Encoding, wrong};
use crate::forms;
use crate::index::{Index, Place, bare_key, key};
use crate::library::Source;

/// How long the text about a word can be, in bytes
const LONGEST: usize = 256 * 1024;

/// How large a text can be that has to be in memory as a whole
const LARGEST: u64 = 256 * 1024 * 1024;

/// How many entries of the same word are shown
const MOST: usize = 40;

enum Text {
    Plain(File),
    Zip(Zip),
    /// Of a `.dz` that can only be read from the start
    Memory(Vec<u8>),
}

struct Zip {
    file: File,
    /// How many bytes of the text are in each part, but the last one
    part: usize,
    /// Where the parts start in the file, and where the last one ends
    places: Vec<u64>,
}

pub struct Dictd {
    index: Index,
    words: File,
    text: Text,
    is_english: bool,
    /// Its text looks as FreeDict makes it, so we know what is what.
    is_freedict: bool,
}

/// Numbers in the index have these digits, the most important one first.
fn number(text: &[u8]) -> Option<u64> {
    let digit = |b: &u8| {
        Some(u64::from(match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        }))
    };
    let mut all = 0_u64;
    for byte in text {
        all = all.checked_mul(64)?.checked_add(digit(byte)?)?;
    }
    (!text.is_empty()).then_some(all)
}

/// The place and the length in a line of the index
fn place_of(line: &[u8]) -> Option<(u64, usize)> {
    let mut fields = line.split(|b| *b == b'\t').skip(1);
    let at = number(fields.next()?)?;
    let len = usize::try_from(number(fields.next()?)?).ok()?;
    Some((at, len))
}

impl Zip {
    /// If it isn't one that can be read in parts, there is none.
    fn open(mut file: File) -> io::Result<Option<Self>> {
        let mut head = vec![0; 12];
        file.read_exact(&mut head)?;
        if head[..3] != [0x1f, 0x8b, 8] {
            return Err(wrong("the text isn't compressed as its name says"));
        }
        let flags = head[3];
        if flags & 4 == 0 {
            return Ok(None);
        }
        let short = |data: &[u8], at: usize| {
            let two = data.get(at..at + 2)?;
            Some(usize::from(u16::from_le_bytes([two[0], two[1]])))
        };
        let mut extra = vec![0; short(&head, 10).unwrap_or(0)];
        file.read_exact(&mut extra)?;
        let mut at = 0;
        let found = loop {
            let Some(len) = short(&extra, at + 2) else {
                return Ok(None);
            };
            if extra[at..].starts_with(b"RA") {
                break extra.get(at + 4..at + 4 + len);
            }
            at += 4 + len;
        };
        let parts = found.and_then(|f| Some((short(f, 2)?, short(f, 4)?, f)));
        let Some((part, count, found)) = parts.filter(|(part, ..)| *part > 0) else {
            return Err(wrong("the text has a damaged start"));
        };
        // A name, a remark and a checksum
        let mut byte = [0];
        for flag in [8, 16] {
            if flags & flag == 0 {
                continue;
            }
            loop {
                file.read_exact(&mut byte)?;
                if byte[0] == 0 {
                    break;
                }
            }
        }
        if flags & 2 != 0 {
            file.seek_relative(2)?;
        }
        let mut place = file.stream_position()?;
        let mut places = vec![place];
        for i in 0..count {
            let size =
                short(found, 6 + i * 2).ok_or_else(|| wrong("the text has a damaged start"))?;
            place += size as u64;
            places.push(place);
        }
        Ok(Some(Self { file, part, places }))
    }

    fn read(&self, at: u64, len: usize) -> io::Result<Vec<u8>> {
        let part = self.part as u64;
        let (first, start) = ((at / part) as usize, (at % part) as usize);
        let mut text = Vec::new();
        for i in first.. {
            if text.len() >= start + len {
                break;
            }
            let Some([from, to]) = self.places.get(i..i + 2) else {
                return Err(wrong("the text ends too early"));
            };
            let mut data = vec![0; (to - from) as usize];
            let mut file = &self.file;
            file.seek(SeekFrom::Start(*from))?;
            file.read_exact(&mut data)?;
            let mut out = Vec::with_capacity(self.part + 64);
            // Each part starts from nothing, so it can be read by itself.
            Decompress::new(false).decompress_vec(&data, &mut out, FlushDecompress::Sync)?;
            text.extend(out);
        }
        Ok(text[start..start + len].to_vec())
    }
}

impl Text {
    /// `path` is that of the index.
    fn open(path: &Path) -> io::Result<Self> {
        let plain = path.with_extension("dict");
        if plain.exists() {
            return Ok(Self::Plain(File::open(plain)?));
        }
        let zip = path.with_extension("dict.dz");
        if let Some(zip) = Zip::open(File::open(&zip)?)? {
            return Ok(Self::Zip(zip));
        }
        let mut text = Vec::new();
        let all = flate2::read::MultiGzDecoder::new(File::open(zip)?);
        all.take(LARGEST + 1).read_to_end(&mut text)?;
        match text.len() as u64 > LARGEST {
            true => Err(wrong("the text is too large")),
            false => Ok(Self::Memory(text)),
        }
    }

    fn read(&self, at: u64, len: usize) -> io::Result<String> {
        let len = len.min(LONGEST);
        let data = match self {
            Self::Plain(file) => {
                let mut file = file;
                let mut data = vec![0; len];
                file.seek(SeekFrom::Start(at))?;
                file.read_exact(&mut data)?;
                data
            }
            Self::Zip(zip) => zip.read(at, len)?,
            Self::Memory(text) => {
                let at = usize::try_from(at).unwrap_or(usize::MAX);
                let part = text.get(at..).and_then(|t| t.get(..len));
                let part = part.ok_or_else(|| wrong("the text ends too early"))?;
                part.to_vec()
            }
        };
        Ok(Encoding::Utf8.decode(&data))
    }
}

impl Dictd {
    /// `path` is that of the index.
    pub fn open(path: &Path, is_english: bool, is_freedict: bool) -> io::Result<Self> {
        let mut index = Index::default();
        file::each_line(&file::read(path)?, |at, line| {
            let word = line.split(|b| *b == b'\t').next().unwrap_or_default();
            // What is about the dictionary itself
            if !word.starts_with(b"00database") && !word.starts_with(b"00-database") {
                index.add(&key(&String::from_utf8_lossy(word)), Place { file: 0, at });
            }
        });
        index.finish();
        Ok(Self {
            index,
            words: File::open(path)?,
            text: Text::open(path)?,
            is_english,
            is_freedict,
        })
    }

    fn text(&self, place: Place) -> io::Result<String> {
        let line = file::line(&self.words, u64::from(place.at))?;
        let (at, len) = place_of(&line).ok_or_else(|| wrong("a word has no place"))?;
        self.text.read(at, len)
    }

    /// What there is for a word, or what it could be a form of
    fn places(&self, word: &str) -> Vec<Place> {
        let mut words = vec![key(word), bare_key(word)];
        if self.is_english {
            words.extend(forms::all(&key(word)));
        }
        let mut found = words.iter().map(|w| self.index.find(w));
        found.find(|p| !p.is_empty()).unwrap_or_default()
    }
}

impl Source for Dictd {
    fn index(&self) -> &Index {
        &self.index
    }

    fn lookup(&self, word: &str) -> io::Result<Vec<Entry>> {
        let mut texts = Vec::new();
        for place in self.places(word).into_iter().take(MOST) {
            let text = self.text(place)?;
            // The same can be there with several names.
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
        if self.is_freedict {
            // There is no order, but what is common has more examples and so on.
            texts.sort_by_key(|t| std::cmp::Reverse(t.len()));
            return Ok(texts.iter().map(|t| freedict(t)).collect());
        }
        Ok(texts.iter().map(|t| any(t)).collect())
    }

    fn title(&self, _: &str, place: Place) -> Option<String> {
        let text = self.text(place).ok()?;
        let (word, ..) = head(text.lines().find(|l| !l.trim().is_empty())?);
        (!word.is_empty()).then_some(word)
    }
}

/// What someone else has written, with a word in the first line
fn any(text: &str) -> Entry {
    let text = text.trim_start_matches('\n');
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let mut parts: Vec<String> = Vec::new();
    let mut is_new = true;
    for line in rest.lines().map(str::trim) {
        match parts.last_mut().filter(|_| !is_new && !line.is_empty()) {
            Some(last) => *last = format!("{last} {line}"),
            None if !line.is_empty() => parts.push(line.to_owned()),
            None => {}
        }
        is_new = line.is_empty();
    }
    let (word, sound, class) = head(first);
    let mut parts = parts.into_iter();
    let sense = Sense {
        text: parts.next().unwrap_or_default(),
        notes: parts.collect(),
        ..Sense::default()
    };
    entry(word, sound, class, vec![sense])
}

fn entry(word: String, sound: String, class: String, mut senses: Vec<Sense>) -> Entry {
    senses.retain(|s| !s.is_empty());
    Entry {
        word,
        sound,
        groups: vec![Group { class, senses }],
    }
}

/// A first line such as `Hund /hʊnt/ <n, masc>`: the word, how it sounds, and what it is
fn head(line: &str) -> (String, String, String) {
    let line = line.trim();
    let (line, class) = match line.strip_suffix('>').and_then(|l| l.rsplit_once('<')) {
        Some((line, class)) => (line.trim_end(), describe(class)),
        None => (line, String::new()),
    };
    let sound = line.find(" /").filter(|_| line.ends_with('/'));
    let (word, sound) = match sound {
        // There can be several, of which the first is enough.
        Some(at) if line.len() > at + 3 => {
            let all = &line[at + 1..];
            let end = all[1..].find('/').map_or(all.len(), |e| e + 2);
            (&line[..at], &all[..end])
        }
        _ => (line, ""),
    };
    (word.trim().to_owned(), sound.to_owned(), class)
}

/// `n, masc` in words
fn describe(class: &str) -> String {
    let words = class.split(',').map(|part| match part.trim() {
        "n" => "noun",
        "v" | "vt" | "vi" => "verb",
        "trans" => "transitive",
        "intr" => "intransitive",
        "refl" => "reflexive",
        "adj" => "adjective",
        "adv" => "adverb",
        "pron" => "pronoun",
        "prep" => "preposition",
        "conj" => "conjunction",
        "interj" | "int" => "interjection",
        "num" => "number",
        "art" => "article",
        "pn" => "proper noun",
        "masc" => "masculine",
        "fem" => "feminine",
        "neut" => "neuter",
        "pl" => "plural",
        "sg" => "singular",
        other => other,
    });
    words.collect::<Vec<_>>().join(", ")
}

/// Without a number at the end, which belongs to a list in the original that isn't there any more
fn without_number(text: &str) -> &str {
    let text = text.trim();
    let Some(rest) = text.strip_suffix('.') else {
        return text;
    };
    let start = rest.trim_end_matches(|c: char| c.is_ascii_digit());
    match start.len() < rest.len() && rest.len() - start.len() < 3 {
        true if start.is_empty() || start.ends_with(' ') => start.trim_end(),
        _ => text,
    }
}

/// Remarks such as `<masc>` are shorter as people write them: `(m)`.
fn remarks(text: &str) -> String {
    let mut parts = text.split('<');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let is_word = |c: char| c.is_ascii_lowercase() || c == ',' || c == ' ';
        let inside = part.split_once('>').filter(|(i, _)| i.chars().all(is_word));
        let Some((inside, rest)) = inside else {
            out.push('<');
            out += part;
            continue;
        };
        let words = inside.split(',').map(|word| match word.trim() {
            "masc" => "m",
            "fem" => "f",
            "neut" => "n",
            other => other,
        });
        out += &format!("({}){rest}", words.collect::<Vec<_>>().join(", "));
    }
    out
}

/// `{a}, {b}`, or the same without brackets
fn references(text: &str) -> Vec<String> {
    let words: Vec<&str> = match text.contains('{') {
        true => text
            .split('{')
            .skip(1)
            .filter_map(|p| Some(p.split_once('}')?.0))
            .collect(),
        false => text.split(',').collect(),
    };
    words.iter().map(|w| w.trim().to_owned()).collect()
}

/// Labels at the start of a line, and what the words after them are
const LABELS: [(&str, Relation); 5] = [
    ("Synonym: ", Relation::Synonyms),
    ("Synonyms: ", Relation::Synonyms),
    ("Antonym: ", Relation::Antonyms),
    ("Antonyms: ", Relation::Antonyms),
    ("see: ", Relation::SeeAlso),
];

/// A text of FreeDict, whose style sheet always writes the same things in the same way
fn freedict(text: &str) -> Entry {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let (word, sound, class) = head(lines.next().unwrap_or_default());
    let mut senses = vec![Sense::default()];
    for line in lines {
        let text = line.trim();
        // Only what is at the very start is one of its numbers.
        let numbered = text.split_once('.').filter(|(number, rest)| {
            let is_number = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
            is_number && line.starts_with(*number) && (rest.is_empty() || rest.starts_with(' '))
        });
        let text = match numbered {
            Some((_, rest)) => {
                senses.push(Sense::default());
                rest
            }
            None => text,
        };
        let text = remarks(without_number(text));
        let Some(sense) = senses.last_mut().filter(|_| !text.is_empty()) else {
            continue;
        };
        let mut labels = LABELS.iter();
        let label = labels.find_map(|(label, r)| Some((text.strip_prefix(*label)?, *r)));
        if let Some((words, relation)) = label {
            sense.add(relation, references(words));
        } else if let Some(note) = text.strip_prefix("Note: ") {
            sense.notes.push(note.to_owned());
        } else if let Some((example, translation)) =
            text.strip_prefix('"').and_then(|t| t.split_once('"'))
        {
            let translation = translation.trim_start_matches(['-', ' ']);
            let example = match translation {
                "" => example.to_owned(),
                _ => format!("{example} – {translation}"),
            };
            sense.examples.push(example);
        } else if sense.text.is_empty() {
            sense.text = text;
        } else {
            sense.notes.push(text);
        }
    }
    entry(word, sound, class, senses)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write as _;
    use std::path::PathBuf;

    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    fn digits(mut number: usize) -> String {
        let mut all = Vec::new();
        loop {
            all.insert(0, DIGITS[number % 64]);
            number /= 64;
            if number == 0 {
                return String::from_utf8(all).unwrap();
            }
        }
    }

    /// Write a dictionary, and return the path of its index.
    pub fn write(folder: &Path, name: &str, entries: &[(&str, &str)], part: usize) -> PathBuf {
        std::fs::create_dir_all(folder).unwrap();
        let (mut text, mut index) = (String::new(), String::new());
        for (word, about) in entries {
            index += &format!("{word}\t{}\t{}\n", digits(text.len()), digits(about.len()));
            text += about;
        }
        let path = folder.join(format!("{name}.index"));
        std::fs::write(&path, index).unwrap();
        if part == 0 {
            std::fs::write(folder.join(format!("{name}.dict")), text).unwrap();
            return path;
        }
        // As dictzip does it
        let mut zip = flate2::Compress::new(flate2::Compression::default(), false);
        let (mut parts, mut sizes) = (Vec::new(), Vec::new());
        for part in text.as_bytes().chunks(part) {
            let mut out = Vec::with_capacity(part.len() * 2 + 100);
            zip.compress_vec(part, &mut out, flate2::FlushCompress::Full)
                .unwrap();
            sizes.push(out.len() as u16);
            parts.extend(out);
        }
        let mut file = File::create(folder.join(format!("{name}.dict.dz"))).unwrap();
        let count = sizes.len() as u16;
        let mut extra = b"RA".to_vec();
        for number in [6 + 2 * count, 1, part as u16, count].iter().chain(&sizes) {
            extra.extend(number.to_le_bytes());
        }
        file.write_all(&[0x1f, 0x8b, 8, 4 | 8, 0, 0, 0, 0, 0, 3])
            .unwrap();
        file.write_all(&(extra.len() as u16).to_le_bytes()).unwrap();
        file.write_all(&extra).unwrap();
        file.write_all(b"a.dict\0").unwrap();
        file.write_all(&parts).unwrap();
        path
    }

    const HOUND: &str = "Hund /hʊnt/ /hʊnd/ <n, masc>\n1. chien, chienne 2.\nHaustier, dessen \
                         Vorfahre der Wolf ist\n 3.\nBergbau: ein Förderwagen\n2. chien\n";
    const DOG: &str = "dog /dˈɒɡ/\nHund <masc> [zool.]\n      \"train a dog\"  - einen Hund \
                       abrichten\n   Synonym: {dawg}\n\n see: {dogs}, {pet dog}\n\n         Note: zoo\n";

    fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("byo-dictd-{name}-{}", std::process::id()))
    }

    #[test]
    fn plain_and_compressed() {
        let folder = folder("both");
        let short = "dog /dˈɒɡ/\nBock <masc>\n";
        let entries = [
            ("00databaseinfo", "About"),
            ("dog", short),
            ("dog", DOG),
            ("dog", DOG),
            ("hund", HOUND),
        ];
        // Parts end in the middle of entries, and of letters.
        for part in [0, 50, 7, 9999] {
            let path = write(&folder, &format!("d{part}"), &entries, part);
            let dictd = Dictd::open(&path, true, true).unwrap();
            let dogs = dictd.lookup("Dogs").unwrap();
            assert_eq!(dogs, [freedict(DOG), freedict(short)], "{part}");
            assert_eq!(dictd.lookup("hund").unwrap(), [freedict(HOUND)]);
            assert!(dictd.lookup("cat").unwrap().is_empty());
            assert!(dictd.index().starting("0", 1).is_empty());
            let place = dictd.index().find("hund")[0];
            assert_eq!(dictd.title("hund", place).as_deref(), Some("Hund"));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_text_that_can_only_be_read_as_a_whole() {
        let folder = folder("whole");
        let path = write(
            &folder,
            "a",
            &[("dog", "dog\n\nA pet.\nIt barks.\n\nMore")],
            0,
        );
        let plain = folder.join("a.dict");
        let text = std::fs::read(&plain).unwrap();
        std::fs::remove_file(plain).unwrap();
        let file = File::create(folder.join("a.dict.dz")).unwrap();
        let mut zip = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        zip.write_all(&text).unwrap();
        zip.finish().unwrap();
        let dictd = Dictd::open(&path, false, false).unwrap();
        let sense = Sense {
            text: "A pet. It barks.".to_owned(),
            notes: vec!["More".to_owned()],
            ..Sense::default()
        };
        assert_eq!(dictd.lookup("dog").unwrap()[0].groups[0].senses, [sense]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_freedict_writes() {
        let hound = freedict(HOUND);
        assert_eq!((&*hound.word, &*hound.sound), ("Hund", "/hʊnt/"));
        assert_eq!(hound.groups[0].class, "noun, masculine");
        let senses = &hound.groups[0].senses;
        assert_eq!(senses.len(), 2);
        assert_eq!(senses[0].text, "chien, chienne");
        assert_eq!(
            senses[0].notes,
            [
                "Haustier, dessen Vorfahre der Wolf ist",
                "Bergbau: ein Förderwagen"
            ]
        );
        assert_eq!(senses[1].text, "chien");

        let dog = freedict(DOG);
        let sense = &dog.groups[0].senses[0];
        assert_eq!(sense.text, "Hund (m) [zool.]");
        assert_eq!(sense.examples, ["train a dog – einen Hund abrichten"]);
        assert_eq!(sense.notes, ["zoo"]);
        let words = [
            (Relation::Synonyms, vec!["dawg".to_owned()]),
            (
                Relation::SeeAlso,
                vec!["dogs".to_owned(), "pet dog".to_owned()],
            ),
        ];
        assert_eq!(sense.words, words);
    }

    #[test]
    fn numbers() {
        assert_eq!(number(b"A"), Some(0));
        assert_eq!(number(b"BA"), Some(64));
        assert_eq!(number(b""), None);
        assert_eq!(number(b"a b"), None);
        assert_eq!(number(b"//////////////"), None);
        assert_eq!(digits(64), "BA");
        assert_eq!(place_of(b"dog\tB\tC"), Some((1, 2)));
        assert_eq!(place_of(b"dog\tB"), None);
        assert_eq!(without_number("in 1990."), "in 1990.");
        assert_eq!(without_number("a dog 2."), "a dog");
        assert_eq!(without_number("3."), "");
        assert_eq!(remarks("Hund <masc, pl> a < b"), "Hund (m, pl) a < b");
    }

    #[test]
    fn first_lines() {
        let head = |line: &str| {
            let (word, sound, class) = head(line);
            format!("{word}|{sound}|{class}")
        };
        assert_eq!(head("house"), "house||");
        assert_eq!(head("and/or"), "and/or||");
        assert_eq!(head("a /ə/"), "a|/ə/|");
        assert_eq!(head("laufen /a/ /b/ <v>"), "laufen|/a/|verb");
        assert_eq!(head("x /"), "x /||");
    }
}
