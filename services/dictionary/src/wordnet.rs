//! The files of WordNet and Open English WordNet, as `wndb(5WN)` describes them. For each part of speech, `index.noun` and
//! so on have the words in order, with the places of their meanings in `data.noun`, and `noun.exc` has irregular forms.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io;
use std::path::Path;

use byo_kit::dictionary::{Entry, Group, Relation, Sense};

use crate::file::{self, Encoding, wrong};
use crate::forms::{self, Class};
use crate::index::{Index, Place, key};
use crate::library::Source;

const FILES: [&str; 4] = ["noun", "verb", "adj", "adv"];

/// How many other meanings are looked at for the words of one relation
const MOST: usize = 24;

pub struct WordNet {
    index: Index,
    words: Vec<File>,
    meanings: Vec<File>,
    /// Irregular forms, such as `ran`, and what they are of
    irregular: Vec<HashMap<String, Vec<String>>>,
}

/// A line of a data file: words that mean the same, what that is, and what it has to do with others
#[derive(Debug, PartialEq)]
struct Meaning {
    words: Vec<String>,
    pointers: Vec<Pointer>,
    gloss: String,
}

#[derive(Debug, PartialEq)]
struct Pointer {
    symbol: String,
    at: u64,
    /// The place of its file in [`FILES`]
    file: usize,
    /// If it is only about one word of each: their numbers, from 1. Otherwise both are 0.
    from: usize,
    to: usize,
}

fn relation(symbol: &str) -> Option<Relation> {
    Some(match symbol {
        "!" => Relation::Antonyms,
        "&" => Relation::Similar,
        "@" | "@i" => Relation::Broader,
        "~" | "~i" => Relation::Narrower,
        "^" => Relation::SeeAlso,
        "+" | "=" | "\\" => Relation::Related,
        // Parts, topics and so on
        _ => return None,
    })
}

fn file_of(letter: &str) -> Option<usize> {
    match letter {
        "n" => Some(0),
        "v" => Some(1),
        "a" | "s" => Some(2),
        "r" => Some(3),
        _ => None,
    }
}

/// `domestic_dog` and `galore(ip)`, where the end says where an adjective can be
fn spelled(word: &str) -> String {
    let word = match word.strip_suffix(')').and_then(|w| w.rsplit_once('(')) {
        Some((word, "a" | "p" | "ip")) => word,
        _ => word,
    };
    word.replace('_', " ")
}

fn meaning(line: &str) -> Option<Meaning> {
    let (fields, gloss) = line.split_once('|').unwrap_or((line, ""));
    let mut fields = fields.split_whitespace();
    // The place, the number of a topic, and the part of speech
    fields.nth(2)?;
    let count = usize::from_str_radix(fields.next()?, 16).ok()?;
    let mut words = Vec::new();
    for _ in 0..count {
        words.push(spelled(fields.next()?));
        fields.next()?;
    }
    let count: usize = fields.next()?.parse().ok()?;
    let mut pointers = Vec::new();
    for _ in 0..count {
        let symbol = fields.next()?.to_owned();
        let at = fields.next()?.parse().ok()?;
        let file = file_of(fields.next()?)?;
        let both = u16::from_str_radix(fields.next()?, 16).ok()?;
        let [from, to] = both.to_be_bytes().map(usize::from);
        pointers.push(Pointer {
            symbol,
            at,
            file,
            from,
            to,
        });
    }
    Some(Meaning {
        words,
        pointers,
        gloss: gloss.trim().to_owned(),
    })
}

