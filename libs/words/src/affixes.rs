//! All words that a dictionary of Hunspell stands for. It has stems with letters for the rules that make other forms of them.

use std::collections::{HashMap, HashSet};

/// How many forms there can be together, as some languages have thousands for each word
const MOST: usize = 350_000;
const MOST_OF_ONE: usize = 60;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Flags {
    #[default]
    Letters,
    Pairs,
    Numbers,
}

#[derive(Debug)]
struct Rule {
    strip: String,
    add: String,
    condition: Vec<Part>,
}

/// One letter of a condition
#[derive(Debug)]
enum Part {
    Any,
    One(String, bool),
}

#[derive(Debug, Default)]
struct Affix {
    is_suffix: bool,
    crosses: bool,
    rules: Vec<Rule>,
}

impl Part {
    fn fits(&self, letter: char) -> bool {
        match self {
            Self::Any => true,
            Self::One(letters, is_in) => letters.contains(letter) == *is_in,
        }
    }
}

fn condition(text: &str) -> Vec<Part> {
    let mut all = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        all.push(match c {
            '.' => Part::Any,
            '[' => {
                let inside: String = chars.by_ref().take_while(|c| *c != ']').collect();
                match inside.strip_prefix('^') {
                    Some(not) => Part::One(not.to_owned(), false),
                    None => Part::One(inside, true),
                }
            }
            c => Part::One(c.to_string(), true),
        });
    }
    all
}

impl Flags {
    fn read(self, text: &str) -> Vec<String> {
        match self {
            Self::Letters => text.chars().map(String::from).collect(),
            Self::Pairs => {
                let all: Vec<char> = text.chars().collect();
                all.chunks(2).map(|pair| pair.iter().collect()).collect()
            }
            Self::Numbers => text.split(',').map(str::to_owned).collect(),
        }
    }
}

impl Affix {
    fn apply<'a>(&'a self, word: &'a str) -> impl Iterator<Item = String> + 'a {
        self.rules.iter().filter_map(move |rule| {
            let count = rule.condition.len();
            let letters: Vec<char> = word.chars().collect();
            if letters.len() < count {
                return None;
            }
            let part = match self.is_suffix {
                true => &letters[letters.len() - count..],
                false => &letters[..count],
            };
            if !rule.condition.iter().zip(part).all(|(c, l)| c.fits(*l)) {
                return None;
            }
            Some(match self.is_suffix {
                true => format!("{}{}", word.strip_suffix(&*rule.strip)?, rule.add),
                false => format!("{}{}", rule.add, word.strip_prefix(&*rule.strip)?),
            })
        })
    }
}

/// `aff` and `dic` are what is in these files.
pub fn expand(aff: &str, dic: &str) -> Vec<String> {
    let mut flags = Flags::default();
    let mut aliases: Vec<Vec<String>> = Vec::new();
    let mut affixes: HashMap<String, Affix> = HashMap::new();
    let mut never: HashSet<String> = HashSet::new();
    for line in aff.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts[..] {
            ["FLAG", "long", ..] => flags = Flags::Pairs,
            ["FLAG", "num", ..] => flags = Flags::Numbers,
            ["AF", names, ..] => aliases.push(flags.read(names)),
            // These aren't words alone, or nobody wants to be offered them.
            [
                "FORBIDDENWORD" | "NOSUGGEST" | "ONLYINCOMPOUND" | "NEEDAFFIX",
                flag,
                ..,
            ] => {
                never.insert(flag.to_owned());
            }
            [kind @ ("SFX" | "PFX"), name, crosses @ ("Y" | "N"), count]
                if count.parse::<u32>().is_ok() && !affixes.contains_key(name) =>
            {
                let affix = Affix {
                    is_suffix: kind == "SFX",
                    crosses: crosses == "Y",
                    rules: Vec::new(),
                };
                affixes.insert(name.to_owned(), affix);
            }
            ["SFX" | "PFX", name, strip, add, ref rest @ ..] => {
                // What can follow another ending is left out.
                let add = add.split('/').next().unwrap_or_default();
                let none = |text: &str| {
                    if text == "0" {
                        String::new()
                    } else {
                        text.to_owned()
                    }
                };
                let rule = Rule {
                    strip: none(strip),
                    add: none(add),
                    condition: condition(rest.first().copied().unwrap_or(".")),
                };
                if let Some(affix) = affixes.get_mut(name) {
                    affix.rules.push(rule);
                }
            }
            _ => {}
        }
    }
    // The first alias is how many there are.
    if !aliases.is_empty() {
        aliases[0].clear();
    }
    let mut all: Vec<String> = Vec::new();
    for line in dic.lines().skip(1) {
        // What comes after a tab says something about the word.
        let line = line.split('\t').next().unwrap_or_default().trim();
        let (word, names) = line.split_once('/').unwrap_or((line, ""));
        if word.is_empty() || word.starts_with('#') {
            continue;
        }
        let names = names.split(' ').next().unwrap_or_default();
        let of_word = match names.parse::<usize>() {
            Ok(alias) if !aliases.is_empty() => aliases.get(alias).cloned().unwrap_or_default(),
            _ => flags.read(names),
        };
        if of_word.iter().any(|flag| never.contains(flag)) {
            continue;
        }
        all.push(word.to_owned());
        if all.len() >= MOST {
            continue;
        }
        let found = || of_word.iter().filter_map(|flag| affixes.get(flag));
        let mut forms: Vec<String> = Vec::new();
        for affix in found() {
            for form in affix.apply(word) {
                if affix.is_suffix && affix.crosses {
                    let before = found().filter(|a| !a.is_suffix && a.crosses);
                    forms.extend(before.flat_map(|a| a.apply(&form).collect::<Vec<_>>()));
                }
                forms.push(form);
            }
            if forms.len() > MOST_OF_ONE {
                break;
            }
        }
        all.extend(forms);
    }
    all.sort_unstable();
    all.dedup();
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_of_words() {
        let aff = "SET UTF-8\nNOSUGGEST !\nPFX A Y 1\nPFX A 0 re .\nSFX D Y 4\nSFX D 0 d e\nSFX D y ied [^aeiou]y\n\
                   SFX D 0 ed [^ey]\nSFX D 0 ed [aeiou]y\n";
        let dic = "5\ntie/AD\ntry/D\nplay/D\ndamn/!\nrain\tpo:noun\n";
        let found = expand(aff, dic);
        let expected = [
            "play", "played", "rain", "retie", "retied", "tie", "tied", "tried", "try",
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn numbers_as_flags() {
        let aff = "FLAG num\nAF 2\nAF 10,20\nAF 20\nSFX 10 N 1\nSFX 10 0 s .\nSFX 20 N 1\nSFX 20 0 er/10 .\n";
        assert_eq!(
            expand(aff, "2\nwalk/1\ntalk/2\n"),
            ["talk", "talker", "walk", "walker", "walks"]
        );
    }
}
