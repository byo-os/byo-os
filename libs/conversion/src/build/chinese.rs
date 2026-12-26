//! From the words of the pinyin input method of Android, those of jieba, the readings of pypinyin and the conversions of
//! OpenCC. How words follow each other is from open-gram, in a file of its own.

use crate::{Pool, lines, read, write};
use byo_conversion::chinese::layout::*;
use byo_conversion::format::{Writer, write_keys};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader, Error, Result};
use std::path::Path;

/// Sounds such as `m` and `hng`, which would make abbreviations ambiguous. Their characters have other readings, too.
const NOT_SYLLABLES: [&str; 5] = ["m", "n", "ng", "hm", "hng"];
/// Words of jieba that it has seen less often are mostly names and mistakes.
const LEAST_COUNT: f64 = 5.0;
/// Its texts are special, so its words are likely to be less common elsewhere.
const JIEBA_WEIGHT: f64 = 0.3;
const RARE: f64 = 2e-9;
const NAT: f64 = 500.0;

fn cost(probability: f64) -> u16 {
    (-probability.max(1e-30).ln() * NAT)
        .round()
        .clamp(0.0, 65535.0) as u16
}

struct Word {
    probability: f64,
    /// Syllables, and which part of the uses has them
    readings: Vec<(Vec<String>, f64)>,
}

struct Readings {
    /// Syllables with tones, the usual one first
    characters: HashMap<char, Vec<(String, u8)>>,
    phrases: HashMap<String, Vec<(String, u8)>>,
    /// Only for traditional characters, see `taiwan.txt`
    taiwan: HashMap<char, (String, u8)>,
}

