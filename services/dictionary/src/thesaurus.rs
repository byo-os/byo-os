//! Thesauri in the format of MyThes, which LibreOffice and others use: a `.dat` file with the encoding in the first line,
//! and then for each word a line such as `house|2`, and that many lines such as `(noun)|home|dwelling (generic term)`.

use std::fs::File;
use std::io;
use std::path::Path;

use byo_kit::dictionary::{Entry, Group, Relation, Sense};

use crate::file::{self, Encoding, wrong};
use crate::index::{Index, Place, key};
use crate::library::Source;

/// How many lines one word can have. The most in ours is less than 100.
const MOST: usize = 500;

pub struct Thesaurus {
    index: Index,
    file: File,
    encoding: Encoding,
}

/// What a remark after a word says about it, in the thesauri that we know. Others stay a part of the word.
const REMARKS: [(&str, Relation); 8] = [
    (" (Oberbegriff)", Relation::Broader),
    (" (generic term)", Relation::Broader),
    (" (Unterbegriff)", Relation::Narrower),
    (" (Assoziation)", Relation::Related),
    (" (related term)", Relation::Related),
    (" (similar term)", Relation::Similar),
    (" (Antonym)", Relation::Antonyms),
    (" (antonym)", Relation::Antonyms),
];

/// A line such as `house|2`
fn head(line: &str) -> Option<(&str, usize)> {
    let (word, count) = line.rsplit_once('|')?;
    Some((word, count.trim().parse().ok()?))
}

/// A line such as `(noun)|home|dwelling`: the part of speech, and what else one can say
fn meaning(line: &str, own: &str) -> (String, Sense) {
    let mut fields = line.split('|').map(str::trim);
    let class = fields.next().unwrap_or_default();
    let class = class.trim_matches(['(', ')', '-', ' ', '.']);
    // It only says in Russian that they are synonyms.
    let class = if class == "синоним" { "" } else { class };
    let mut sense = Sense::default();
    for word in fields {
        let remark = REMARKS.iter().find_map(|(remark, relation)| {
            let word = word.strip_suffix(remark)?;
            Some((word, *relation))
        });
        let (word, relation) = remark.unwrap_or((word, Relation::Synonyms));
        if key(word) != own {
            sense.add(relation, [word.to_owned()]);
        }
    }
    sense.words.sort_by_key(|(relation, _)| *relation);
    (class.to_owned(), sense)
}

impl Thesaurus {
    pub fn open(path: &Path) -> io::Result<Self> {
        let data = file::read(path)?;
        let first = data.split(|b| *b == b'\n').next().unwrap_or_default();
        let name = String::from_utf8_lossy(first).trim().to_lowercase();
        let encoding = match name.trim_start_matches('\u{feff}') {
            "utf-8" | "utf8" => Encoding::Utf8,
            "iso8859-1" | "iso-8859-1" => Encoding::Latin1,
            _ => return Err(wrong("the encoding isn't supported")),
        };
        let mut index = Index::default();
        // Lines with meanings can look like a word, such as `-|1`.
        let mut rest = 1;
        file::each_line(&data, |at, line| {
            if rest > 0 {
                rest -= 1;
                return;
            }
            // All else in it isn't needed to find words.
            if let Some((word, count)) = head(&encoding.decode(line)) {
                index.add(&key(word), Place { file: 0, at });
                rest = count;
            }
        });
        index.finish();
        Ok(Self {
            index,
            file: File::open(path)?,
            encoding,
        })
    }

    fn head_at(&self, place: Place) -> io::Result<(String, usize)> {
        let line = self
            .encoding
            .decode(&file::line(&self.file, u64::from(place.at))?);
        let (word, count) = head(&line).ok_or_else(|| wrong("a word has no meanings"))?;
        Ok((word.trim().to_owned(), count))
    }
}

impl Source for Thesaurus {
    fn index(&self) -> &Index {
        &self.index
    }

    fn lookup(&self, word: &str) -> io::Result<Vec<Entry>> {
        let own = key(word);
        let mut all: Vec<Entry> = Vec::new();
        for place in self.index.find(&own) {
            let (word, count) = self.head_at(place)?;
            let lines = file::lines(&self.file, u64::from(place.at), count.min(MOST) + 1)?;
            let mut groups: Vec<Group> = Vec::new();
            for line in lines.iter().skip(1) {
                let (class, sense) = meaning(&self.encoding.decode(line), &own);
                if sense.is_empty() {
                    continue;
                }
                let at = groups.iter().position(|g| g.class == class);
                let at = at.unwrap_or_else(|| {
                    groups.push(Group {
                        class,
                        senses: Vec::new(),
                    });
                    groups.len() - 1
                });
                if !groups[at].senses.contains(&sense) {
                    groups[at].senses.push(sense);
                }
            }
            let entry = Entry {
                word,
                sound: String::new(),
                groups,
            };
            // Some have the same more than once.
            if !entry.groups.is_empty() && !all.contains(&entry) {
                all.push(entry);
            }
        }
        Ok(all)
    }

    fn title(&self, _: &str, place: Place) -> Option<String> {
        self.head_at(place).ok().map(|(word, _)| word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(name: &str, data: &[u8], test: impl FnOnce(io::Result<Thesaurus>)) {
        let name = format!("byo-thesaurus-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, data).unwrap();
        test(Thesaurus::open(&path));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn words() {
        let text = "\u{feff}UTF-8\nHaus|3\n-|Haus|Gebäude|Bau (Oberbegriff)\n-|Heim\n(fig.)|Dynastie\n\
                    -|1\n-|Strich\nHaus|3\n-|Haus|Gebäude|Bau (Oberbegriff)\n-|Heim\n(fig.)|Dynastie\n";
        with("words", text.as_bytes(), |thesaurus| {
            let thesaurus = thesaurus.unwrap();
            let all = thesaurus.lookup("haus").unwrap();
            assert_eq!(all.len(), 1);
            assert_eq!(all[0].word, "Haus");
            let classes: Vec<_> = all[0].groups.iter().map(|g| &*g.class).collect();
            assert_eq!(classes, ["", "fig"]);
            assert_eq!(all[0].groups[0].senses.len(), 2);
            let words = &all[0].groups[0].senses[0].words;
            assert_eq!(
                *words,
                [
                    (Relation::Synonyms, vec!["Gebäude".to_owned()]),
                    (Relation::Broader, vec!["Bau".to_owned()])
                ]
            );
            assert!(thesaurus.lookup("heim").unwrap().is_empty());
            let place = thesaurus.index().find("haus")[0];
            assert_eq!(thesaurus.title("haus", place).as_deref(), Some("Haus"));
        });
    }

    #[test]
    fn old_encodings() {
        let text = b"ISO8859-1\nca\xf1a|1\n-|junco\n";
        with("latin", text, |thesaurus| {
            let all = thesaurus.unwrap().lookup("CAÑA").unwrap();
            assert_eq!(all[0].word, "caña");
        });
        with("other", b"KOI8-R\nx|0\n", |t| assert!(t.is_err()));
        with("empty", b"", |t| assert!(t.is_err()));
    }
}
