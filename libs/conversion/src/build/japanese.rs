//! From the dictionary of Mozc, whose files are described in its `src/data/dictionary_oss`.

use crate::{Pool, lines, read, write};
use byo_conversion::format::{Writer, pack, write_keys};
use byo_conversion::japanese::layout::*;
use byo_conversion::kana;
use std::collections::BTreeMap;
use std::io::{Error, Result};
use std::path::Path;

pub fn build(from: &Path, to: &Path) -> Result<()> {
    let data = from.join("src/data");
    let kinds: Vec<String> = lines(&read(data.join("dictionary_oss/id.def"))?)
        .filter_map(|line| Some(line.split_once(' ')?.1.to_owned()))
        .collect();
    let mut sections = vec![Vec::new(); 13];
    words(&data, kinds.len(), &mut sections)?;
    sections[CONNECTIONS] = connections(&data, kinds.len())?;
    sections[BOUNDARIES] = boundaries(
        &(OUR_RULES.to_owned() + &read(data.join("rules/segmenter.def"))?),
        &kinds,
    );
    sections[KINDS] = penalties(&read(data.join("rules/boundary.def"))?, &kinds);
    let find = |name: &str| {
        kinds
            .iter()
            .position(|kind| kind.starts_with(name))
            .map(|kind| kind as u16)
            .ok_or_else(|| Error::other(format!("there is no {name} in id.def")))
    };
    for number in [
        kinds.len() as u16,
        find("名詞,サ変接続")?,
        find("名詞,数,アラビア数字")?,
    ] {
        sections[META].extend_from_slice(&number.to_le_bytes());
    }
    more(&data, &mut sections)?;
    let file = Writer {
        kind: *KIND,
        stamp: 0,
        sections,
    };
    write(to, FILE, &file.finish())
}

fn symbols(reading: &str) -> Option<Vec<u16>> {
    let symbols: Vec<u16> = reading.chars().map(symbol).collect();
    (!symbols.is_empty() && !symbols.contains(&0)).then_some(symbols)
}

struct Word {
    left: u16,
    right: u16,
    cost: u16,
    text: String,
}

fn words(data: &Path, kinds: usize, sections: &mut [Vec<u8>]) -> Result<()> {
    let mut readings: BTreeMap<Vec<u16>, (String, Vec<Word>)> = BTreeMap::new();
    let mut add = |reading: &str, word: Word| {
        if let Some(symbols) = symbols(reading)
            && usize::from(word.left.max(word.right)) < kinds
        {
            let list = &mut readings
                .entry(symbols)
                .or_insert_with(|| (kana::to_hiragana(reading), Vec::new()))
                .1;
            match list.iter_mut().find(|other| {
                (other.left, other.right, &other.text) == (word.left, word.right, &word.text)
            }) {
                Some(other) => other.cost = other.cost.min(word.cost),
                None => list.push(word),
            }
        }
    };
    let additions = read(data.join("dictionary_oss/aux_dictionary.tsv"))?;
    let additions: Vec<Vec<&str>> = lines(&additions)
        .map(|line| line.split('\t').collect())
        .collect();
    for part in 0..10 {
        for line in read(data.join(format!("dictionary_oss/dictionary{part:02}.txt")))?.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            // Those with a sixth field are wrong ways to write something, to correct them.
            let &[reading, left, right, cost, text] = fields.as_slice() else {
                continue;
            };
            let (Ok(left), Ok(right), Ok(cost)) =
                (left.parse(), right.parse(), cost.parse::<i32>())
            else {
                continue;
            };
            let word = |text: &str, cost: i32| Word {
                left,
                right,
                cost: cost.clamp(0, i32::from(u16::MAX)) as u16,
                text: text.to_owned(),
            };
            add(reading, word(text, cost));
            // Words that are like another one
            for addition in &additions {
                if let &[new_reading, new_text, like_reading, like_text, more, ..] =
                    addition.as_slice()
                    && (like_reading, like_text) == (reading, text)
                {
                    add(
                        new_reading,
                        word(new_text, cost + more.trim().parse().unwrap_or(0)),
                    );
                }
            }
        }
    }
    let mut pool = Pool::default();
    let mut count = 0u32;
    for (reading, list) in readings.values_mut() {
        list.sort_by_key(|word| word.cost);
        sections[FIRST].extend_from_slice(&count.to_le_bytes());
        for word in list {
            let text = if word.text == *reading {
                SAME
            } else if word.text == kana::to_katakana(reading) {
                KATAKANA
            } else if let Some(place) = pool.add(&word.text, &[]) {
                place
            } else {
                continue;
            };
            for number in [word.left, word.right, word.cost] {
                sections[WORDS].extend_from_slice(&number.to_le_bytes());
            }
            sections[WORDS].extend_from_slice(&text.to_le_bytes());
            count += 1;
        }
    }
    sections[FIRST].extend_from_slice(&count.to_le_bytes());
    [sections[KEY_OFFSETS], sections[KEY_SYMBOLS]] =
        write_keys(readings.keys().map(Vec::as_slice), 1);
    sections[TEXTS] = pool.bytes;
    println!("{} readings, {count} words", readings.len());
    Ok(())
}

