//! What the app says about translations, and what it says to a model.

use std::collections::BTreeMap;
use std::ops::Range;

use byo_kit::localized::message::{Filling, fill};
use byo_kit::localized::numbers::Numbers;
use byo_kit::tr;
use byo_strings::checks::{What, arguments, conversions, is_printf};
use byo_strings::document::Entry;
use byo_strings::glossary::Glossary;

use crate::memory::Suggestion;

/// A problem, for people
pub fn problem(what: &What) -> String {
    match what {
        What::Forms { found, expected } => tr!(
            "The number of plural forms is {found} instead of {expected}.",
            found,
            expected
        ),
        What::Braces => tr!("The braces don’t match.").to_owned(),
        What::NotInSource(name) => tr!("{name} isn’t in the original.", name),
        What::Missing(name) => tr!("{name} is missing.", name),
        What::SpaceAdded => tr!("There’s an extra space at the start or end.").to_owned(),
        What::SpaceMissing => tr!("The original has a space at the start or end.").to_owned(),
        What::Dots => tr!("“…” at the end doesn’t match the original.").to_owned(),
        What::ThreeDots => tr!("Use “…” instead of three periods.").to_owned(),
        What::FullStop => tr!("The original doesn’t end with a period.").to_owned(),
        What::Lines => tr!("The number of lines doesn’t match the original.").to_owned(),
        What::Invisible => tr!("There’s an invisible character.").to_owned(),
    }
}

/// What a program puts into the texts of an entry, as it is written there: `{name}` or `%s`
pub fn places(entry: &Entry) -> Vec<String> {
    let texts = [Some(&entry.id), entry.plural.as_ref()];
    let mut all: Vec<String> = Vec::new();
    for text in texts.into_iter().flatten() {
        let found: Vec<String> = match is_printf(entry) {
            true => conversions(text),
            false => {
                let names = arguments(text).into_iter();
                names.map(|n| format!("{{{n}}}")).collect()
            }
        };
        for name in found {
            if !all.contains(&name) {
                all.push(name);
            }
        }
    }
    all
}

/// Where these are in a text, in characters. Whole choices such as `{n, plural, …}` count, too.
fn ranges_of(text: &str, entry: &Entry) -> Vec<Range<usize>> {
    let mut all = Vec::new();
    if is_printf(entry) {
        let mut from = 0;
        for name in conversions(text) {
            let found = text[from..].find(&name).map(|i| i + from);
            if let Some(start) = found.or_else(|| text.find(&name)) {
                all.push(start..start + name.len());
                from = 0;
            }
        }
    } else {
        let (mut depth, mut start) = (0, 0);
        for (i, c) in text.char_indices() {
            match c {
                '{' => {
                    if depth == 0 {
                        start = i;
                    }
                    depth += 1;
                }
                '}' if depth > 0 => {
                    depth -= 1;
                    if depth == 0 && !arguments(&text[start..=i]).is_empty() {
                        all.push(start..i + 1);
                    }
                }
                _ => {}
            }
        }
    }
    let count = |end: usize| text[..end].chars().count();
    all.into_iter()
        .map(|r| count(r.start)..count(r.end))
        .collect()
}

/// The `spans` that make them stand out
pub fn spans(text: &str, entry: &Entry) -> String {
    let ranges = ranges_of(text, entry).into_iter();
    let all = ranges.map(|r| format!("{}-{} font-semibold text-accent", r.start, r.end));
    all.collect::<Vec<_>>().join(", ")
}

/// What an argument could be, until someone says something else
pub fn example(name: &str) -> String {
    let has = |parts: &[&str]| parts.iter().any(|p| name.contains(p));
    match name {
        _ if has(&[
            "count", "number", "total", "done", "minutes", "hours", "days", "size",
        ]) =>
        {
            "3"
        }
        _ if has(&["percent"]) => "0.5",
        _ if has(&["file"]) => "Notes.txt",
        _ if has(&["folder", "path"]) => "Documents",
        _ if has(&["app", "program"]) => "Calculator",
        _ if has(&["language"]) => "English",
        _ => return name.to_owned(),
    }
    .to_owned()
}

/// A text as people will see it, or nothing if there is a mistake in it
pub fn preview(text: &str, language: &str, values: &BTreeMap<String, String>) -> Option<String> {
    let arguments = |name: &str| values.get(name).map(String::as_str);
    let filling = Filling {
        language,
        numbers: Numbers::of(language),
        arguments: &arguments,
    };
    fill(text, &filling)
}