pub fn build(from: &Path, to: &Path) -> Result<()> {
    let mut readings = readings(from)?;
    let words = words(from, &readings)?;
    let syllables: Vec<String> = words
        .values()
        .flat_map(|word| &word.readings)
        .flat_map(|(syllables, _)| syllables.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    // What sentences begin after is the first, and isn't a word.
    let numbers: HashMap<&str, u32> = std::iter::once("，")
        .chain(words.keys().map(String::as_str))
        .zip(0..)
        .collect();
    println!("{} words, {} syllables", words.len(), syllables.len());

    let simplified = words.iter().map(|(text, word)| Entry {
        text: text.clone(),
        number: numbers[text.as_str()],
        word,
        share: 0,
        readings: None,
    });
    let simplified = sections(simplified.collect(), &syllables, &readings)?;
    readings.taiwan = lines(include_str!("taiwan.txt"))
        .filter_map(|line| {
            let (char, name) = line.split_once(' ')?;
            let tone = name.bytes().last()? - b'0';
            Some((
                char.chars().next()?,
                (name[..name.len() - 1].to_owned(), tone),
            ))
        })
        .collect();
    let traditional = sections(
        traditional(from, &words, &numbers, &readings)?,
        &syllables,
        &readings,
    )?;
    let mut stamp = 0x811c_9dc5u32;
    for text in words.keys() {
        for byte in text.bytes() {
            stamp = (stamp ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        }
    }
    for (name, sections) in [(SIMPLIFIED, simplified), (TRADITIONAL, traditional)] {
        let file = Writer {
            kind: *KIND,
            stamp,
            sections,
        };
        write(to, name, &file.finish())?;
    }
    let model = from.join("open-gram/lm_sc.3gm.arpa");
    if model.exists() {
        let file = Writer {
            kind: *PAIRS_KIND,
            stamp,
            sections: pairs(&model, &numbers)?,
        };
        write(to, PAIRS, &file.finish())?;
    }
    Ok(())
}

// Readings

/// The strings of a JSON file that has nothing else: the names of its object, and what is in each, at its depth in arrays.
fn strings(json: &str, mut found: impl FnMut(&str, Option<usize>)) {
    let mut depth = 0;
    let mut parts = json.split('"');
    let mut between = parts.next().unwrap_or("");
    while let (Some(text), Some(after)) = (parts.next(), parts.next()) {
        depth += between.matches('[').count();
        depth -= between.matches(']').count().min(depth);
        let is_name = after.trim_start().starts_with(':');
        found(text, (!is_name).then_some(depth));
        between = after;
    }
}

/// `nǚ` is `nv` and 3.
fn plain(syllable: &str) -> (String, u8) {
    const MARKS: [(&str, char); 7] = [
        ("āáǎà", 'a'),
        ("ēéěè", 'e'),
        ("īíǐì", 'i'),
        ("ōóǒò", 'o'),
        ("ūúǔù", 'u'),
        ("ǖǘǚǜü", 'v'),
        ("ńňǹ", 'n'),
    ];
    let mut tone = 5;
    let mut out = String::new();
    for char in syllable.trim().chars() {
        match MARKS.iter().find_map(|(marks, letter)| {
            Some((marks.chars().position(|mark| mark == char)?, *letter))
        }) {
            Some((index, 'n')) => {
                tone = index as u8 + 2;
                out.push('n');
            }
            Some((index, letter)) => {
                if index < 4 {
                    tone = index as u8 + 1;
                }
                out.push(letter);
            }
            None => out.push(char),
        }
    }
    let out = match out.as_str() {
        "lve" => "lue".into(),
        "nve" => "nue".into(),
        _ => out,
    };
    (out, tone)
}

fn is_syllable(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| byte.is_ascii_lowercase())
        && !NOT_SYLLABLES.contains(&name)
}

fn readings(from: &Path) -> Result<Readings> {
    let mut characters = HashMap::new();
    let mut name = None;
    strings(
        &read(from.join("pypinyin/pypinyin/pinyin_dict.json"))?,
        |text, depth| {
            if depth.is_none() {
                name = text.parse().ok().and_then(char::from_u32);
            } else if let Some(name) = name {
                let list: Vec<_> = text
                    .split(',')
                    .map(plain)
                    .filter(|(name, _)| is_syllable(name))
                    .collect();
                characters.insert(name, list);
            }
        },
    );
    let mut phrases: HashMap<String, Vec<(String, u8)>> = HashMap::new();
    let mut name = String::new();
    // Each syllable has a list, but only a few have more than one in it.
    strings(
        &read(from.join("pypinyin/pypinyin/phrases_dict.json"))?,
        |text, depth| {
            if depth.is_none() {
                name = text.to_owned();
            } else {
                phrases.entry(name.clone()).or_default().push(plain(text));
            }
        },
    );
    phrases.retain(|text, syllables| {
        text.chars().count() == syllables.len()
            && syllables.iter().all(|(name, _)| is_syllable(name))
    });
    Ok(Readings {
        characters,
        phrases,
        taiwan: HashMap::new(),
    })
}

impl Readings {
    /// What a word is read like: as the phrases that it consists of, the longest first, or else as its characters.
    fn of(&self, text: &str) -> Option<Vec<String>> {
        let chars: Vec<char> = text.chars().collect();
        let mut out = Vec::new();
        while out.len() < chars.len() {
            let rest = &chars[out.len()..];
            let phrase = (2..=rest.len())
                .rev()
                .find_map(|length| self.phrases.get(&rest[..length].iter().collect::<String>()));
            match phrase {
                Some(phrase) => out.extend(phrase.iter().map(|(name, _)| name.clone())),
                None => out.push(self.characters.get(&rest[0])?.first()?.0.clone()),
            }
        }
        Some(out)
    }

    /// The syllables of a word if they are others in Taiwan, not only their tones.
    fn in_taiwan(&self, text: &str, names: &[String]) -> Option<Vec<String>> {
        let others: Vec<String> = text
            .chars()
            .zip(names)
            .map(|(char, name)| {
                self.taiwan
                    .get(&char)
                    .map_or(name, |(other, _)| other)
                    .clone()
            })
            .collect();
        (others != names).then_some(others)
    }

    /// The tones of a character with a reading, as they are in the file.
    fn tones(&self, char: char, syllable: &str, usual: Option<u8>) -> u8 {
        let mut all: Vec<u8> = self
            .characters
            .get(&char)
            .into_iter()
            .flatten()
            .filter(|(name, _)| name == syllable)
            .map(|(_, tone)| *tone)
            .collect();
        let taiwan = self.taiwan.get(&char).filter(|(name, _)| name == syllable);
        all.extend(taiwan.map(|(_, tone)| *tone));
        if let Some(usual) = usual {
            all.insert(0, usual);
        }
        let first = all.first().copied().unwrap_or(0);
        all.iter().fold(first, |bits, tone| bits | 1 << (tone + 2))
    }
}

// Words

fn is_hanzi(char: char) -> bool {
    matches!(char, '\u{3400}'..='\u{9fff}' | '〇' | '\u{20000}'..='\u{3ffff}')
}

fn words(from: &Path, readings: &Readings) -> Result<BTreeMap<String, Word>> {
    let mut words: BTreeMap<String, Word> = BTreeMap::new();
    // Android: a word, how often it is used, whether it is rare, and its syllables. In UTF-16.
    let path = from.join("android/rawdict_utf16_65105_freq.txt");
    let bytes = std::fs::read(&path)
        .map_err(|error| Error::new(error.kind(), format!("{}: {error}", path.display())))?;
    let units: Vec<u16> = bytes
        .as_chunks()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .collect();
    let text = String::from_utf16_lossy(&units);
    let mut total = 0.0;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let mut fields = line.split_whitespace();
        let (Some(text), Some(count), Some(_)) = (
            fields.next(),
            fields.next().and_then(|count| count.parse::<f64>().ok()),
            fields.next(),
        ) else {
            continue;
        };
        let syllables: Vec<String> = fields.map(|name| plain(name).0).collect();
        if syllables.len() != text.chars().count()
            || !text.chars().all(is_hanzi)
            || !syllables.iter().all(|name| is_syllable(name))
        {
            continue;
        }
        total += count;
        let word = words.entry(text.to_owned()).or_insert(Word {
            probability: 0.0,
            readings: Vec::new(),
        });
        word.probability += count;
        word.readings.push((syllables, count));
    }
    for word in words.values_mut() {
        for (_, share) in &mut word.readings {
            *share /= word.probability;
        }
        word.probability = (word.probability / total).max(RARE);
    }
    // Others, with the readings of their characters
    let mut others: BTreeMap<String, f64> = BTreeMap::new();
    let text = read(from.join("jieba/dict.txt"))?;
    let counts: Vec<(&str, f64)> = text
        .lines()
        .filter_map(|line| {
            let mut fields = line.split(' ');
            Some((fields.next()?, fields.next()?.parse().ok()?))
        })
        .collect();
    let total: f64 = counts.iter().map(|(_, count)| count).sum();
    for (text, count) in counts {
        if count >= LEAST_COUNT {
            others.insert(text.to_owned(), count * JIEBA_WEIGHT / total);
        }
    }
    // A part of the uses for each group of `words.txt`
    let mut group = 1e-4;
    for line in include_str!("words.txt").lines() {
        if line.starts_with('#') {
            group /= 5.0;
        }
        for text in line.split(' ').filter(|_| !line.starts_with('#')) {
            let probability = others.entry(text.to_owned()).or_insert(group);
            *probability = probability.max(group);
        }
    }
    for text in readings.phrases.keys() {
        others.entry(text.clone()).or_insert(RARE);
    }
    for char in ('\u{4e00}'..='\u{9fa5}').chain(['〇']) {
        others.entry(char.into()).or_insert(RARE);
    }
    for (text, probability) in others {
        if words.contains_key(&text) || text.chars().count() > 12 || !text.chars().all(is_hanzi) {
            continue;
        }
        if let Some(syllables) = readings.of(&text) {
            words.insert(
                text,
                Word {
                    probability: probability.max(RARE),
                    readings: vec![(syllables, 1.0)],
                },
            );
        }
    }
    // Rare readings of characters
    for (text, word) in &mut words {
        let mut chars = text.chars();
        let (Some(char), None) = (chars.next(), chars.next()) else {
            continue;
        };
        for (name, _) in readings.characters.get(&char).into_iter().flatten() {
            if word.readings.iter().all(|(known, _)| known[0] != *name) {
                word.readings.push((vec![name.clone()], 0.0005));
            }
        }
    }
    Ok(words)
}

