//! A `.po` or `.pot` file with everything that is in it, to change and write it again. Programs that only want translations use
//! `byo_kit::localized::po`.

use std::fmt::Write;

/// One text, with its translations
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    /// `# ` lines, by whoever translates
    pub notes: Vec<String>,
    /// `#. ` lines, by whoever wrote the program
    pub comments: Vec<String>,
    /// `#: ` lines, with the files that it is in
    pub places: Vec<String>,
    /// `#, ` lines, without `fuzzy`
    pub flags: Vec<String>,
    /// The translation is for a text that was similar, or someone isn't sure about it.
    pub is_fuzzy: bool,
    /// What the text was before, if it is for another one
    pub previous: Option<String>,
    pub context: Option<String>,
    pub id: String,
    pub plural: Option<String>,
    /// One, or one for each form
    pub texts: Vec<String>,
    /// It isn't in the program any more (`#~`).
    pub is_obsolete: bool,
}

/// What makes an entry another one
pub type Key = (Option<String>, String);

impl Entry {
    pub fn key(&self) -> Key {
        (self.context.clone(), self.id.clone())
    }

    /// Every form is there
    pub fn is_translated(&self) -> bool {
        !self.texts.is_empty() && self.texts.iter().all(|t| !t.is_empty())
    }

    pub fn is_done(&self) -> bool {
        self.is_translated() && !self.is_fuzzy
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    /// The comments before everything
    pub notes: Vec<String>,
    /// What the first entry says about the file, such as `Language`
    pub header: Vec<(String, String)>,
    pub entries: Vec<Entry>,
}

/// No language has more forms.
const MOST_FORMS: usize = 8;

fn unquote(text: &str) -> Option<String> {
    let text = text.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                c => c,
            },
            c => c,
        });
    }
    Some(out)
}

pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '"' | '\\' => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    out
}

/// What the first entry says about the file
pub(crate) fn fields(header: &Entry) -> Vec<(String, String)> {
    let text = header.texts.first().map_or("", String::as_str);
    let fields = text.lines().filter_map(|l| l.split_once(':'));
    fields
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect()
}

/// What the next line in quotes belongs to
#[derive(Clone, Copy, PartialEq)]
enum Part {
    None,
    Previous,
    Context,
    Id,
    Plural,
    Text(usize),
}

impl Document {
    /// Read a file. What makes no sense in it is left out.
    pub fn read(text: &str) -> Self {
        Self::read_with(text, |_, _| ())
    }

    /// The same, and say of each entry, also the first one with the header, at which line it is over.
    pub(crate) fn read_with(text: &str, mut found: impl FnMut(&Entry, usize)) -> Self {
        let mut document = Self::default();
        let mut entry = Entry::default();
        let (mut part, mut has_id) = (Part::None, false);
        let text = text.trim_start_matches('\u{feff}');
        for (number, line) in text.lines().enumerate() {
            let mut line = line.trim();
            let mut is_obsolete = false;
            if let Some(rest) = line.strip_prefix("#~") {
                is_obsolete = true;
                line = rest.trim_start();
            }
            let is_previous = line.starts_with("#|") || (is_obsolete && line.starts_with('|'));
            if is_previous {
                line = line.trim_start_matches(['#', '|']).trim_start();
            }
            if line.starts_with('"') {
                let to = match part {
                    Part::None => None,
                    Part::Previous => entry.previous.as_mut(),
                    Part::Context => entry.context.as_mut(),
                    Part::Id => Some(&mut entry.id),
                    Part::Plural => entry.plural.as_mut(),
                    Part::Text(n) => entry.texts.get_mut(n),
                };
                if let (Some(to), Some(text)) = (to, unquote(line)) {
                    to.push_str(&text);
                }
                continue;
            }
            let word = line.split([' ', '\t', '"']).next().unwrap_or_default();
            let is_comment = line.starts_with('#') || is_previous;
            let is_new = match word {
                _ if is_comment || line.is_empty() => true,
                "msgctxt" => true,
                "msgid" => part != Part::Context,
                _ => false,
            };
            if is_new && has_id {
                found(&entry, number);
                document.add(std::mem::take(&mut entry));
                has_id = false;
                part = Part::None;
            }
            let text = || unquote(&line[word.len()..]);
            if is_previous {
                part = Part::None;
                if word == "msgid" {
                    entry.previous = text();
                    part = Part::Previous;
                }
                continue;
            }
            if let Some(comment) = line.strip_prefix('#') {
                let rest = |mark| {
                    comment
                        .strip_prefix(mark)
                        .map(|c: &str| c.trim().to_owned())
                };
                if let Some(text) = rest('.') {
                    entry.comments.push(text);
                } else if let Some(text) = rest(':') {
                    entry
                        .places
                        .extend(text.split_whitespace().map(str::to_owned));
                } else if let Some(text) = rest(',') {
                    for flag in text.split(',').map(str::trim).filter(|f| !f.is_empty()) {
                        match flag {
                            "fuzzy" => entry.is_fuzzy = true,
                            flag => entry.flags.push(flag.to_owned()),
                        }
                    }
                } else {
                    entry.notes.push(comment.trim().to_owned());
                }
                continue;
            }
            entry.is_obsolete |= is_obsolete;
            part = match word {
                "msgctxt" => {
                    entry.context = text();
                    Part::Context
                }
                "msgid" => {
                    has_id = true;
                    entry.id = text().unwrap_or_default();
                    Part::Id
                }
                "msgid_plural" => {
                    entry.plural = text();
                    Part::Plural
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
                        None => Part::None,
                    }
                }
            };
        }
        if has_id {
            found(&entry, text.lines().count());
            document.add(entry);
        }
        document
    }

    fn add(&mut self, entry: Entry) {
        if !entry.id.is_empty() || entry.context.is_some() {
            self.entries.push(entry);
            return;
        }
        self.header = fields(&entry);
        self.notes = entry.notes;
    }

    pub fn field(&self, name: &str) -> Option<&str> {
        let found = self
            .header
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name));
        found.map(|(_, v)| &**v)
    }

    pub fn set_field(&mut self, name: &str, value: &str) {
        match self.header.iter_mut().find(|(k, _)| k == name) {
            Some((_, old)) => value.clone_into(old),
            None => self.header.push((name.to_owned(), value.to_owned())),
        }
    }

    /// How many forms a text has for different numbers
    pub fn forms(&self) -> usize {
        let line = self.field("Plural-Forms").unwrap_or_default();
        let count = line
            .split(';')
            .find_map(|p| p.trim().strip_prefix("nplurals="));
        let count = count.and_then(|n| n.trim().parse().ok()).unwrap_or(2);
        usize::clamp(count, 1, MOST_FORMS)
    }

    /// Those that are in the program
    pub fn used(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| !e.is_obsolete)
    }

    pub fn write(&self) -> String {
        let mut out = String::new();
        // Writing to memory doesn't fail.
        let _ = self.write_to(&mut out);
        out
    }

    fn write_to(&self, out: &mut String) -> std::fmt::Result {
        for note in &self.notes {
            writeln!(out, "{}", format!("# {note}").trim_end())?;
        }
        let fields: String = self
            .header
            .iter()
            .map(|(k, v)| format!("{k}: {v}\n"))
            .collect();
        let header = Entry {
            texts: vec![fields],
            ..Entry::default()
        };
        header.write(out)?;
        for entry in &self.entries {
            out.push('\n');
            entry.write(out)?;
        }
        Ok(())
    }
}

