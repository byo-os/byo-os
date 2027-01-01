//! What is wrong with a translation, or could be.

use std::collections::BTreeSet;

use byo_kit::localized::message::{Filling, fill};
use byo_kit::localized::numbers::Numbers;

use crate::document::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// It can't be shown, or something is missing in it.
    Error,
    /// It may be right, but usually isn't.
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub kind: Kind,
    pub what: String,
}

/// The names of what is put into a message: `name` in `Delete {name}?`, also inside of choices
pub fn arguments(message: &str) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for (i, _) in message.match_indices('{') {
        let rest = message[i + 1..].trim_start();
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
        let (name, after) = rest.split_at(end.unwrap_or(rest.len()));
        let after = after.trim_start();
        // What is in the braces of a choice is text, which could also be one word. Those come after a word.
        let before = message[..i].trim_end();
        let is_choice = before.ends_with(|c: char| c.is_ascii_alphanumeric())
            && message[..i].contains(", ")
            && (message[..i].contains("plural") || message[..i].contains("select"));
        if !name.is_empty() && after.starts_with(['}', ',']) && !is_choice {
            all.insert(name.to_owned());
        }
    }
    all
}

/// Whether it can be shown at all
pub fn is_valid(language: &str, message: &str) -> bool {
    let arguments = |_: &str| Some("2");
    let filling = Filling {
        language,
        numbers: Numbers::of(language),
        arguments: &arguments,
    };
    fill(message, &filling).is_some()
}

/// What can be at the end of a sentence in any language. Some have none.
const ENDS: [char; 8] = ['.', '。', '।', '።', '．', '｡', '۔', '᠃'];

fn has_dots(text: &str) -> bool {
    text.ends_with('…') || text.ends_with("...")
}

/// Problems with one entry of a file in a language, which has `forms` for different numbers
pub fn check(language: &str, forms: usize, entry: &Entry) -> Vec<Problem> {
    let mut all = Vec::new();
    let mut add = |kind, what: String| {
        let problem = Problem { kind, what };
        if !all.contains(&problem) {
            all.push(problem);
        }
    };
    if !entry.is_translated() {
        return all;
    }
    let expected = if entry.plural.is_some() { forms } else { 1 };
    if entry.texts.len() != expected {
        let found = entry.texts.len();
        add(Kind::Error, format!("{found} forms instead of {expected}"));
    }
    let of_source: BTreeSet<_> = [Some(&entry.id), entry.plural.as_ref()]
        .into_iter()
        .flatten()
        .flat_map(|t| arguments(t))
        .collect();
    for text in &entry.texts {
        if !is_valid(language, text) {
            add(Kind::Error, "a mistake in the braces".to_owned());
            continue;
        }
        let used = arguments(text);
        for name in used.difference(&of_source) {
            add(Kind::Error, format!("{{{name}}} isn't in the source"));
        }
        for name in of_source.difference(&used) {
            // “one note” doesn't need the number.
            if !(name == "count" && entry.plural.is_some()) {
                add(Kind::Error, format!("{{{name}}} is missing"));
            }
        }
        let source = &entry.id;
        if text.trim() != text && source.trim() == source {
            add(Kind::Error, "a space at the start or end".to_owned());
        }
        if (source.trim() != source) && text.trim() == text {
            add(
                Kind::Warning,
                "the source has a space at the start or end".to_owned(),
            );
        }
        if has_dots(source) != has_dots(text) {
            add(
                Kind::Error,
                "“…” at the end isn't as in the source".to_owned(),
            );
        }
        if text.contains("...") {
            add(Kind::Warning, "“...” instead of “…”".to_owned());
        }
        let ends = |t: &str| t.ends_with(ENDS) && !t.ends_with("...");
        if !ends(source)
            && ends(text)
            && text.chars().filter(|c| *c == '.').count() == 1
            && !is_short(text)
        {
            add(Kind::Warning, "the source has no full stop".to_owned());
        }
        if source.matches('\n').count() != text.matches('\n').count() {
            add(Kind::Error, "another number of lines".to_owned());
        }
        if text
            .chars()
            .any(|c| matches!(c, '\u{2066}'..='\u{2069}' | '\u{202a}'..='\u{202e}' | '\u{fffd}'))
        {
            add(
                Kind::Error,
                "an invisible character that doesn't belong there".to_owned(),
            );
        }
        for part in source
            .split_whitespace()
            .filter(|w| w.starts_with("http") || w.starts_with("--"))
        {
            if !text.contains(part) {
                add(Kind::Error, format!("{part} is missing"));
            }
        }
    }
    all
}

/// A word that was cut, such as `min.`
fn is_short(text: &str) -> bool {
    text.rsplit(' ')
        .next()
        .is_some_and(|w| w.chars().count() < 6)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems(id: &str, texts: &[&str]) -> Vec<String> {
        let entry = Entry {
            id: id.to_owned(),
            plural: (texts.len() > 1).then(|| id.to_owned()),
            texts: texts.iter().map(|t| (*t).to_owned()).collect(),
            ..Entry::default()
        };
        check("pt-BR", 2, &entry)
            .into_iter()
            .map(|p| p.what)
            .collect()
    }

    #[test]
    fn names_of_arguments() {
        let of = |m: &str| arguments(m).into_iter().collect::<Vec<_>>();
        assert_eq!(
            of("Delete {name} in {folder, select, a {x} other {{b}}}"),
            ["b", "folder", "name"]
        );
        assert_eq!(of("{n, plural, one {file} other {# files}}"), ["n"]);
        assert!(of("{}").is_empty());
    }

    #[test]
    fn mistakes() {
        assert!(problems("Delete {name}?", &["Apagar {name}?"]).is_empty());
        assert!(problems("{count} note", &["uma nota", "{count} notas"]).is_empty());
        assert!(problems("Save", &[""]).is_empty());
        for (id, text) in [
            ("Delete {name}?", "Apagar {nome}?"),
            ("Delete {name}?", "Apagar?"),
            ("Save", "Salvar "),
            ("Save As…", "Salvar como"),
            ("Save", "Salvar {"),
            ("a\nb", "a b"),
            ("Runs --all", "Roda tudo"),
        ] {
            assert!(!problems(id, &[text]).is_empty(), "{id}: {text}");
        }
        assert!(!problems("{count} note", &["{count}", "b", "c"]).is_empty());
    }
}