struct Entry<'a> {
    text: String,
    number: u32,
    word: &'a Word,
    /// What this way to write it costs
    share: u16,
    /// If they are others than those of the word
    readings: Option<Vec<String>>,
}

/// The same words in traditional characters, for Taiwan.
fn traditional<'a>(
    from: &Path,
    words: &'a BTreeMap<String, Word>,
    numbers: &HashMap<&str, u32>,
    readings: &Readings,
) -> Result<Vec<Entry<'a>>> {
    /// For the second and other ways to write something
    const OTHER: u16 = 900;
    /// For words that are used instead in Taiwan
    const LOCAL: u16 = 1200;
    let table = |name: &str| -> Result<HashMap<String, Vec<String>>> {
        Ok(
            lines(&read(from.join("opencc/opencc/dictionary").join(name))?)
                .filter_map(|line| {
                    let (from, to) = line.split_once('\t')?;
                    Some((from.to_owned(), to.split(' ').map(str::to_owned).collect()))
                })
                .collect(),
        )
    };
    let characters = table("STCharacters.txt")?;
    let phrases = table("STPhrases.txt")?;
    let variants = table("TWVariants.txt")?;
    let local = table("TWPhrases.txt")?;
    let first =
        |table: &HashMap<String, Vec<String>>, char: char| match table.get(&char.to_string()) {
            Some(list) => list[0].clone(),
            None => char.to_string(),
        };
    let mut out = Vec::new();
    for (text, word) in words {
        let options = match phrases.get(text).or_else(|| characters.get(text)) {
            Some(options) => options.clone(),
            None => {
                let chars: Vec<char> = text.chars().collect();
                let mut whole = String::new();
                let mut at = 0;
                while at < chars.len() {
                    let phrase = (2..=chars.len() - at).rev().find_map(|length| {
                        let part: String = chars[at..at + length].iter().collect();
                        Some((length, phrases.get(&part)?))
                    });
                    match phrase {
                        Some((length, options)) => {
                            whole += &options[0];
                            at += length;
                        }
                        None => {
                            whole += &first(&characters, chars[at]);
                            at += 1;
                        }
                    }
                }
                vec![whole]
            }
        };
        let mut seen = BTreeSet::new();
        for option in options {
            let mut add = |entry: Entry<'a>| {
                // What is written as in the People's Republic only with other characters keeps its syllables.
                if entry.text.chars().count() == text.chars().count() || entry.readings.is_some() {
                    out.push(entry);
                }
            };
            // 臺 is in the standard, but most people write 台.
            let written: String = option
                .chars()
                .map(|char| match char {
                    '台' | '臺' => "台".to_owned(),
                    _ => first(&variants, char),
                })
                .collect();
            if !seen.insert(written.clone()) {
                continue;
            }
            if written.contains('台') {
                add(Entry {
                    text: written.replace('台', "臺"),
                    number: numbers[text.as_str()],
                    word,
                    share: OTHER,
                    readings: None,
                });
            }
            let share = if seen.len() == 1 { 0 } else { OTHER };
            for other in local.get(&option).into_iter().flatten() {
                if let Some(syllables) = readings.of(other) {
                    add(Entry {
                        text: other.clone(),
                        number: numbers[text.as_str()],
                        word,
                        share: share + LOCAL,
                        readings: Some(syllables),
                    });
                }
            }
            add(Entry {
                text: written,
                number: numbers[text.as_str()],
                word,
                share,
                readings: None,
            });
        }
    }
    Ok(out)
}