/// A keyword with its text, which has a line of its own for each line in it
pub(crate) fn field(out: &mut String, start: &str, word: &str, text: &str) -> std::fmt::Result {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if lines.len() < 2 && !(word == "msgstr" && text.ends_with('\n')) {
        return writeln!(out, "{start}{word} \"{}\"", escape(text));
    }
    writeln!(out, "{start}{word} \"\"")?;
    for line in lines {
        writeln!(out, "{start}\"{}\"", escape(line))?;
    }
    Ok(())
}

impl Entry {
    pub(crate) fn write(&self, out: &mut String) -> std::fmt::Result {
        for note in &self.notes {
            writeln!(out, "{}", format!("# {note}").trim_end())?;
        }
        for comment in &self.comments {
            writeln!(out, "#. {comment}")?;
        }
        for place in &self.places {
            writeln!(out, "#: {place}")?;
        }
        let fuzzy = self.is_fuzzy.then_some("fuzzy");
        let flags: Vec<&str> = fuzzy
            .into_iter()
            .chain(self.flags.iter().map(|f| &**f))
            .collect();
        if !flags.is_empty() {
            writeln!(out, "#, {}", flags.join(", "))?;
        }
        let start = if self.is_obsolete { "#~ " } else { "" };
        if let Some(previous) = &self.previous {
            field(
                out,
                if self.is_obsolete { "#~| " } else { "#| " },
                "msgid",
                previous,
            )?;
        }
        if let Some(context) = &self.context {
            field(out, start, "msgctxt", context)?;
        }
        field(out, start, "msgid", &self.id)?;
        let Some(plural) = &self.plural else {
            let text = self.texts.first().map_or("", String::as_str);
            return field(out, start, "msgstr", text);
        };
        field(out, start, "msgid_plural", plural)?;
        let none = [String::new(), String::new()];
        let texts = if self.texts.is_empty() {
            &none
        } else {
            &*self.texts
        };
        for (i, text) in texts.iter().enumerate() {
            field(out, start, &format!("msgstr[{i}]"), text)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r##"# For BYO/OS
#
msgid ""
msgstr ""
"Language: pt_BR\n"
"Plural-Forms: nplurals=2; plural=(n > 1);\n"

# I asked
#. A button
#: src/a.rs
#: src/b.rs
#, fuzzy, no-c-format
#| msgid "Keep"
msgctxt "verb"
msgid "Save"
msgstr "Salvar"

msgid "{count} note"
msgid_plural "{count} notes"
msgstr[0] "{count} nota"
msgstr[1] ""

msgid ""
"One\n"
"\"two\"\\"
msgstr ""

#~ msgid "Old"
#~ msgstr "Velho"
"##;

    #[test]
    fn nothing_is_lost() {
        let document = Document::read(FILE);
        assert_eq!(document.write(), FILE);
        assert_eq!(document.field("language"), Some("pt_BR"));
        assert_eq!(document.forms(), 2);
        assert_eq!(document.used().count(), 3);
        let save = &document.entries[0];
        assert_eq!(save.previous.as_deref(), Some("Keep"));
        assert!(save.is_fuzzy && save.is_translated() && !save.is_done());
        assert!(!document.entries[1].is_translated());
        assert_eq!(document.entries[2].id, "One\n\"two\"\\");
        assert!(document.entries[3].is_obsolete);
    }

    #[test]
    fn nonsense_does_no_harm() {
        for text in [
            "msgid",
            "\"",
            "msgstr[99999999] \"a\"",
            "#",
            "#~",
            "#|",
            "#~|",
            "msgid \"a",
            "é\"",
        ] {
            let _ = Document::read(text).write();
        }
    }
}