fn connections(data: &Path, kinds: usize) -> Result<Vec<u8>> {
    let text = read(data.join("dictionary_oss/connection_single_column.txt"))?;
    let mut numbers = text
        .lines()
        .map(|line| line.trim().parse::<i32>().unwrap_or(0));
    let size = numbers.next().unwrap_or(0) as usize;
    let out: Vec<u8> = numbers
        .flat_map(|cost| (cost.clamp(0, i32::from(u16::MAX)) as u16).to_le_bytes())
        .collect();
    if size != kinds || out.len() != size * size * 2 {
        return Err(Error::other("the connections don't fit to id.def"));
    }
    Ok(out)
}

/// `名詞,(一般|固有名詞),*,名`: a list of fields, of which the first ones have to fit. The files use this as regular
/// expressions, but nothing else of them.
struct Pattern<'a> {
    fields: Vec<Vec<&'a str>>,
    /// Whether the last field only has to begin like this
    open: bool,
}

impl<'a> Pattern<'a> {
    fn new(text: &'a str, open: bool) -> Pattern<'a> {
        let is_closed = text.ends_with('$') || text.ends_with(',');
        let text = text.trim_start_matches('^').trim_end_matches(['$', ',']);
        Pattern {
            fields: text
                .split(',')
                .map(|field| field.trim_matches(['(', ')']).split('|').collect())
                .collect(),
            open: open && !is_closed,
        }
    }

    fn fits(&self, kind: &str) -> bool {
        let mut fields = kind.split(',');
        let last = self.fields.len() - 1;
        self.fields.iter().enumerate().all(|(index, options)| {
            fields.next().is_some_and(|field| {
                options.iter().any(|&option| {
                    option == "*"
                        || option == field
                        || self.open && index == last && field.starts_with(option)
                })
            })
        })
    }
}

/// Numbers stay together with what is counted. Mozc does that later.
const OUR_RULES: &str = "名詞,数 名詞,接尾,助数詞 false\n";

/// Where segments end: the first rule that fits to both sides says it.
fn boundaries(rules: &str, kinds: &[String]) -> Vec<u8> {
    let rules: Vec<(Vec<bool>, Vec<bool>, bool)> = lines(rules)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let mut side = || {
                let pattern = Pattern::new(fields.next()?, true);
                Some(kinds.iter().map(|kind| pattern.fits(kind)).collect())
            };
            Some((side()?, side()?, fields.next()? == "true"))
        })
        .collect();
    let mut out = vec![0; (kinds.len() * kinds.len()).div_ceil(8)];
    for right in 0..kinds.len() {
        let rules: Vec<_> = rules.iter().filter(|rule| rule.0[right]).collect();
        for left in 0..kinds.len() {
            if rules
                .iter()
                .find(|rule| rule.1[left])
                .is_none_or(|rule| rule.2)
            {
                let at = right * kinds.len() + left;
                out[at / 8] |= 1 << (at % 8);
            }
        }
    }
    out
}