fn sections(
    entries: Vec<Entry>,
    syllables: &[String],
    readings: &Readings,
) -> Result<Vec<Vec<u8>>> {
    struct Line<'a> {
        cost: u16,
        share: u16,
        entry: &'a Entry<'a>,
    }
    let mut sorted: BTreeMap<Vec<u16>, Vec<Line>> = BTreeMap::new();
    for entry in &entries {
        let own = entry.readings.iter().map(|names| (names, 1.0));
        let usual = entry
            .word
            .readings
            .iter()
            .map(|(names, share)| (names, *share));
        let mut list: Vec<(&Vec<String>, f64)> = match entry.readings {
            Some(_) => own.collect(),
            None => usual.collect(),
        };
        let others = list
            .first()
            .and_then(|(names, _)| readings.in_taiwan(&entry.text, names));
        // One character is rarely read like that by itself.
        let part = if entry.text.chars().nth(1).is_some() {
            0.3
        } else {
            0.02
        };
        list.extend(others.iter().map(|names| (names, part)));
        for (names, part) in list {
            let Some(key) = names
                .iter()
                .map(|name| Some(syllables.binary_search(name).ok()? as u16 + 1))
                .collect::<Option<Vec<u16>>>()
            else {
                continue;
            };
            let list = sorted.entry(key).or_default();
            let line = Line {
                cost: cost(entry.word.probability),
                share: entry.share.saturating_add(cost(part)),
                entry,
            };
            // Two simplified words can be the same one.
            match list.iter_mut().find(|other| other.entry.text == entry.text) {
                Some(other) => {
                    if other.cost.saturating_add(other.share) > line.cost.saturating_add(line.share)
                    {
                        *other = line;
                    }
                }
                None => list.push(line),
            }
        }
    }
    let mut out = vec![Vec::new(); 6];
    let mut pool = Pool::default();
    let mut count = 0u32;
    for (key, list) in &mut sorted {
        list.sort_by_key(|line| line.cost.saturating_add(line.share));
        out[FIRST].extend_from_slice(&count.to_le_bytes());
        for line in list {
            let phrase = readings.phrases.get(&line.entry.text);
            let tones: Vec<u8> = line
                .entry
                .text
                .chars()
                .zip(key)
                .enumerate()
                .map(|(index, (char, symbol))| {
                    let name = &syllables[usize::from(*symbol) - 1];
                    let usual = phrase
                        .and_then(|phrase| phrase.get(index))
                        .filter(|(known, _)| known == name)
                        .map(|(_, tone)| *tone);
                    readings.tones(char, name, usual)
                })
                .collect();
            let Some(place) = pool.add(&line.entry.text, &tones) else {
                continue;
            };
            for number in [line.cost, line.share] {
                out[WORDS].extend_from_slice(&number.to_le_bytes());
            }
            for number in [place, line.entry.number] {
                out[WORDS].extend_from_slice(&number.to_le_bytes());
            }
            count += 1;
        }
    }
    out[FIRST].extend_from_slice(&count.to_le_bytes());
    [out[KEY_OFFSETS], out[KEY_SYMBOLS]] = write_keys(sorted.keys().map(Vec::as_slice), 2);
    out[TEXTS] = pool.bytes;
    out[SYLLABLES] = syllables.join("\n").into_bytes();
    Ok(out)
}