/// The definition, and the examples after it, which are in quotes
fn split_gloss(gloss: &str) -> (String, Vec<String>) {
    let start = match gloss.starts_with('"') {
        true => Some(0),
        false => gloss.find("; \""),
    };
    let Some(start) = start else {
        return (gloss.to_owned(), Vec::new());
    };
    let text = gloss[..start].trim().to_owned();
    // Every second part is between two quotes. What is after them says who has written that.
    let parts: Vec<&str> = gloss[start..].split('"').collect();
    let mut examples = Vec::new();
    for pair in parts[1..].chunks(2) {
        let after = pair.get(1).map_or("", |a| a.trim_matches([';', ' ']));
        let example = match after.trim_start_matches(['-', '–', ' ']) {
            "" => pair[0].to_owned(),
            who => format!("{} – {who}", pair[0]),
        };
        if !pair[0].trim().is_empty() {
            examples.push(example);
        }
    }
    (text, examples)
}

impl WordNet {
    pub fn open(folder: &Path) -> io::Result<Self> {
        let mut net = Self {
            index: Index::default(),
            words: Vec::new(),
            meanings: Vec::new(),
            irregular: Vec::new(),
        };
        for (number, name) in FILES.iter().enumerate() {
            let path = folder.join(format!("index.{name}"));
            file::each_line(&file::read(&path)?, |at, line| {
                // The license is at the start, with spaces before it.
                let word = line.split(|b| *b == b' ').next().unwrap_or_default();
                let place = Place {
                    file: number as u8,
                    at,
                };
                net.index.add(&key(&String::from_utf8_lossy(word)), place);
            });
            net.words.push(File::open(path)?);
            net.meanings
                .push(File::open(folder.join(format!("data.{name}")))?);
            let mut irregular: HashMap<String, Vec<String>> = HashMap::new();
            // It isn't needed.
            let forms = std::fs::read(folder.join(format!("{name}.exc"))).unwrap_or_default();
            for line in String::from_utf8_lossy(&forms).lines() {
                let mut words = line.split_whitespace().map(key);
                if let Some(form) = words.next() {
                    irregular.entry(form).or_default().extend(words);
                }
            }
            net.irregular.push(irregular);
        }
        net.index.finish();
        Ok(net)
    }

    /// The places of the meanings of a word, the most common one first
    fn places(&self, place: Place) -> io::Result<Vec<u64>> {
        let line = file::line(&self.words[usize::from(place.file)], u64::from(place.at))?;
        let line = Encoding::Utf8.decode(&line);
        let fields: Vec<&str> = line.split_whitespace().collect();
        let count: Option<usize> = fields.get(2).and_then(|c| c.parse().ok());
        let places = count.and_then(|c| fields.get(fields.len().checked_sub(c)?..));
        let places = places.ok_or_else(|| wrong("a word has no meanings"))?;
        let places = places.iter().map(|p| p.parse().ok());
        let places: Option<Vec<u64>> = places.collect();
        places.ok_or_else(|| wrong("a word has no meanings"))
    }

    fn meaning(&self, file: usize, at: u64) -> io::Result<Meaning> {
        let line = file::line(&self.meanings[file], at)?;
        let read = meaning(&Encoding::Utf8.decode(&line));
        read.ok_or_else(|| wrong("a meaning makes no sense"))
    }

    fn sense(&self, meaning: &Meaning, own: usize) -> io::Result<Sense> {
        let (text, examples) = split_gloss(&meaning.gloss);
        let mut sense = Sense {
            text,
            examples,
            ..Sense::default()
        };
        let others = meaning.words.iter().enumerate();
        let others = others.filter(|(i, _)| *i != own);
        sense.add(Relation::Synonyms, others.map(|(_, w)| w.clone()));
        let mut counts: BTreeMap<Relation, usize> = BTreeMap::new();
        for pointer in &meaning.pointers {
            let Some(relation) = relation(&pointer.symbol) else {
                continue;
            };
            if pointer.from != 0 && pointer.from != own + 1 {
                continue;
            }
            let count = counts.entry(relation).or_default();
            *count += 1;
            if *count > MOST {
                continue;
            }
            let other = self.meaning(pointer.file, pointer.at)?;
            let words = match pointer.to {
                0 => other.words,
                to => other.words.into_iter().skip(to - 1).take(1).collect(),
            };
            sense.add(relation, words);
        }
        sense.words.sort_by_key(|(relation, _)| *relation);
        Ok(sense)
    }

