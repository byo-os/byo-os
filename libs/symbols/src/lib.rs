//! Which symbols of different libraries mean the same, by their names: SF Symbols (`sf:`), Material Symbols (`md:`), Segoe Fluent
//! Icons (`fluent:`) and those of freedesktop.org (`fd:`). There are only names here, no drawings. See `services/icons/ICONS.md`.

mod same;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

pub use same::of;

const MATERIAL: &str = include_str!("../../../assets/symbols/material.txt");
const FLUENT: &str = include_str!("../../../assets/symbols/fluent.txt");
const LETTERS: &str = include_str!("../../../assets/symbols/names/fluent.txt");

/// The libraries whose names need others after them, and the folders with the symbols that only they have
const LIBRARIES: [(&str, &str); 2] = [("md:", "material"), ("fluent:", "fluent")];

const FILL: &str = ".fill";

fn lines(text: &'static str) -> impl Iterator<Item = &'static str> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// By a name with its prefix: those that mean the same, the best first
static OTHERS: LazyLock<HashMap<String, Vec<String>>> = LazyLock::new(|| {
    let mut all = HashMap::new();
    for line in lines(MATERIAL) {
        let mut names = line.split(' ');
        let name = names.next().unwrap_or_default();
        let name = match name.split_once(':') {
            Some((name, _)) => format!("md:{name}{FILL}"),
            None => format!("md:{name}"),
        };
        all.insert(name, names.map(|n| format!("sf:{n}")).collect());
    }
    for line in lines(FLUENT) {
        let mut names = line.split(' ');
        let name = format!("fluent:{}", names.next().unwrap_or_default());
        // Symbols say more exactly what is meant than names of freedesktop.org.
        let mut names: Vec<String> = names.map(str::to_owned).collect();
        names.sort_by_key(|n| !n.starts_with("sf:"));
        all.insert(name, names);
    }
    all
});

/// Whether a name is one of a symbol, and not of an icon of a theme, a file or an app
pub fn is_symbol(name: &str) -> bool {
    name.starts_with("sf:") || LIBRARIES.iter().any(|(start, _)| name.starts_with(start))
}

/// Where the file of a symbol is in the folders of a theme, without its ending. `None` if it isn't the name of one.
pub fn file(name: &str) -> Option<String> {
    let (folder, plain) = match name.strip_prefix("sf:") {
        Some(name) => (None, name),
        None => LIBRARIES
            .iter()
            .find_map(|(start, folder)| Some((Some(folder), name.strip_prefix(start)?)))?,
    };
    if plain.is_empty() || plain.contains(['/', '\\']) || plain.starts_with('.') {
        return None;
    }
    Some(match folder {
        Some(folder) => format!("{folder}/{plain}"),
        None => plain.to_owned(),
    })
}

/// The names of others for one of Material or Fluent
fn others(name: &str) -> Vec<String> {
    if let Some(names) = OTHERS.get(name) {
        return names.clone();
    }
    let plain = name.strip_suffix(FILL).and_then(|n| OTHERS.get(n));
    let names = plain.into_iter().flatten();
    names.map(|n| format!("{n}{FILL}")).collect()
}

/// Names of icons, so that whoever only knows `sf:` or `fd:` finds something, too: `md:arrow_back` becomes
/// `md:arrow_back sf:arrow.left fd:go-previous`. What someone has written themselves counts more than what we add of `fd:`.
pub fn spelled_out(names: &str) -> Cow<'_, str> {
    let is_of_library = |n: &str| LIBRARIES.iter().any(|(start, _)| n.starts_with(start));
    if !names.split_whitespace().any(is_of_library) {
        return Cow::Borrowed(names);
    }
    let mut all: Vec<String> = Vec::new();
    let mut last = Vec::new();
    for name in names.split_whitespace() {
        all.push(name.to_owned());
        if !is_of_library(name) {
            continue;
        }
        for other in others(name) {
            if other.starts_with("sf:") {
                last.extend(of(&other));
                all.push(other);
            } else {
                last.push(other);
            }
        }
    }
    all.extend(last);
    let mut seen = Vec::with_capacity(all.len());
    for name in all {
        if !seen.contains(&name) {
            seen.push(name);
        }
    }
    Cow::Owned(seen.join(" "))
}

/// The letter of Segoe Fluent Icons for a name of any library
pub fn letter(name: &str) -> Option<char> {
    /// By the names of Microsoft, and by ours
    static ALL: LazyLock<HashMap<String, char>> = LazyLock::new(|| {
        let letters = lines(LETTERS).filter_map(|line| {
            let (code, name) = line.split_once(' ')?;
            let letter = char::from_u32(u32::from_str_radix(code, 16).ok()?)?;
            Some((format!("fluent:{name}"), letter))
        });
        let mut all: HashMap<String, char> = letters.collect();
        for line in lines(FLUENT) {
            let mut names = line.split(' ');
            let name = names.next().unwrap_or_default();
            let Some(letter) = all.get(&format!("fluent:{name}")).copied() else {
                continue;
            };
            all.extend(names.map(|n| (n.to_owned(), letter)));
        }
        all
    });
    ALL.get(name).copied()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const NAMES: &str = include_str!("../../../assets/symbols/names/material.txt");

    #[test]
    fn names_get_others() {
        assert_eq!(
            spelled_out("md:arrow_back"),
            "md:arrow_back sf:arrow.left fd:go-previous"
        );
        assert_eq!(
            spelled_out("md:star.fill fd:mine"),
            "md:star.fill sf:star.fill fd:mine fd:starred fd:emblem-favorite"
        );
        assert!(spelled_out("fluent:Add").starts_with("fluent:Add sf:plus fd:list-add"));
        // It still could be there, by itself.
        assert_eq!(spelled_out("md:barefoot"), "md:barefoot");
        let usual = "sf:plus fd:list-add";
        assert!(matches!(spelled_out(usual), Cow::Borrowed(all) if all == usual));
    }

    #[test]
    fn files_of_symbols() {
        assert_eq!(file("sf:arrow.left").as_deref(), Some("arrow.left"));
        assert_eq!(file("md:lock").as_deref(), Some("material/lock"));
        for bad in ["sf:", "md:../lock", "fluent:.Add", "fd:go-next", "sf:a\\b"] {
            assert_eq!(file(bad), None, "{bad}");
        }
    }

    #[test]
    fn letters_of_windows() {
        assert_eq!(letter("fluent:Add"), Some('\u{e710}'));
        assert_eq!(letter("fd:list-add"), Some('\u{e710}'));
        assert_eq!(letter("sf:there.is.none"), None);
    }

    #[test]
    fn the_tables_are_right() {
        let known: HashSet<&str> = lines(NAMES).collect();
        let letters = lines(LETTERS).filter_map(|l| l.split_once(' '));
        let letters: HashSet<&str> = letters.map(|(_, name)| name).collect();
        for (text, known) in [(MATERIAL, known), (FLUENT, letters)] {
            let mut ours = HashSet::new();
            for line in lines(text) {
                let mut names = line.split(' ');
                let name = names.next().unwrap();
                assert!(known.contains(name.trim_end_matches(":fill")), "{name}");
                assert!(names.clone().next().is_some(), "{name}");
                // Each of ours can only be drawn in one way.
                assert!(names.all(|n| ours.insert(n)), "{line}");
            }
        }
    }
}
