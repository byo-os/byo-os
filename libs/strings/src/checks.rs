//! What is wrong with a translation, or could be.

use std::collections::BTreeSet;
use std::fmt;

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
    pub what: What,
}

/// What is wrong. As text, it is for developers; the app Translations has its own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Forms {
        found: usize,
        expected: usize,
    },
    Braces,
    /// An argument that the source doesn't have, as it is written
    NotInSource(String),
    /// An argument, an address or an option of a program
    Missing(String),
    SpaceAdded,
    SpaceMissing,
    Dots,
    ThreeDots,
    FullStop,
    Lines,
    Invisible,
}

impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Forms { found, expected } => {
                return write!(f, "{found} forms instead of {expected}");
            }
            Self::NotInSource(name) => return write!(f, "{name} isn't in the source"),
            Self::Missing(name) => return write!(f, "{name} is missing"),
            Self::Braces => "a mistake in the braces",
            Self::SpaceAdded => "a space at the start or end",
            Self::SpaceMissing => "the source has a space at the start or end",
            Self::Dots => "“…” at the end isn't as in the source",
            Self::ThreeDots => "“...” instead of “…”",
            Self::FullStop => "the source has no full stop",
            Self::Lines => "another number of lines",
            Self::Invisible => "an invisible character that doesn't belong there",
        };
        f.write_str(text)
    }
}

/// Whether the texts are for `printf` and its relatives in other programs, and not for our arguments in braces
pub fn is_printf(entry: &Entry) -> bool {
    let mut flags = entry.flags.iter();
    flags.any(|f| f.ends_with("-format") && !f.starts_with("no-") && !f.contains("brace"))
}

/// What `printf` puts in, such as `%s` and `%(name)d`
pub fn conversions(text: &str) -> Vec<String> {
    let mut all = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        rest = &rest[start..];
        let mut after = 1;
        if rest[1..].starts_with('(') {
            after = rest.find(')').map_or(1, |end| end + 1);
        }
        let more = |c: char| c.is_ascii_digit() || "$#+-.*'hlLqjzt".contains(c);
        let end = rest[after..].find(|c| !more(c)).map(|i| after + i);
        let Some(end) = end else { break };
        let c = rest[end..].chars().next().unwrap_or_default();
        let next = end + c.len_utf8();
        if c.is_ascii_alphabetic() || c == '@' {
            all.push(rest[..next].to_owned());
        }
        rest = &rest[next..];
    }
    all.sort();
    all
}

/// The names of what is put into a message: `name` in `Delete {name}?`, also inside of choices
pub fn arguments(message: &str) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for (i, _) in message.match_indices('{') {
        let rest = message[i + 1..].trim_start();
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
        let (name, after) = rest.split_at(end.unwrap_or(rest.len()));
        let after = after.trim_start();
        // What is in the braces of a choice is text, which could also be one word. Those are directly inside of others.
        let opened = message[..i].matches('{').count();
        let closed = message[..i].matches('}').count();
        let is_choice = opened.saturating_sub(closed) % 2 == 1;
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
    let mut add = |kind, what| {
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
        add(Kind::Error, What::Forms { found, expected });
    }
    let of_source: BTreeSet<_> = [Some(&entry.id), entry.plural.as_ref()]
        .into_iter()
        .flatten()
        .flat_map(|t| arguments(t))
        .collect();
    let is_printf = is_printf(entry);
    // Texts of other programs can have braces that mean nothing.
    let has_arguments = !is_printf && is_valid("en", &entry.id);
    for text in &entry.texts {
        if has_arguments && !is_valid(language, text) {
            add(Kind::Error, What::Braces);
            continue;
        }
        if is_printf {
            let plural = entry.plural.as_deref().unwrap_or(&entry.id);
            let (one, many, used) = (
                conversions(&entry.id),
                conversions(plural),
                conversions(text),
            );
            let missing = many.iter().find(|c| !used.contains(c));
            if let Some(name) = missing.filter(|_| used != one) {
                add(Kind::Error, What::Missing(name.clone()));
            }
            let new = used.iter().find(|c| !many.contains(c) && !one.contains(c));
            if let Some(name) = new {
                add(Kind::Error, What::NotInSource(name.clone()));
            }
        }
        let used = arguments(text);
        for name in used.difference(&of_source).filter(|_| has_arguments) {
            add(Kind::Error, What::NotInSource(format!("{{{name}}}")));
        }
        for name in of_source.difference(&used).filter(|_| has_arguments) {
            // “one note” doesn't need the number.
            if !(name == "count" && entry.plural.is_some()) {
                add(Kind::Error, What::Missing(format!("{{{name}}}")));
            }
        }
        let source = &entry.id;
        if text.trim() != text && source.trim() == source {
            add(Kind::Error, What::SpaceAdded);
        }
        if (source.trim() != source) && text.trim() == text {
            add(Kind::Warning, What::SpaceMissing);
        }
        if has_dots(source) != has_dots(text) {
            add(Kind::Error, What::Dots);
        }
        if text.contains("...") {
            add(Kind::Warning, What::ThreeDots);
        }
        let ends = |t: &str| t.ends_with(ENDS) && !t.ends_with("...");
        if !ends(source)
            && ends(text)
            && text.chars().filter(|c| *c == '.').count() == 1
            && !is_short(text)
        {
            add(Kind::Warning, What::FullStop);
        }
        if source.matches('\n').count() != text.matches('\n').count() {
            add(Kind::Error, What::Lines);
        }
        if text
            .chars()
            .any(|c| matches!(c, '\u{2066}'..='\u{2069}' | '\u{202a}'..='\u{202e}' | '\u{fffd}'))
        {
            add(Kind::Error, What::Invisible);
        }
        for part in source
            .split_whitespace()
            .filter(|w| w.starts_with("http") || w.starts_with("--"))
        {
            // Not what is for people, as in `--to=<new folder>`, nor the end of a sentence
            let part = part.split('<').next().unwrap_or(part);
            let part = part.trim_end_matches(['.', ',', ';', ':', ')', '”', '"']);
            if !text.contains(part) {
                add(Kind::Error, What::Missing(part.to_owned()));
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
            .map(|p| p.what.to_string())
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
        let two = "{a, plural, other {#}} and {b, plural, one {word} other {#}}, {c, select, x {}}";
        assert_eq!(of(two), ["a", "b", "c"]);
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

    #[test]
    fn texts_of_other_programs() {
        assert_eq!(conversions("100% of %1$s, %(n)d %% é%"), ["%(n)d", "%1$s"]);
        let what = |id: &str, text: &str| {
            let entry = Entry {
                id: id.to_owned(),
                texts: vec![text.to_owned()],
                flags: vec!["c-format".to_owned()],
                ..Entry::default()
            };
            let all = check("de", 2, &entry).into_iter().map(|p| p.what);
            all.collect::<Vec<_>>()
        };
        assert_eq!(what("Open %s {", "%s { öffnen"), []);
        assert_eq!(what("Open %s", "Öffnen"), [What::Missing("%s".into())]);
        let all = what("Open", "%d öffnen");
        assert_eq!(all, [What::NotInSource("%d".into())]);
    }
}