    /// All that there is about a word, and how it is written
    fn entry(&self, word: &str, places: &[Place]) -> io::Result<Option<Entry>> {
        let mut written = None;
        let mut groups = Vec::new();
        for place in places {
            let file = usize::from(place.file);
            let mut senses = Vec::new();
            for at in self.places(*place)? {
                let meaning = self.meaning(file, at)?;
                let own = meaning.words.iter().position(|w| key(w) == word);
                if let Some(own) = own {
                    written.get_or_insert_with(|| meaning.words[own].clone());
                }
                senses.push(self.sense(&meaning, own.unwrap_or(usize::MAX - 1))?);
            }
            groups.push(Group {
                class: Class::ALL[file].name().to_owned(),
                senses,
            });
        }
        // What a word mostly is probably has most meanings.
        groups.sort_by_key(|g| std::cmp::Reverse(g.senses.len()));
        Ok((!groups.is_empty()).then(|| Entry {
            word: written.unwrap_or_else(|| word.to_owned()),
            sound: String::new(),
            groups,
        }))
    }

    /// What a word is a form of, as which part of speech
    fn bases(&self, word: &str) -> Vec<(String, Place)> {
        let mut all: Vec<(String, Place)> = Vec::new();
        for (file, class) in Class::ALL.into_iter().enumerate() {
            let irregular = self.irregular[file].get(word).cloned();
            for base in irregular.unwrap_or_else(|| forms::of(word, class)) {
                let places = self.index.find(&base);
                let place = places.into_iter().find(|p| usize::from(p.file) == file);
                if let Some(place) = place.filter(|_| base != word) {
                    all.push((base, place));
                }
            }
        }
        all
    }
}

impl Source for WordNet {
    fn index(&self) -> &Index {
        &self.index
    }

    fn lookup(&self, word: &str) -> io::Result<Vec<Entry>> {
        let word = key(word);
        let mut all = Vec::new();
        all.extend(self.entry(&word, &self.index.find(&word))?);
        let mut bases = self.bases(&word);
        while let Some((base, _)) = bases.first().cloned() {
            let own = bases.iter().filter(|(b, _)| *b == base);
            let places: Vec<Place> = own.map(|(_, place)| *place).collect();
            all.extend(self.entry(&base, &places)?);
            bases.retain(|(b, _)| *b != base);
        }
        Ok(all)
    }