/// How much of a comment or so is sent
const MOST: usize = 400;

fn line(text: &str) -> String {
    let text: Vec<&str> = text.split_whitespace().collect();
    text.join(" ").chars().take(MOST).collect()
}

/// What a model has to know about one form of an entry. It isn't translated, as it is for a model.
pub fn notes(
    entry: &Entry,
    numbers: &[u64],
    glossary: Option<&Glossary>,
    similar: &[Suggestion],
    wrong: &[String],
) -> String {
    let mut all = vec![
        "It is a text in the interface of a program.".to_owned(),
        "Keep a “…” at its end, and don’t add a full stop.".to_owned(),
    ];
    let places = places(entry);
    if !places.is_empty() {
        all.push(format!(
            "The program replaces these parts. Keep each exactly as it is written here, and don’t translate them: {}",
            places.join(" ")
        ));
    }
    if entry.plural.is_some() && !numbers.is_empty() {
        let numbers: Vec<String> = numbers.iter().map(u64::to_string).collect();
        all.push(format!(
            "Use the plural form that the language has for these numbers: {}",
            numbers.join(", ")
        ));
    }
    if !wrong.is_empty() {
        all.push(format!("An answer before was wrong: {}", wrong.join("; ")));
    }
    if let Some(context) = &entry.context {
        all.push(format!("Context: {}", line(context)));
    }
    if !entry.comments.is_empty() {
        all.push(format!("Comment: {}", line(&entry.comments.join(" "))));
    }
    if let Some(glossary) = glossary {
        let source = format!(
            "{} {}",
            entry.id,
            entry.plural.as_deref().unwrap_or_default()
        );
        let terms = glossary.terms_in(&source).into_iter().take(12);
        for term in terms {
            let mut text = format!("Term: {} = {}", line(&term.source), line(&term.translation));
            if !term.avoid.is_empty() {
                text += &format!(", not {}", line(&term.avoid.join(", ")));
            }
            all.push(text);
        }
    }
    for known in similar.iter().take(2) {
        let text = known.texts.last().map(String::as_str).unwrap_or_default();
        all.push(format!(
            "Translated before: {} = {}",
            line(&known.source),
            line(text)
        ));
    }
    if let Some(glossary) = glossary {
        for (name, text) in &glossary.style {
            all.push(format!("Style, {}: {}", line(name), line(text)));
        }
    }
    all.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> Entry {
        Entry {
            id: id.to_owned(),
            ..Entry::default()
        }
    }

    #[test]
    fn arguments_stand_out() {
        let name = entry("Löschen {name} {n, plural, one {a} other {b}}?");
        assert_eq!(
            spans(&name.id, &name),
            "8-14 font-semibold text-accent, 15-45 font-semibold text-accent"
        );
        assert_eq!(places(&entry("{b} {a}")), ["{a}", "{b}"]);
        let printf = Entry {
            flags: vec!["c-format".into()],
            ..entry("%s of %d {x}")
        };
        assert_eq!(places(&printf), ["%d", "%s"]);
        assert_eq!(spans(&printf.id, &printf).matches("font").count(), 2);
    }

    #[test]
    fn previews() {
        let values = BTreeMap::from([("count".to_owned(), "1234".to_owned())]);
        let of = |text| preview(text, "de", &values);
        assert_eq!(of("{count} Notizen").as_deref(), Some("1.234 Notizen"));
        assert_eq!(of("{count"), None);
    }

    #[test]
    fn what_a_model_hears() {
        let glossary = Glossary::read(
            "[style]\nquotes = \"„“\"\n[[term]]\nen = \"Note\"\nto = \"Notiz\"\navoid = [\"Anmerkung\"]\n",
        );
        let entry = Entry {
            plural: Some("{count} notes".into()),
            context: Some("list".into()),
            comments: vec!["In the\nsidebar".into()],
            ..entry("{count} note")
        };
        let text = notes(
            &entry,
            &[0, 2],
            glossary.as_ref(),
            &[],
            &["{count} is missing".into()],
        );
        for part in [
            "here, and don’t translate them: {count}",
            "numbers: 0, 2",
            "before was wrong: {count} is missing",
            "Context: list",
            "Comment: In the sidebar",
            "Term: Note = Notiz, not Anmerkung",
            "Style, quotes: „“",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }
}