// Pairs

/// The file has lines with 1, 2 or 3 words, their probability, and a factor for what isn't known to follow them.
fn pairs(path: &Path, numbers: &HashMap<&str, u32>) -> Result<Vec<Vec<u8>>> {
    /// Pairs that are hardly more likely than their words are left out.
    const LEAST_DIFFERENCE: f64 = 0.7;
    let mut index = vec![NONE; numbers.len()];
    let mut known: HashMap<String, u32> = HashMap::new();
    let mut single: Vec<(f64, f64)> = Vec::new();
    let mut pairs: Vec<Vec<u32>> = Vec::new();
    let mut order = 0;
    for line in BufReader::new(File::open(path)?).lines() {
        let line = line?;
        if line.starts_with('\\') {
            order += 1;
            if order > 3 {
                break;
            }
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        let number = |text: &str| text.parse::<f64>().map_err(Error::other);
        match fields.as_slice() {
            [text, probability, factor] if order == 2 => {
                if let Some(word) = numbers.get(text) {
                    index[*word as usize] = single.len() as u32;
                    known.insert((*text).to_owned(), single.len() as u32);
                    single.push((number(probability)?, number(factor)?));
                }
            }
            [before, text, probability, _] if order == 3 => {
                let (Some(&before), Some(&word)) = (known.get(*before), known.get(*text)) else {
                    continue;
                };
                pairs.resize(single.len(), Vec::new());
                let probability = number(probability)?;
                let otherwise = single[before as usize].1 * single[word as usize].0;
                if (probability / otherwise).ln().abs() < LEAST_DIFFERENCE {
                    continue;
                }
                let steps = (i32::from(cost(probability)) + PAIR_STEP / 2) / PAIR_STEP;
                let steps = steps.min((1 << PAIR_COST_BITS) - 1) as u32;
                pairs[before as usize].push(word << PAIR_COST_BITS | steps);
            }
            _ => {}
        }
    }
    if single.len() >= 1 << (24 - PAIR_COST_BITS) {
        return Err(Error::other("there are too many words for the pairs"));
    }
    let mut out = vec![Vec::new(); 4];
    for index in index {
        out[INDEX].extend_from_slice(&index.to_le_bytes());
    }
    for (probability, factor) in single {
        out[SINGLE].extend_from_slice(&cost(probability).to_le_bytes());
        let factor = (-factor.max(1e-9).ln() * NAT)
            .round()
            .clamp(-32768.0, 32767.0) as i16;
        out[SINGLE].extend_from_slice(&factor.to_le_bytes());
    }
    let mut count = 0u32;
    out[PAIR_FIRST].extend_from_slice(&count.to_le_bytes());
    for list in &mut pairs {
        list.sort_unstable();
        count += list.len() as u32;
        out[PAIR_FIRST].extend_from_slice(&count.to_le_bytes());
        for pair in list {
            out[PAIR].extend_from_slice(&pair.to_le_bytes()[..3]);
        }
    }
    println!("{count} pairs of {} words", known.len());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syllables_without_marks() {
        assert_eq!(plain("nǚ"), ("nv".into(), 3));
        assert_eq!(plain("lüè"), ("lue".into(), 4));
        assert_eq!(plain("men"), ("men".into(), 5));
        assert_eq!(plain("zhōng"), ("zhong".into(), 1));
    }

    #[test]
    fn strings_of_json() {
        let mut found = Vec::new();
        strings(
            "{\n\"a\": [[\"b\"],[\"c\", \"d\"]],\n\"e\": \"f\"}",
            |text, depth| {
                found.push((text.to_owned(), depth));
            },
        );
        let expected = [
            ("a", None),
            ("b", Some(2)),
            ("c", Some(2)),
            ("d", Some(2)),
            ("e", None),
            ("f", Some(0)),
        ];
        assert_eq!(
            found,
            expected.map(|(text, depth)| (text.to_owned(), depth))
        );
    }
}