    fn title(&self, word: &str, place: Place) -> Option<String> {
        let at = *self.places(place).ok()?.first()?;
        let meaning = self.meaning(usize::from(place.file), at).ok()?;
        meaning.words.into_iter().find(|w| key(w) == word)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const DATA: [&str; 2] = [
        "03 n 02 dog 0 domestic_dog 0 002 @ {1} n 0000 + {4} a 0101 | a member of the genus Canis; \"the dog barked all night\"; \"dogs!\"- Ana",
        "03 n 01 canine 0 001 ~ {0} n 0000 | a kind of mammal",
    ];

    /// A small one, with `dog`, `canine`, `run`, `doglike` and `Paris`. Its places are right, as they are made here.
    pub fn write(folder: &Path) {
        std::fs::create_dir_all(folder).unwrap();
        let license = "  1 This is free  \n";
        // The adjective is the only line in its file.
        let start = license.len();
        let place = |at: usize| format!("{at:08}");
        // All places have eight digits, so how long a line is doesn't depend on them.
        let long = |line: &str| format!("{} {}\n", place(0), line).len();
        let first = DATA[0].replace("{1}", &place(0)).replace("{4}", &place(0));
        let second = start + long(&first);
        let third = second + long(&DATA[1].replace("{0}", &place(0)));
        let nouns = [
            DATA[0]
                .replace("{1}", &place(second))
                .replace("{4}", &place(start)),
            DATA[1].replace("{0}", &place(start)),
            "15 n 01 Paris 0 000 | the capital of France".to_owned(),
        ];
        let mut data = license.to_owned();
        for (at, line) in [start, second, third].iter().zip(&nouns) {
            assert_eq!(data.len(), *at);
            data += &format!("{} {line}\n", place(*at));
        }
        let index = format!(
            "{license}canine n 1 1 ~ 1 0 {}  \ndog n 1 2 @ + 1 0 {}  \nparis n 1 0 1 0 {}  \n",
            place(second),
            place(start),
            place(third)
        );
        let verb = format!(
            "{license}{} 38 v 01 run 0 000 01 + 01 00 | move fast\n",
            place(start)
        );
        let adj = format!(
            "{license}{} 00 s 01 doglike(p) 0 000 | like a dog\n",
            place(start)
        );
        let files = [
            ("index.noun", index),
            ("data.noun", data),
            ("noun.exc", String::new()),
            (
                "index.verb",
                format!("{license}run v 1 0 1 0 {}  \n", place(start)),
            ),
            ("data.verb", verb),
            ("verb.exc", "ran run\nrunning run\n".to_owned()),
            (
                "index.adj",
                format!("{license}doglike a 1 0 1 0 {}  \n", place(start)),
            ),
            ("data.adj", adj),
            ("index.adv", license.to_owned()),
            ("data.adv", license.to_owned()),
        ];
        for (name, text) in files {
            std::fs::write(folder.join(name), text).unwrap();
        }
    }

    #[test]
    fn words_and_their_forms() {
        let folder = std::env::temp_dir().join(format!("byo-wordnet-{}", std::process::id()));
        write(&folder);
        let net = WordNet::open(&folder).unwrap();
        let dogs = net.lookup("Dogs").unwrap();
        assert_eq!(dogs.len(), 1);
        assert_eq!((&*dogs[0].word, dogs[0].groups.len()), ("dog", 1));
        assert_eq!(dogs[0].groups[0].class, "noun");
        let sense = &dogs[0].groups[0].senses[0];
        assert_eq!(sense.text, "a member of the genus Canis");
        assert_eq!(sense.examples, ["the dog barked all night", "dogs! – Ana"]);
        let words = [
            (Relation::Synonyms, vec!["domestic dog".to_owned()]),
            (Relation::Broader, vec!["canine".to_owned()]),
            (Relation::Related, vec!["doglike".to_owned()]),
        ];
        assert_eq!(sense.words, words);
        // What is related to `dog` isn't to `domestic dog`, which has no line of its own here.
        assert!(net.lookup("domestic dog").unwrap().is_empty());
        let running = net.lookup("running").unwrap();
        assert_eq!(running[0].word, "run");
        assert_eq!(running[0].groups[0].senses[0].text, "move fast");
        assert_eq!(net.lookup("paris").unwrap()[0].word, "Paris");
        assert!(net.lookup("cat").unwrap().is_empty());
        // The license has no words.
        assert!(net.index().starting("1", 9).is_empty());
        let place = net.index().find("paris")[0];
        assert_eq!(net.title("paris", place).as_deref(), Some("Paris"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn glosses() {
        let all = |gloss: &str| {
            let (text, examples) = split_gloss(gloss);
            (text, examples.join("|"))
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(all("a thing; or two"), pair("a thing; or two", ""));
        assert_eq!(all("x; \"a b\"; \"c\""), pair("x", "a b|c"));
        assert_eq!(all("\"a\""), pair("", "a"));
    }

    #[test]
    fn lines_that_make_no_sense() {
        assert_eq!(meaning(""), None);
        assert_eq!(meaning("0000 03 n 02 dog 0"), None);
        assert_eq!(meaning("0000 03 n 01 dog 0 001 @ x n 0000 | a"), None);
        assert_eq!(spelled("galore(ip)"), "galore");
        assert_eq!(spelled("a_(b)"), "a (b)");
    }
}
