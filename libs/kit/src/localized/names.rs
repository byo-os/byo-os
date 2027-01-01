//! What languages, countries and currencies are called, from the data of Unicode in `assets/locale/names`.

use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

/// What is called something
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Language,
    Country,
    Currency,
}

type Names = HashMap<(Kind, &'static str), &'static str>;

/// The name of something in the language of whoever reads it, if it is known
pub fn of(kind: Kind, code: &str) -> Option<&'static str> {
    let find = |language: &str| names(language).get(&(kind, code)).copied();
    let found = super::codes().iter().find_map(|l| find(known(l)?));
    found.or_else(|| find("en"))
}

/// The codes of all languages, countries or currencies, in the order of their names
pub fn all(kind: Kind) -> Vec<(&'static str, &'static str)> {
    let all = super::codes();
    let known = names(all.iter().find_map(|l| known(l)).unwrap_or("en"));
    let found = known.iter().filter(|((k, _), _)| *k == kind);
    let mut all: Vec<_> = found.map(|((_, code), name)| (*code, *name)).collect();
    all.sort_by_cached_key(|(_, name)| crate::find::simplify(name));
    all
}

/// The language that there are names in, such as `de` for `de-AT`
fn known(code: &str) -> Option<&'static str> {
    super::closest(code, super::cldr::LANGUAGES.iter().map(|l| l.code))
}

/// Those of one language, which stay in memory once they were read
fn names(language: &str) -> &'static Names {
    static READ: LazyLock<RwLock<HashMap<String, &'static Names>>> = LazyLock::new(RwLock::default);
    static NONE: LazyLock<Names> = LazyLock::new(HashMap::new);
    if let Ok(all) = READ.read()
        && let Some(names) = all.get(language)
    {
        return names;
    }
    let path = super::folder()
        .join("names")
        .join(format!("{language}.txt"));
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let names: &'static Names = Box::leak(Box::new(read(Box::leak(text.into_boxed_str()))));
    match READ.write() {
        Ok(mut all) => all.entry(language.to_owned()).or_insert(names),
        Err(_) => &NONE,
    }
}

fn read(text: &'static str) -> Names {
    let line = |line: &'static str| {
        let (kind, rest) = line.split_once(' ')?;
        let kind = match kind {
            "l" => Kind::Language,
            "c" => Kind::Country,
            "m" => Kind::Currency,
            _ => return None,
        };
        let (code, name) = rest.split_once(' ')?;
        Some(((kind, code), name))
    };
    text.lines().filter_map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::localized::within;

    #[test]
    fn names_of_things() {
        assert_eq!(of(Kind::Language, "pt"), Some("Portuguese"));
        let german = || {
            let codes = [
                (Kind::Language, "pt"),
                (Kind::Country, "BR"),
                (Kind::Currency, "JPY"),
            ];
            codes.map(|(kind, code)| of(kind, code).unwrap_or_default())
        };
        let german = within("de", german);
        assert_eq!(german, ["Portugiesisch", "Brasilien", "Japanischer Yen"]);
        assert!(all(Kind::Country).len() > 200);
        let brazil = || of(Kind::Country, "BR");
        assert_eq!(within("de-AT", brazil), Some("Brasilien"));
    }
}
