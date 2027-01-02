//! Reading `.po` files. They can come from anyone, so what makes no sense is left out.

use std::collections::HashMap;

use super::plural::Forms;

/// What is in one file
#[derive(Debug, Default)]
pub struct Po {
    pub forms: Forms,
    /// By context and text. Most have one form.
    texts: HashMap<String, Vec<String>>,
}

#[derive(Default)]
struct Entry {
    context: Option<String>,
    id: Option<String>,
    texts: Vec<String>,
    is_fuzzy: bool,
}

/// What the next line in quotes belongs to
#[derive(Clone, Copy)]
enum Part {
    None,
    Context,
    Id,
    Text(usize),
}

/// No language has more.
const MOST_FORMS: usize = 8;

fn key(context: Option<&str>, id: &str) -> String {
    match context {
        // As in `.mo` files
        Some(context) => format!("{context}\u{4}{id}"),
        None => id.to_owned(),
    }
}

/// What is between the quotes of a line
fn quoted(line: &str) -> Option<String> {
    let line = line.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut text = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        text.push(match c {
            '\\' => match chars.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                c => c,
            },
            c => c,
        });
    }
    Some(text)
}

impl Po {
    pub fn read(text: &str) -> Self {
        let mut po = Self::default();
        let mut entry = Entry::default();
        let mut part = Part::None;
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.trim();
            if line.starts_with('"') {
                let to = match part {
                    Part::None => None,
                    Part::Context => entry.context.as_mut(),
                    Part::Id => entry.id.as_mut(),
                    Part::Text(n) => entry.texts.get_mut(n),
                };
                if let (Some(to), Some(text)) = (to, quoted(line)) {
                    to.push_str(&text);
                }
                continue;
            }
            // An entry begins with its comments, or with one of these.
            let word = line.split([' ', '\t', '"']).next().unwrap_or_default();
            let is_new = match word {
                "msgctxt" => true,
                "msgid" => !matches!(part, Part::Context),
                _ => line.is_empty() || line.starts_with('#'),
            };
            if is_new && entry.id.is_some() {
                po.add(std::mem::take(&mut entry));
            }
            if let Some(flags) = line.strip_prefix("#,") {
                entry.is_fuzzy |= flags.split(',').any(|f| f.trim() == "fuzzy");
            }
            let text = || quoted(&line[word.len()..]);
            part = match word {
                "msgctxt" => {
                    entry.context = text();
                    Part::Context
                }
                "msgid" => {
                    entry.id = text();
                    Part::Id
                }
                _ => {
                    let number = match word {
                        "msgstr" => Some(0),
                        _ => word
                            .strip_prefix("msgstr[")
                            .and_then(|n| n.strip_suffix(']')?.parse().ok()),
                    };
                    match number.filter(|n| *n < MOST_FORMS) {
                        Some(n) => {
                            if entry.texts.len() <= n {
                                entry.texts.resize(n + 1, String::new());
                            }
                            entry.texts[n] = text().unwrap_or_default();
                            Part::Text(n)
                        }
                        // Comments, and the plural of the source
                        None => Part::None,
                    }
                }
            };
        }
        po.add(entry);
        po
    }

    fn add(&mut self, entry: Entry) {
        let Some(id) = entry.id else { return };
        if id.is_empty() && entry.context.is_none() {
            let header = entry.texts.first().map_or("", String::as_str);
            let mut lines = header.lines();
            let forms = lines.find_map(|l| Forms::read(l.strip_prefix("Plural-Forms:")?));
            self.forms = forms.unwrap_or_default();
            return;
        }
        // One that isn't translated yet is empty.
        if !entry.is_fuzzy && entry.texts.iter().any(|t| !t.is_empty()) {
            let key = key(entry.context.as_deref(), &id);
            self.texts.entry(key).or_insert(entry.texts);
        }
    }

    /// The translation of a text, and of the form for a number
    pub fn find(&self, context: Option<&str>, id: &str, count: Option<f64>) -> Option<&str> {
        let texts = self.texts.get(&key(context, id))?;
        let form = count
            .filter(|_| texts.len() > 1)
            .map_or(0, |n| self.forms.of(n));
        let text = texts.get(form).filter(|t| !t.is_empty());
        text.map(String::as_str)
    }

    /// All texts with their first translation, without their contexts
    pub fn labels(&self) -> impl Iterator<Item = (&str, &str)> {
        self.texts.iter().filter_map(|(key, texts)| {
            let id = key.split_once('\u{4}').map_or(&**key, |(_, id)| id);
            let text = texts.first().filter(|t| !t.is_empty())?;
            Some((id, text.as_str()))
        })
    }

    pub fn len(&self) -> usize {
        self.texts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"
# Someone
msgid ""
msgstr ""
"Language: pt_BR\n"
"Plural-Forms: nplurals=2; plural=(n > 1);\n"

#. What the button does
#: src/main.rs:3
msgid "Save"
msgstr "Salvar"

msgctxt "verb"
msgid "Open"
msgstr "Abrir"
msgctxt "state"
msgid "Open"
msgstr "Aberto"

#, fuzzy, c-format
msgid "Close"
msgstr "Errado"

msgid "{count} note"
msgid_plural "{count} notes"
msgstr[0] "{count} nota"
msgstr[1] ""
"{count} "
"notas"

msgid "Not yet"
msgstr ""

msgid "a\n\"b\""
msgstr "x\\y"

#~ msgid "Old"
#~ msgstr "Velho"
"#;

    #[test]
    fn a_file() {
        let po = Po::read(FILE);
        assert_eq!(po.find(None, "Save", None), Some("Salvar"));
        assert_eq!(po.find(Some("verb"), "Open", None), Some("Abrir"));
        assert_eq!(po.find(Some("state"), "Open", None), Some("Aberto"));
        let notes = |n| po.find(None, "{count} note", Some(n));
        assert_eq!(notes(0.0), Some("{count} nota"));
        assert_eq!(notes(2.0), Some("{count} notas"));
        assert_eq!(po.find(None, "a\n\"b\"", None), Some("x\\y"));
        for id in ["Open", "Close", "Not yet", "Old", "", "Else"] {
            assert_eq!(po.find(None, id, None), None, "{id}");
        }
        assert_eq!(po.len(), 5);
    }

    #[test]
    fn nonsense_does_no_harm() {
        for text in [
            "msgid",
            "msgid \"",
            "\"a\"",
            "msgstr[99999999999] \"a\"",
            "msgid \"a\"\nmsgstr[7] \"\\",
            "msgctxt \"x\"",
        ] {
            assert_eq!(Po::read(text).len(), 0, "{text}");
        }
        let po = Po::read("\u{feff}msgid \"a\"\r\nmsgstr \"b\"\r\n");
        assert_eq!(po.find(None, "a", None), Some("b"));
    }
}
