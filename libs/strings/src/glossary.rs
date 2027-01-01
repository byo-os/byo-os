//! What things are called in a language, from `glossary/<language>.toml`

use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Term {
    pub source: String,
    pub translation: String,
    /// What it shouldn't be called
    pub avoid: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Glossary {
    pub language: String,
    pub plural_forms: String,
    /// How to write, by what it is about, such as `quotes`
    pub style: Vec<(String, String)>,
    pub terms: Vec<Term>,
}

/// How much of a word has to be there. The rest changes with the case, the number and so on.
fn stem(word: &str) -> String {
    let count = word.chars().count();
    let keep = if count < 5 { count } else { count * 2 / 3 };
    word.chars().take(keep).collect()
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
}

/// Whether the words of `source` are in a text, one after the other, also as a plural
fn has_term(text: &[String], source: &str) -> bool {
    let source: Vec<String> = words(source).map(str::to_lowercase).collect();
    if source.is_empty() {
        return false;
    }
    let is_same = |a: &str, b: &str| a == b || a.strip_suffix('s') == Some(b);
    text.windows(source.len())
        .any(|part| part.iter().zip(&source).all(|(a, b)| is_same(a, b)))
}

/// Whether a translation seems to have a word, in any form
fn has_word(text: &str, word: &str) -> bool {
    words(&word.to_lowercase()).all(|w| text.contains(&stem(w)))
}

impl Glossary {
    /// Nothing if it isn't a glossary
    pub fn read(text: &str) -> Option<Self> {
        let all: toml::Table = text.parse().ok()?;
        let text = |t: &toml::Table, name: &str| {
            let value = t.get(name).and_then(|v| v.as_str());
            value.unwrap_or_default().to_owned()
        };
        let term = |t: &toml::Value| {
            let t = t.as_table()?;
            let avoid = t.get("avoid").and_then(|a| a.as_array());
            let avoid = avoid.into_iter().flatten().filter_map(|a| a.as_str());
            let term = Term {
                source: text(t, "en"),
                translation: text(t, "to"),
                avoid: avoid.map(str::to_owned).collect(),
                note: text(t, "note"),
            };
            (!term.source.is_empty() && !term.translation.is_empty()).then_some(term)
        };
        let terms = all.get("term")?.as_array()?.iter().filter_map(term);
        let style = all.get("style").and_then(|s| s.as_table());
        let plural_forms = style.map(|s| text(s, "plural_forms")).unwrap_or_default();
        let style = style.into_iter().flatten();
        let style = style.filter(|(k, _)| *k != "plural_forms");
        Some(Self {
            language: text(&all, "language"),
            plural_forms,
            style: style
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect(),
            terms: terms.collect(),
        })
    }

    pub fn open(path: &Path) -> Option<Self> {
        Self::read(&std::fs::read_to_string(path).ok()?)
    }

    /// The terms that are in a source text. Of “New Folder” and “Folder”, only the longer one counts.
    pub fn terms_in(&self, source: &str) -> Vec<&Term> {
        let text: Vec<String> = words(source).map(str::to_lowercase).collect();
        let found = self.terms.iter().filter(|t| has_term(&text, &t.source));
        let found: Vec<&Term> = found.collect();
        let is_part = |term: &Term| {
            found.iter().any(|other| {
                let other: Vec<String> = words(&other.source).map(str::to_lowercase).collect();
                other.len() > words(&term.source).count() && has_term(&other, &term.source)
            })
        };
        let all = found.iter().filter(|t| !is_part(t));
        all.copied().collect()
    }

    /// Those of them that the translation doesn't seem to use. That can be wrong, as words change in a sentence.
    pub fn unused(&self, source: &str, translation: &str) -> Vec<&Term> {
        let text = translation.to_lowercase();
        let mut all = self.terms_in(source);
        // The same word can have several translations.
        let names: Vec<String> = all
            .iter()
            .filter(|t| has_word(&text, &t.translation))
            .map(|t| t.source.to_lowercase())
            .collect();
        all.retain(|t| !names.contains(&t.source.to_lowercase()));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms() {
        let text = "language = \"de\"\n[style]\nquotes = \"„“\"\nplural_forms = \"nplurals=2; plural=(n != 1);\"\n\
                    [[term]]\nen = \"Folder\"\nto = \"Ordner\"\navoid = [\"Verzeichnis\"]\n\
                    [[term]]\nen = \"New Folder\"\nto = \"Neuer Ordner\"\n\
                    [[term]]\nen = \"Delete\"\nto = \"Löschen\"\n";
        let glossary = Glossary::read(text).unwrap();
        assert_eq!(glossary.style, [("quotes".to_owned(), "„“".to_owned())]);
        assert!(glossary.plural_forms.starts_with("nplurals=2"));
        let names = |source: &str| {
            let all = glossary.terms_in(source).into_iter();
            all.map(|t| t.source.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names("Delete all folders?"), ["Folder", "Delete"]);
        assert_eq!(names("New Folder"), ["New Folder"]);
        assert!(names("Foldering").is_empty());
        let unused = glossary.unused("Delete the folders", "Die Ordner werden gelöscht");
        assert!(unused.is_empty(), "{unused:?}");
        let unused = glossary.unused("Delete the folder", "Verzeichnis löschen");
        assert_eq!(unused[0].translation, "Ordner");
        assert!(Glossary::read("a = 1").is_none() && Glossary::read("[").is_none());
    }

    #[test]
    fn ours_can_be_read() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/locale/glossary");
        let glossary = Glossary::open(&folder.join("de.toml")).unwrap();
        assert!(glossary.terms.len() > 100 && glossary.language == "de");
    }
}