/// What it costs if a sentence begins or ends with something that rarely does.
fn penalties(rules: &str, kinds: &[String]) -> Vec<u8> {
    let rules: Vec<(&str, Pattern, u16)> = lines(rules)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let side = fields.next()?;
            let pattern = Pattern::new(fields.next()?, false);
            Some((side, pattern, fields.next()?.parse().ok()?))
        })
        .collect();
    let function: Vec<Pattern> = [
        "助詞",
        "助動詞",
        "(動詞|名詞|形容詞),非自立",
        "(動詞|名詞|形容詞),接尾",
    ]
    .iter()
    .map(|pattern| Pattern::new(pattern, false))
    .collect();
    let mut out = Vec::new();
    for kind in kinds {
        for side in ["PREFIX", "SUFFIX"] {
            let cost = rules
                .iter()
                .find(|rule| rule.0 == side && rule.1.fits(kind))
                .map_or(0, |rule| rule.2);
            out.extend_from_slice(&cost.to_le_bytes());
        }
        let flags = match function.iter().any(|pattern| pattern.fits(kind)) {
            true => FUNCTION,
            false => 0,
        };
        out.extend_from_slice(&flags.to_le_bytes());
    }
    out
}

/// Single kanji for each of their readings, and signs by their names.
fn more(data: &Path, sections: &mut [Vec<u8>]) -> Result<()> {
    let mut readings: BTreeMap<Vec<u16>, Vec<(String, String)>> = BTreeMap::new();
    for line in lines(&read(data.join("symbol/symbol.tsv"))?).skip(1) {
        let fields: Vec<&str> = line.split('\t').collect();
        let &[_, sign, names, ref rest @ ..] = fields.as_slice() else {
            continue;
        };
        for name in names.split_whitespace() {
            if let Some(symbols) = symbols(name) {
                let note = rest.first().copied().unwrap_or("").to_owned();
                readings
                    .entry(symbols)
                    .or_default()
                    .push((sign.to_owned(), note));
            }
        }
    }
    for line in lines(&read(data.join("single_kanji/single_kanji.tsv"))?) {
        if let Some((reading, kanji)) = line.split_once('\t')
            && let Some(symbols) = symbols(reading)
        {
            let list = readings.entry(symbols).or_default();
            list.extend(clusters(kanji).map(|kanji| (kanji, "単漢字".to_owned())));
        }
    }
    let mut texts = Vec::new();
    for list in readings.values() {
        sections[MORE_FIRST].extend_from_slice(&(texts.len() as u32).to_le_bytes());
        for (text, note) in list {
            if text.len() < 256 && note.len() < 256 {
                pack(&mut texts, text);
                pack(&mut texts, note);
            }
        }
    }
    sections[MORE_FIRST].extend_from_slice(&(texts.len() as u32).to_le_bytes());
    [sections[MORE_OFFSETS], sections[MORE_SYMBOLS]] =
        write_keys(readings.keys().map(Vec::as_slice), 1);
    sections[MORE_TEXTS] = texts;
    Ok(())
}

/// Characters with the selectors of variants that belong to them.
fn clusters(text: &str) -> impl Iterator<Item = String> {
    let mut out: Vec<String> = Vec::new();
    for char in text.chars() {
        match out.last_mut() {
            Some(last) if matches!(char, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}') => {
                last.push(char)
            }
            _ => out.push(char.into()),
        }
    }
    out.into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        let kind = "名詞,固有名詞,人名,名,*,*,*";
        assert!(Pattern::new("^名詞", true).fits(kind));
        assert!(Pattern::new("名詞,(一般|固有名詞),*", true).fits(kind));
        assert!(!Pattern::new("名詞,一般", true).fits(kind));
        // Only the last field of some rules may go on.
        assert!(Pattern::new("名詞,固有", true).fits(kind));
        assert!(!Pattern::new("名詞,固有", false).fits(kind));
        assert!(!Pattern::new("名詞,(一般|固有)$", true).fits(kind));
        assert!(!Pattern::new("名詞,固有,", true).fits(kind));
    }

    #[test]
    fn rules_are_used_in_order() {
        let kinds = ["名詞,一般".to_owned(), "助詞,格助詞".to_owned()];
        let bits = boundaries("# x\n* ^助詞 false\n* * true\n", &kinds);
        assert_eq!(bits, [0b0101]);
        let costs = penalties("PREFIX 助詞 3000\nSUFFIX 名詞,一般 5\n", &kinds);
        assert_eq!(costs.len(), 12);
        assert_eq!(costs[2..4], 5u16.to_le_bytes());
        assert_eq!(costs[6..8], 3000u16.to_le_bytes());
        assert_eq!(costs[10..12], FUNCTION.to_le_bytes());
    }
}
