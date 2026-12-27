//! What the forms of English words could be of: `dogs` of `dog`, and `running` of `run`. These are only guesses, which
//! count if a dictionary has them.

/// Parts of speech, in the order of the files of WordNet
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Noun,
    Verb,
    Adjective,
    Adverb,
}

impl Class {
    pub const ALL: [Self; 4] = [Self::Noun, Self::Verb, Self::Adjective, Self::Adverb];

    pub fn name(self) -> &'static str {
        match self {
            Self::Noun => "noun",
            Self::Verb => "verb",
            Self::Adjective => "adjective",
            Self::Adverb => "adverb",
        }
    }
}

/// Endings, and what is there instead of them otherwise
const NOUNS: [(&str, &str); 8] = [
    ("ies", "y"),
    ("ses", "s"),
    ("xes", "x"),
    ("zes", "z"),
    ("ches", "ch"),
    ("shes", "sh"),
    ("men", "man"),
    ("s", ""),
];
const VERBS: [(&str, &str); 8] = [
    ("ies", "y"),
    ("ied", "y"),
    ("s", ""),
    ("es", ""),
    ("ed", ""),
    ("ed", "e"),
    ("ing", ""),
    ("ing", "e"),
];
const ADJECTIVES: [(&str, &str); 6] = [
    ("ier", "y"),
    ("iest", "y"),
    ("er", ""),
    ("est", ""),
    ("er", "e"),
    ("est", "e"),
];

/// What a word could be a form of, as this part of speech. It has to be a [`crate::index::key`].
pub fn of(word: &str, class: Class) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut add = |word: String| {
        if word.chars().count() > 1 && !all.contains(&word) {
            all.push(word);
        }
    };
    if class == Class::Noun
        && let Some(owner) = word.strip_suffix("'s").or_else(|| word.strip_suffix("s'"))
    {
        add(owner.to_owned());
    }
    let rules = match class {
        Class::Noun => &NOUNS[..],
        Class::Verb => &VERBS[..],
        Class::Adjective => &ADJECTIVES[..],
        Class::Adverb => &[],
    };
    for (ending, instead) in rules {
        let Some(start) = word.strip_suffix(ending) else {
            continue;
        };
        // “glass” isn't more than one “glas”.
        if *ending == "s" && start.ends_with('s') {
            continue;
        }
        add(format!("{start}{instead}"));
        // As in “running” and “bigger”
        let mut end = start.chars().rev();
        let (last, before) = (end.next(), end.next());
        let is_double = last == before && last.is_some_and(|c| !"aeiou".contains(c));
        if instead.is_empty() && *ending != "s" && *ending != "es" && is_double {
            add(start[..start.len() - last.map_or(0, char::len_utf8)].to_owned());
        }
    }
    all
}

/// The same for all of them
pub fn all(word: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for form in Class::ALL.iter().flat_map(|c| of(word, *c)) {
        if !all.contains(&form) {
            all.push(form);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms() {
        assert_eq!(of("dogs", Class::Noun), ["dog"]);
        assert_eq!(of("cities", Class::Noun), ["city", "citie"]);
        assert_eq!(of("dog's", Class::Noun)[0], "dog");
        assert!(of("glass", Class::Noun).is_empty());
        assert!(of("running", Class::Verb).contains(&"run".to_owned()));
        assert!(of("making", Class::Verb).contains(&"make".to_owned()));
        assert!(of("tried", Class::Verb).contains(&"try".to_owned()));
        assert!(of("bigger", Class::Adjective).contains(&"big".to_owned()));
        assert!(of("largest", Class::Adjective).contains(&"large".to_owned()));
        assert!(of("s", Class::Noun).is_empty());
        assert!(of("quickly", Class::Adverb).is_empty());
        assert!(all("houses").contains(&"house".to_owned()));
    }
}
